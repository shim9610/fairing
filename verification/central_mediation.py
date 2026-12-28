#!/usr/bin/env python3
"""Check compiler-discovered protected payload forwarding through the common admission cut.

The single runtime declaration macro emits carrier/declaration markers. No
per-element type/protocol lists are maintained by this checker.
"""
import sys
sys.modules.setdefault("central_mediation", sys.modules[__name__])
import argparse
from collections import Counter, defaultdict, deque
import json
import re
from pathlib import Path
from validation import require
import mediation as m

KERNEL = 'fairing::access::mediation::'
PROTOCOLS = set()
FUNCTIONS = {'core::ops::function::Fn', 'core::ops::function::FnMut', 'core::ops::function::FnOnce'}
CARRIERS = set()
# Fixed kernel interfaces; these are metadata/authority contracts, not a payload roster.
OBSERVATION_PROTOCOLS = {'fairing::access::AccessPolicy'} | {KERNEL+'protected::'+name for name in ('PermissionValue','sealed::Declaration')}


def kernel(name):
    return name.startswith(KERNEL)


def kernel_entry(body):
    visibility = body['visibility']
    private_to_kernel = visibility == KERNEL.removesuffix('::') or visibility.startswith(KERNEL)
    return kernel(body['canonical_id']) and not body['closure'] and not private_to_kernel


# Standard-library consumers whose callable argument runs at most once. These
# are contracts for forwarding semantics, not a list of protected payloads.
ONCE_FORWARDERS = {
    'core::option::Impl::map',
    'core::option::Impl::and_then',
    'core::bool::Impl::then',
}


def bridge_linearity(bodies, adjacency, call_targets, sinks, forwarding):
    """Count possible payload entries along each bridge's control-flow path.

    Summaries include nested closures/private helpers. Unknown external consumers
    may invoke a supplied callable repeatedly, even without a loop in local MIR.
    Calls through the admission cut have no unguarded payload summary.
    """
    reverse = defaultdict(set)
    for source, targets in adjacency.items():
        for target in targets:
            reverse[target].add(source)
    may_enter = set(sinks)
    queue = deque(may_enter)
    while queue:
        for source in reverse[queue.popleft()]:
            if source not in may_enter:
                may_enter.add(source)
                queue.append(source)
    errors = []
    for name, body in bodies.items():
        if not kernel(body['canonical_id']) or not body['closure']:
            continue
        entries = set()
        for block in body['blocks']:
            node = (name, block['block'])
            if node in sinks or call_targets[node] & may_enter:
                entries.add(block['block'])
            if node in forwarding and forwarding[node] not in ONCE_FORWARDERS:
                errors.append({'kind': 'unknown-bridge-forwarding', 'body': name,
                               'block': block['block'], 'target': forwarding[node]})
        for entry in entries:
            pending = list(body['blocks'][entry]['successors'])
            seen = set()
            while pending:
                current = pending.pop()
                if current in entries:
                    errors.append({'kind': 'kernel-adapter-cycle' if current == entry
                                   else 'multiple-protected-entries',
                                   'body': name, 'blocks': [entry, current]})
                    break
                if current not in seen:
                    seen.add(current)
                    pending.extend(body['blocks'][current]['successors'])
    return errors


def context_contracts(bodies):
    """Check the concrete constructor/forwarding premises of the Cx proof model."""
    errors, scopes = [], []
    cx_type = 'fairing::screen::cx::Cx'
    path_field = cx_type + '::binding'
    pair = 'fairing::screen::cx::ProtectedBinding'
    constructors = []
    path_constructors = []
    for name, body in bodies.items():
        facts = body['constructions']
        for fact in facts:
            if {path_field, pair+'::security', pair+'::path'}.intersection(fact['written_fields']):
                errors.append({'kind': 'authority-path-write', 'body': name})
            if fact['owner'] == pair and not body['id'].endswith('::with_protected_resources'):
                errors.append({'kind':'unexpected-protected-binding','body':name})
            if fact['owner'] == cx_type:
                constructors.append((name, body, fact))
            if fact['owner'] == KERNEL + 'AuthorityPath':
                path_constructors.append((name, body))
    if len(path_constructors) != 1 or path_constructors[0][1]['id'] != "access::mediation::AuthorityPath::<'a>::new":
        errors.append({'kind': 'authority-path-constructor-inventory'})
    else:
        constructor = path_constructors[0][1]['id']
        consumers = [name for name, body in bodies.items() for block in body['blocks']
                     if block.get('local_callee') and block.get('callee') == constructor]
        if consumers != ['fairing::access::mediation::invoke_bound']:
            errors.append({'kind': 'unclassified-authority-path-construction', 'consumers': consumers})
        else:
            errors.extend(node_contract(bodies['fairing::access::mediation::invoke_bound'], constructor))
    # Premises of the scope-stack model (verus/scope_chain.py): a path admission
    # names only the node invoke_bound just built, and only invoke enters a scope.
    admissions = [name for name, body in bodies.items() for fact in body['constructions']
                  if fact['owner'] == KERNEL + 'Admission' and fact.get('variant') == 'Path']
    if admissions != ['fairing::access::mediation::invoke_bound']:
        errors.append({'kind': 'unclassified-path-admission', 'bodies': admissions})
    entries = [name for name, body in bodies.items() for block in body['blocks']
               if block.get('canonical_callee') == 'fairing::screen::cx::Impl::with_protected_resources']
    if entries != ['fairing::access::mediation::invoke::{closure#0}']:
        errors.append({'kind': 'unclassified-scope-entry', 'bodies': entries})
    for name, body, fact in constructors:
        definitions = defaultdict(list)
        for assignment in body['constructions']:
            definitions[assignment['destination']].append(assignment)

        def value(operand, active=frozenset()):
            operand = re.sub(r'^(?:copy|move) ', '', operand)
            if operand in active:
                return ('unknown-cycle',)
            if operand in ('_2', '_3'):
                if definitions[operand]:
                    return ('reassigned-parameter', operand)
                return ('parameter', operand)
            items = definitions[operand]
            if len(items) != 1:
                return ('unknown-definition', operand)
            item = items[0]
            if item is fact:
                return ('scoped-context',)
            arguments = tuple(value(arg, active | {operand}) for arg in item['values'])
            if item['kind'] == 'use' and len(arguments) == 1:
                return arguments[0]
            if item['kind'] == 'reference' and len(arguments) == 1:
                return ('borrow', arguments[0])
            if item['kind'] == 'aggregate':
                return ('aggregate', item['owner'], item['variant'], arguments)
            return ('unknown-expression',)

        field = next(f for f in fact['fields'] if f['field'] == path_field)
        actual = value(field['value'])
        if body['id'] == "screen::cx::CxParts::<'_>::cx_in":
            if actual != ('aggregate', 'core::option::Option', 'None', ()):
                errors.append({'kind': 'root-context-contract', 'body': name, 'actual': actual})
        elif body['id'].startswith('screen::cx::Cx::') and body['id'].endswith('::with_protected_resources'):
            pairs = [item for item in body['constructions'] if item['owner'] == pair]
            if len(pairs) != 1 or actual != ('aggregate', 'core::option::Option', 'Some',
                                              (value(pairs[0]['destination']),)):
                errors.append({'kind':'scope-context-contract','body':name,'actual':actual})
                continue
            fields = {f['field']: f['value'] for f in pairs[0]['fields']}
            if value(fields[pair+'::path']) != ('parameter','_2'):
                errors.append({'kind':'scope-context-contract','body':name,'actual':actual})
            binding = fields[pair+'::security']
            calls = [block for block in body['blocks'] if block.get('callable_trait')
                     or block.get('canonical_callee') == 'fairing_widgets::kernel::restrict']
            policy = bodies.get(name + '::{closure#0}', {})
            checks = policy.get('blocks', [])
            # The actual closure, the Policy it initializes, the Cx binding
            # and the active scope must refer to the very same instance.
            build, borrow = body['blocks'][2:4]
            if (len(calls) != 1 or calls[0].get('canonical_callee') != 'fairing_widgets::kernel::restrict'
                    or value(calls[0]['arguments'][2]['value']) != ('parameter', '_3')
                    or value(calls[0]['arguments'][1]['value']) != ('borrow', ('scoped-context',))
                    or [q['kind'] for q in checks] != ['call', 'switch', 'call', 'goto', 'return']
                    or checks[0].get('canonical_callee') != KERNEL + 'Impl::allows_entry'
                    or checks[0]['successors'] != [1]
                    or checks[1]['statements'] or checks[1]['discriminant'] != 'move _' + str(checks[0]['destination_value']['local'])
                    or [(arm['value'], arm['target']) for arm in checks[1]['branches']] != [('0', 3)]
                    or checks[1]['otherwise'] != 2
                    or checks[2].get('canonical_callee') != 'fairing::access::tracked::current'
                    or checks[2]['destination_value']['local'] != 0 or checks[2]['successors'] != [4]
                    or checks[3]['statements'] != ['_0 = const false'] or checks[3]['successors'] != [4]
                    or checks[4]['statements']
                    or build.get('canonical_callee') != 'fairing_widgets::kernel::Impl::new'
                    or build['destination_value']['local'] != 23
                    or [a['value'] for a in build['arguments']] != ['move _24']
                    or len(build['statements']) != 4
                    or build['statements'][0] != '_42 = no_retag copy (*_14)'
                    or not re.fullmatch(r'_22 = \{closure@[^}]+\} \{ path: copy _2, access: copy _42 \}', build['statements'][1])
                    or build['statements'][2:] != ['_25 = &_22',
                        '_24 = copy _25 as &dyn std::ops::Fn() -> bool (PointerCoercion(Unsize, Implicit))']
                    or borrow.get('canonical_callee') != 'fairing_widgets::kernel::Impl::context'
                    or borrow['statements'] != ['_30 = &_23']
                    or [a['value'] for a in borrow['arguments']] != ['move _30']
                    or binding != 'move _' + str(borrow['destination_value']['local'])
                    or calls[0]['arguments'][0]['value'] != 'copy _39'
                    or '_39 = &_23' not in calls[0]['statements']):
                errors.append({'kind': 'scope-callback-forwarding', 'body': name})
            scopes.append({'body': name, 'path_source': 'second argument', 'callback_context': 'borrow of constructed scoped Cx'})
        else:
            errors.append({'kind': 'unclassified-context-constructor', 'body': name})
    if len(constructors) != 2 or len(scopes) != 1:
        errors.append({'kind': 'context-constructor-inventory', 'constructors': len(constructors)})
    return errors, scopes


def node_contract(body, constructor):
    """invoke_bound builds one node whose parent is the path of the live context
    it was given, and admits exactly that node through the same context."""
    blocks = body['blocks']
    local = lambda operand: re.fullmatch(r'(?:copy |move )?(_\d+)', operand)
    builds = [b for b in blocks if b.get('local_callee') and b.get('callee') == constructor]
    reads = {'_' + str(b['destination_value']['local']): b for b in blocks
             if b.get('canonical_callee') == 'fairing::screen::cx::Impl::authority_path'}
    statements = [s for b in blocks for s in b['statements']]
    paths = [f for f in body['constructions']
             if f['owner'] == KERNEL + 'Admission' and f.get('variant') == 'Path']
    calls = [b for b in blocks if b.get('canonical_callee') == KERNEL + 'invoke']
    parent = local(builds[0]['arguments'][2]['value']) if len(builds) == 1 else None
    read = reads.get(parent.group(1)) if parent else None
    node = '_' + str(builds[0]['destination_value']['local']) if len(builds) == 1 else None
    borrow = local(paths[0]['fields'][0]['value']) if len(paths) == 1 else None
    if (read is None or len(reads) != 1 or [a['value'] for a in read['arguments']] != ['move ' + read['statements'][-1].split(' = ')[0]]
            or read['statements'][-1].split(' = ')[1] != '&(*_3)'
            or borrow is None or borrow.group(1) + ' = &' + node not in statements
            or len(calls) != 1 or local(calls[0]['arguments'][0]['value']).group(1) != paths[0]['destination']
            or calls[0]['arguments'][1]['value'] != 'copy _3'
            or any(s.startswith('_3 = ') for s in statements)):
        return [{'kind': 'detached-path-parent', 'body': body['id']}]
    return []


def check_keys(bodies):
    """The carrier inventory may classify a sealed key as data only under this check."""
    prefix = KERNEL + 'protected::'
    implementations = [b for b in bodies if b['impl_protocol'] == prefix + 'PermissionValue']
    require(len(implementations) == 1 and implementations[0]['impl_owner'] == prefix + 'PermissionKey',
            'Unexpected permission implementation')
    read, ret = implementations[0]['blocks']
    require(read.get('canonical_callee') == 'fairing::access::Impl::borrowed'
            and read['statements'] == ['_2 = copy (_1.0: &str)']
            and [a['value'] for a in read['arguments']] == ['move _2']
            and read['terminator'].startswith('_0 = access::Gate::borrowed(')
            and read['successors'] == [1] and not ret['statements'] and ret['kind'] == 'return',
            'Permission key does not forward the registered name')
    forbidden = {prefix + 'Permission::gate', prefix + 'PermissionBound::required_permission'}
    for body in bodies:
        require(not any(r['id'] in forbidden for r in body['protocol_references'])
                and not any(b.get('canonical_callee') in forbidden for b in body['blocks']),
                'Application metadata callback in ' + body['id'])


KERNEL_CALLBACK = 'fairing_widgets::kernel::Callback'
PAINTER_SLOT = 'fairing_widgets::widgets::painters::PainterSlot'
TOKEN = 'fairing::access::protected_dispatch::ExecutionToken'
CALL_ONCE = 'core::ops::function::FnOnce::call_once'


def checked_token_branch(blocks):
    # The only mint and consuming call must be on the true edge. The denied
    # edge returns None and drops the input without executing its FnOnce body.
    expected = [
        (['_6 = const false', '_6 = const true'], 'switchInt(copy _1) -> [0: bb3, otherwise: bb1]'),
        (['_6 = const false', '_5 = move _2',
          '_4 = access::protected_dispatch::ExecutionToken::<impl FnOnce() -> R> { callback: move _5 }'],
         '_3 = access::protected_dispatch::ExecutionToken::<impl FnOnce() -> R>::execute::<R>(move _4) -> [return: bb2, unwind continue]'),
        (['_0 = std::option::Option::<R>::Some(move _3)'], 'goto -> bb4'),
        (['_0 = std::option::Option::<R>::None'], 'goto -> bb4'),
        ([], 'switchInt(copy _6) -> [0: bb5, otherwise: bb6]'),
        ([], 'return'),
        ([], 'drop(_2) -> [return: bb5, unwind continue]'),
    ]
    return [(b['statements'], b['terminator']) for b in blocks] == expected


def authorized_once_errors(bodies):
    """Check exact MIR data flow from private construction to the Kani kernel.
    Only normalize the compiler's source coordinates for the action closure.
    """
    protected = KERNEL + 'protected::'
    action = 'fairing::access::once::'
    wrapper, admitted = protected + 'AuthorizedFnOnce', action + 'AdmittedOnce'
    bind, execute = protected + 'Impl::bind_once', protected + 'Impl::execute'
    adapt, unpack = action + 'Impl::bind_action', action + 'Impl::into_parts'
    bridge, perform = adapt + '::Closure', action + 'OnceAction::perform'
    invoke = KERNEL + 'invoke_gate'
    consume = 'fairing::access::protected_dispatch::Impl::execute'
    expected = {
        consume: (['_2 = move (_1.0: F)'], CALL_ONCE, ['copy _2', 'const ()']),
        bind: (['_3 = &((*_1).1: access::Gate)',
                "_0 = access::mediation::protected::AuthorizedFnOnce::<'_, F> { gate: copy _3, operation: copy _2 }"], None, []),
        execute: (['_4 = no_retag copy (_1.0: &access::Gate)', '_3 = move (_1.1: F)'],
                  invoke, ['copy _4', 'copy _2', 'move _3']),
        invoke: (["_4 = access::mediation::Admission::<'_>::Gate(copy _1)"],
                 KERNEL + 'invoke', ['move _4', 'copy _2', 'copy _3']),
        adapt: (['_3 = {closure} { action: move _2 }'], bind, ['copy _1', 'move _3']),
        bridge: (['_4 = move (_1.0: T)', "_3 = access::once::AdmittedOnce::<'_, '_, T> { action: move _4, cx: copy _2 }"],
                 perform, ['move _3']),
        unpack: (['_2 = move (_1.0: T)', "_3 = no_retag copy (_1.1: &mut screen::cx::Cx<'_>)",
                  '_0 = (move _2, copy _3)'], None, []),
    }
    errors = []
    def reject(name):
        errors.append({'kind': 'authorized-once-wiring', 'body': name})
    found = set()
    constructors = {wrapper: [], admitted: [], TOKEN: []}
    for body in bodies.values():
        name = body['canonical_id']
        # Include free functions and methods on other types in the defining
        # module, where Rust permits projecting even module-private fields.
        if name == m.GUARD and not checked_token_branch(body['blocks']):
            reject(name)
        if name not in expected and name != m.GUARD:
            operands = []
            for item in body['constructions']:
                operands.extend(item['operand_facts'])
                operands.append(item['destination_value'])
            for block in body['blocks']:
                operands.extend(block.get('argument_values', []))
                operands.append(block.get('destination_value'))
            for operand in filter(None, operands):
                if any((proj.get('id') or '').startswith((wrapper+'::', admitted+'::', TOKEN+'::'))
                       for proj in operand.get('projections', [])):
                    reject(body['id'])
        for item in body['constructions']:
            if item['owner'] in constructors:
                constructors[item['owner']].append(name)
        for block in body['blocks']:
            target = block.get('canonical_callee')
            if target == consume and name != m.GUARD:
                reject(body['id'])
            if (target == invoke and name != execute) or (target == perform and name != bridge):
                reject(body['id'])
        method = {wrapper: execute, admitted: unpack, TOKEN: consume}.get(body['impl_owner'])
        if method and method != name:
            reject(body['id'])
        if name not in expected:
            continue
        if name in found:
            reject(body['id'])
        found.add(name)
        statements, target, args = expected[name]
        blocks = body['blocks']
        if len(blocks) != (2 if target else 1) or blocks[-1]['kind'] != 'return':
            reject(name)
            continue
        first = blocks[0]
        actual = [re.sub(r'\{closure@[^}]+:\d+:\d+: \d+:\d+\}', '{closure}', s) for s in first['statements']]
        if actual != statements or (target and (
                first.get('canonical_callee') != target or first['successors'] != [1]
                or [a['value'] for a in first['arguments']] != args
                or first['destination_value']['local'] != 0 or first['destination_value']['projections']
                or blocks[1]['statements'])):
            reject(name)
    for missing in expected.keys() - found:
        reject(missing)
    if constructors != {wrapper: [bind], admitted: [bridge], TOKEN: [m.GUARD]}:
        reject('constructors')
    return errors


def payload_edges(data):
    """Edges from a checked kernel-callback call to the one closure it can run.

    The closure is built once and moved into `Callback::new`. The callback is
    moved into one function, and inside that function, through any captures,
    it reaches exactly one `call1`, `call2` or `call3`. The payload field is
    private to the widget kernel, so that call is the only way to run the
    closure, and on the way there the function only moves or captures the
    callback. The edge adds reachability only: a call site outside admission
    leaves the closure's effects unadmitted.
    """
    from auth_flow import BORROW, source
    wrap = 'fairing_widgets::kernel::Callback::<F>::'
    edges = set()
    for inventory in data:
        crate, by = inventory['crate'], {body['id']: body for body in inventory['bodies']}

        def uses(body, local):
            token = re.compile(r'(?<![\w.])' + local + r'\b')
            return [(block, text) for block in body['blocks'] if not block['cleanup']
                    for text in block['statements'] + [block.get('terminator', '')] if token.search(text)]

        consumed = {}
        for body in by.values():
            for block in body['blocks']:
                if block.get('callee', '').startswith(wrap) and block['callee'] != wrap + 'new':
                    held = source(by, body, block['arguments'][0]['value'])
                    consumed.setdefault(held, []).append((body, block))
        for held, sites in consumed.items():
            (body, block), = sites if len(sites) == 1 else [(None, None)]
            if (body is None or block['callee'] not in (wrap + 'call1', wrap + 'call2', wrap + 'call3')
                    or len(held) != 1 or held[0][0] != 'parameter'):
                continue
            _, index, owner = held[0]
            # Between the parameter and that call the callback is only moved or captured.
            carried = [(text, final) for part in by.values()
                       if part['id'] == owner or part['id'].startswith(owner + '::{closure')
                       for step in part['blocks'] if not step['cleanup']
                       for text, final in [(t, False) for t in step['statements']] + [(step.get('terminator', ''), True)]
                       if (part, step) != (body, block) or not final
                       if 'kernel::Callback<' in text or any(
                           'kernel::Callback<' in part['locals'][int(n)]['type']
                           for n in re.findall(r'(?<![\w.])_(\d+)\b', text))]
            if not all(text.startswith('drop(') if final else re.match(r'_\d+ = (move |\{closure@)', text)
                       for text, final in carried):
                continue
            for caller in by.values():
                for call in caller['blocks']:
                    if call.get('callee') != owner or call['cleanup']:
                        continue
                    passed = call['arguments'][index - 1]['value']
                    local = [b for b in by.values() if b['closure']
                             and b['lexical_parent'] == crate + '::' + caller['id']]
                    kind = lambda b: BORROW.sub('', b['locals'][1]['type'])
                    text = ' ; '.join(t for b in caller['blocks'] for t in b['statements'] + [b.get('terminator', '')])
                    empty = lambda b: 'ZeroSized: ' + kind(b)
                    # A closure without captures is a constant, alone or already wrapped.
                    closures = [b for b in local if passed == 'const ' + wrap[:-5] + '<' + kind(b) + '>(' + empty(b) + ')'
                                and text.count(passed) == 1 and text.count(empty(b)) == 2]
                    made = [b for b in caller['blocks'] if b.get('callee') == wrap + 'new'
                            and b['terminator'].split(' = ', 1)[0] == passed.removeprefix('move ')]
                    if len(made) == 1 and passed.startswith('move ') and len(uses(caller, passed[5:])) == 2:
                        inner = made[0]['arguments'][0]['value']
                        built = [t for _, t in uses(caller, inner.removeprefix('move '))]
                        closures = [b for b in local
                                    if inner == 'const ' + empty(b) and text.count(empty(b)) == 1
                                    or inner.startswith('move ') and len(built) == 2
                                    and any(t.startswith(inner[5:] + ' = ' + kind(b) + ' {') for t in built)]
                    if len(closures) == 1:
                        edges.add(((crate + '::' + body['id'], block['block']), (crate + '::' + closures[0]['id'], 0)))
    return edges


def analyze(data):
    global CARRIERS, PROTOCOLS
    contracts=[contract for inventory in data for contract in inventory['contracts']]
    CARRIERS={contract['owner'] for contract in contracts if contract['role']=='carrier'}
    PROTOCOLS=({protocol for contract in contracts for protocol in contract['protocols']} | {p for inventory in data for body in inventory['bodies'] for local in body['locals'] for p in local['protected_protocols']}) - FUNCTIONS
    require(CARRIERS and PROTOCOLS, 'No compiler-discovered protected contract')
    bodies = {}
    for inventory in data:
        for body in inventory['bodies']:
            name = inventory['crate'] + '::' + body['id']
            require(name not in bodies, 'Duplicate MIR definition identity')
            bodies[name] = body
    require(m.GUARD in bodies, 'Admission primitive missing')
    require(any(kernel(b['canonical_id']) for b in bodies.values()), 'No opaque kernel in inventory')
    errors = [{'kind':'contract-not-generated','owner':contract['owner']} for contract in contracts if not contract['generated']]
    errors.extend({'kind':'carrier-outside-kernel','owner':owner}for owner in CARRIERS if not kernel(owner))
    declared={contract['owner'] for contract in contracts if contract['role']=='declaration'}
    # Sealed registration and its contract marker must be emitted together.
    for inventory in data:
        for body in inventory['bodies']:
            if body['impl_protocol']==KERNEL+'protected::sealed::Declaration' and not body['closure']:
                if body['impl_owner'] not in declared:
                    errors.append({'kind':'unregistered-protected-declaration','body':body['id']})
    context_errors, context_scopes = context_contracts(bodies)
    errors.extend(context_errors)
    errors.extend(authorized_once_errors(bodies))
    stores = []
    legacy_stores = []
    for inventory in data:
        for owner in inventory['storage_schema']:
            if not owner['local']: continue
            for field in owner['fields']:
                if owner['id'] in {KERNEL+'protected::AuthorizedFnOnce', 'fairing::access::once::AdmittedOnce', TOKEN}:
                    if field['visibility'] != owner['id'].rsplit('::', 1)[0]:
                        errors.append({'kind': 'authorized-once-wiring', 'field': field['id']})
                if field['id'] in {'fairing::screen::cx::Cx::binding', 'fairing::screen::cx::ProtectedBinding::path', 'fairing::screen::cx::ProtectedBinding::security'} and field['visibility'] != 'fairing::screen::cx':
                    errors.append({'kind': 'authority-path-field-visibility', 'field': field['id']})
                raw = set(field['raw_protocols'])
                if raw & PROTOCOLS and not kernel(owner['id']):
                    errors.append({'kind': 'raw-protocol-storage', 'field': field['id']})
                if owner['id'] in CARRIERS:
                    if not field['visibility'].startswith('fairing::access::mediation'):
                        errors.append({'kind': 'payload-field-visibility', 'field': field['id']})
                    stores.append(field['id'])
                elif raw & FUNCTIONS or 'function-pointer' in raw:
                    legacy_stores.append(field['id'])
    references = []
    for name, body in bodies.items():
        for ref in body['protocol_references']:
            if ref['protocol'] in PROTOCOLS:
                references.append({'body': name, 'target': ref['id']})
                if not kernel(body['canonical_id']):
                    errors.append({'kind': 'raw-protocol-reference-outside-kernel', 'body': name, 'target': ref['id']})
        if kernel_entry(body):
            if set(body['return_raw_protocols']) & (PROTOCOLS | FUNCTIONS | {'function-pointer', 'core::any::Any'}):
                errors.append({'kind': 'raw-payload-return', 'body': name, 'type': body['return_type']})
            if set(body['input_payload_parameters']) & set(body['return_parameters']):
                errors.append({'kind': 'generic-payload-return', 'body': name, 'type': body['return_type']})
    require(stores and references, 'Missing payload storage/operation inventory')

    # Type-parameter points-to constraints. Definitions preserve disambiguators
    # from rustc, not display-name substring aliases or hand-written call lists.
    points = defaultdict(set)
    constraints = []
    parameter_indices = defaultdict(set)

    def object_sources(name, objects):
        values, params = set(), []
        for obj in objects:
            if obj['kind'] == 'definition':
                values.add(('definition', obj['id'], obj.get('protocol')))
            elif obj['kind'] == 'dynamic':
                values.add(('unknown', '', None))
            elif obj['kind'] == 'parameter':
                key = (name, obj['index'])
                parameter_indices[name].add(obj['index'])
                params.append(key)
            else:
                raise AssertionError('Unsupported callable value kind: ' + str(obj))
        return values, params

    def resolve(body, block):
        callee = block['callee']
        # Each body stores its compiler crate separately below.
        if block['local_callee']:
            callee = body['_crate'] + '::' + callee
        return callee if callee in bodies else None

    for inventory in data:
        for body in inventory['bodies']:
            body['_crate'] = inventory['crate']
    for name, body in bodies.items():
        for block in body['blocks']:
            if block['kind'] != 'call':
                continue
            for objects in block.get('argument_objects', []):
                object_sources(name, objects)
            callee = resolve(body, block)
            for arg in block.get('generic_objects', []):
                values, params = object_sources(name, arg['objects'])
                if callee:
                    destination = (callee, arg['index'])
                    points[destination].update(values)
                    constraints.extend((source, destination) for source in params)
    # A closure inherits its lexical function's generic substitution. Captures
    # are not executed merely because a closure was constructed or stored.
    for name, body in bodies.items():
        parent = body['lexical_parent']
        if body['closure'] and parent in bodies:
            for index in parameter_indices[name]:
                constraints.append(((parent, index), (name, index)))
    roots = {(name, 0) for name, body in bodies.items() if kernel(body['canonical_id']) and not body['closure']}
    require(roots, 'No callable kernel entry roots')
    for name, _ in roots:
        for index in parameter_indices[name]:
            points[(name, index)].add(('unknown', '', None))
    changed = True
    while changed:
        changed = False
        for source, destination in constraints:
            old = len(points[destination])
            points[destination].update(points[source])
            changed |= old != len(points[destination])

    def targets(name, objects):
        values, params = object_sources(name, objects)
        for param in params:
            values.update(points[param] or {('unknown', '', None)})
        return values

    adjacency = defaultdict(set)
    call_targets = defaultdict(set)
    guard_targets = defaultdict(set)
    forwarding = {}
    def call_edge(node, target):
        adjacency[node].add(target)
        call_targets[node].add(target)
    sinks = {}
    unsupported = []
    for name, body in bodies.items():
        for block in body['blocks']:
            node = (name, block['block'])
            if block['kind'] == 'unsupported':
                unsupported.append(node)
            for successor in block['successors']:
                adjacency[node].add((name, successor))
            if block['kind'] != 'call':
                continue
            callee = resolve(body, block)
            if callee == m.GUARD:
                # Only the source-proved kernel may create this admission cut.
                # A new adapter cannot authorize itself with invoke(true, ...).
                if name != KERNEL + 'invoke':
                    errors.append({'kind':'unproved-admission-cut','body':name,'block':block['block']})
                for kind, definition, _ in targets(name, block['argument_objects'][1]):
                    if kind == 'definition' and definition in bodies:
                        guard_targets[node].add((definition, 0))
                    else:
                        errors.append({'kind': 'unresolved-admission-operation', 'body': name})
                # Keep the key for an empty/unresolved operation: it must fail.
                guard_targets[node]
                continue
            if block.get('canonical_trait') in PROTOCOLS:
                sinks[node] = 'application-protocol'
            elif block.get('canonical_trait') and not block['canonical_trait'].startswith(('core::','alloc::','std::')) and block['canonical_trait'] not in OBSERVATION_PROTOCOLS:
                sinks[node] = 'unclassified-protocol-dispatch'
            elif block.get('callable_trait'):
                objects = block.get('argument_objects', [[]])[0]
                possible = targets(name, objects)
                if not possible:
                    sinks[node] = 'unresolved-callable'
                for kind, definition, protocol in possible:
                    if kind == 'unknown' or protocol in PROTOCOLS:
                        sinks[node] = 'application-callable'
                    elif definition in bodies:
                        call_edge(node, (definition, 0))
                    else:
                        sinks[node] = 'unresolved-function-item'
            elif block.get('indirect_function'):
                sinks[node] = 'unresolved-function-pointer'
            elif callee:
                call_edge(node, (callee, 0))
            else:
                # External code may call function arguments. This is conservative
                # forwarding, not an assumption that std/UI bodies are verified.
                for objects in block.get('argument_objects', []):
                    for kind, definition, protocol in targets(name, objects):
                        if kind == 'definition' and definition in bodies:
                            call_edge(node, (definition, 0))
                            forwarding[node] = block.get('canonical_callee')
                        elif protocol in PROTOCOLS:
                            sinks[node] = 'externally-forwarded-protocol'
                callable_parameters = set(block.get('callable_generic_parameters', []))
                for argument in block.get('generic_objects', []):
                    if argument['index'] not in callable_parameters:
                        continue
                    forwarding[node] = block.get('canonical_callee')
                    possible = targets(name, argument['objects'])
                    if not possible or any(kind == 'unknown' for kind, _, _ in possible):
                        sinks[node] = 'unresolved-external-callable-forwarding'
    for site, target in payload_edges(data):
        adjacency[site].add(target)
    previous = {root: None for root in roots}
    queue = deque(sorted(roots))
    while queue:
        node = queue.popleft()
        for target in sorted(adjacency[node]):
            if target not in previous:
                previous[target] = node
                queue.append(target)
    bypasses = []
    for node in sorted(set(sinks) & set(previous)):
        path = [node]
        while previous[path[-1]] is not None:
            path.append(previous[path[-1]])
        bypasses.append({'kind': sinks[node], 'path': list(reversed(path))})
    errors.extend(bridge_linearity(bodies, adjacency, call_targets, sinks, forwarding))
    from dispatch_effects import check as check_effects
    # Specialize the checked one-shot call at its caller. Expanding the generic
    # FairingElement::execute here merges unrelated widget instantiations.
    # Consume fresh authority even on denial. Keep the full graph for the
    # independent reachability query and check every kernel closure as a root.
    import widget_gate
    widgets = next(inv['bodies'] for inv in data if inv['crate'] == 'fairing_widgets')
    widget_gate.auxiliary_sites(widgets)
    widget_gate.callback_sites(widgets)
    widget_gate.check_issuance(widgets)
    effects = dict(call_targets)
    effect_sinks = dict(sinks)
    for name, body in bodies.items():
        for q in body['blocks']:
            if (q.get('canonical_callee') in {f'fairing_widgets::kernel::Impl::call{i}' for i in (1,2,3)}
                    and q['arguments'][0]['type'].removeprefix('fairing_widgets::').startswith('kernel::Callback<')
                    and q.get('callee','').removeprefix('fairing_widgets::') in {f'kernel::Callback::<F>::call{i}' for i in (1,2,3)}):
                site = (name, q['block'])
                effects.pop(site, None)
                effect_sinks[site] = 'checked-callback-consumes-admission'
    errors.extend(check_effects(bodies, effects, effect_sinks, guard_targets,
                  {name for name, body in bodies.items() if kernel(body['canonical_id']) and body['closure']},
                  {(name, block['block']) for name, body in bodies.items() for block in body['blocks']
                   if block.get('canonical_trait') == 'fairing::access::AccessPolicy'}))
    # Unsupported code outside the reachable kernel graph is inventoried, not
    # silently called safe. An unsupported reachable node rejects the cut.
    unsupported_reachable = sorted(set(unsupported) & set(previous))
    from contract_types import Types, kernel_exports, payload_boundaries, context_isolation, observer_bindings
    types=Types(data,trusted_host=False)
    metadata={KERNEL+'protected::PermissionBinding'}
    # A generated marker cannot hide executable storage behind a false Payload.
    # Compare actual fields with the compiled associated type, through containers.
    for contract in contracts:
        if contract['role']!='carrier':continue
        expected=types.violations(contract['payload_shape'],stops=CARRIERS|metadata)
        for problem in expected:
            if problem['kind'] not in ('parameter','dynamic-input','callable'):
                errors.append({'kind':'unclassified-payload-contract','owner':contract['owner'],'detail':problem})
        def covered(problem):
            if problem['kind']=='dynamic-input':
                declared_protocols={p for item in expected if item['kind']=='dynamic-input' for p in item['protocols']}
                actual=set(problem['protocols']);produced=actual-FUNCTIONS
                # A factory may produce the declared protocol. A bare callable
                # still has to be declared; an empty Payload cannot hide it.
                return actual <= declared_protocols or bool(produced) and produced <= declared_protocols
            return any({k:v for k,v in item.items() if k!='path'}=={k:v for k,v in problem.items() if k!='path'} for item in expected)
        for field in types.definitions[contract['owner']]['fields']:
            for problem in types.violations(field['shape'],stops=CARRIERS|metadata):
                if not covered(problem):errors.append({'kind':'carrier-payload-contract-mismatch','field':field['id'],'detail':problem})
    errors.extend(kernel_exports(bodies,types))
    resource_errors,resource_contract=context_isolation(bodies,types);errors.extend(resource_errors)
    observer_errors,observer_contract=observer_bindings(bodies,types);errors.extend(observer_errors)
    from layout_bindings import check as check_layout_bindings
    layout_errors, layout_contract=check_layout_bindings(bodies);errors.extend(layout_errors)
    exports, transfers=payload_boundaries(data,{'pre_admission_blocks':sorted(previous)})
    errors.extend(exports)
    metadata={KERNEL+'protected::PermissionBinding'}
    for inventory in data:
        for owner in inventory['storage_schema']:
            if not owner['local']:continue
            if owner['id'] in declared or (kernel(owner['id']) and owner['id'] not in CARRIERS|metadata):
                for field in owner['fields']:
                    for problem in types.violations(field['shape'],stops=CARRIERS|metadata):
                        errors.append({'kind':'unclassified-executable-storage','field':field['id'],'detail':problem})
    nodes={(name,block['block']):block for name,body in bodies.items() for block in body['blocks']}
    edges={(source,target) for source,targets in adjacency.items() for target in targets}
    # Only protected protocol/callable payload entries are sinks. Ordinary
    # library closures remain graph edges, not automatically executed payloads.
    # Definite structural/effect violations cannot be certified regardless of
    # reachability. Preserve the rejection and avoid solving an already invalid
    # candidate. Accepted programs still require the independent UNSAT query.
    if errors or bypasses or unsupported_reachable:
        certificate={'solver':'not-run','reason':'structural-or-effect-rejection'}
    else:
        certificate=m.solve(data[0].get('_profile','all'),'protected-contracts',sorted(roots),nodes,edges,list(sinks))
        if certificate['solver']!='unsat':errors.append({'kind':'routing-certificate-not-unsat','solver':certificate['solver']})
    # Sinks must actually be reachable from an approved operation. Merely
    # failing to find a pre-admission path is insufficient for private code.
    post = set()
    pending = [node for targets in guard_targets.values() for node in targets]
    while pending:
        node = pending.pop()
        if node not in post:
            post.add(node)
            pending.extend(adjacency[node])
    guarded = sorted(node for node in (sinks.keys() & post) - previous.keys()
                     if bodies[node[0]]['closure'] and kernel(bodies[node[0]]['canonical_id'])
                     and sinks[node] in ('application-protocol', 'application-callable'))
    return {'status': 'registered-payload-confinement-checked' if not errors and not bypasses and not unsupported_reachable else 'rejected',
        'guarded_sites': guarded if certificate['solver'] == 'unsat' else [],
        'resource_contract':resource_contract, 'observer_contract':observer_contract, 'layout_contract':layout_contract,
        'routing_certificate':certificate,
        'errors': errors, 'unguarded_payload_entries': bypasses, 'unsupported_reachable': unsupported_reachable,
        'opaque_payload_fields': stores, 'protocol_references': references, 'kernel_roots': sorted(roots),
        'reachable_blocks_without_admission': len(previous), 'callable_flow_constraints': len(constraints),
        'context_scope_contracts': context_scopes,
        'legacy_callable_fields_requiring_construction_proof': sorted(legacy_stores),
        'discovered_contracts': contracts,
        'pre_admission_blocks':sorted(previous), 'ownership_transfers':transfers,
        'scope': 'Compiler inventory of raw Screen/Element storage/references, opaque body visibility/returns, and conservative callable-type forwarding from kernel entries to the single admission cut. All contract-owned protected payloads are compiler-discovered; raw protocol storage/references, payload export and reachable unknown forwarding reject the certificate. Authorization decisions, ordinary Rust/standard-library semantics and arbitrary admitted application effects are interface assumptions; legacy standalone APIs are outside protected registration.'}


def check(profile):
    # Validate source/inventory receipts before consuming any compiler facts.
    graph = m.graph(profile)
    data=[json.loads((m.OUT / profile / (crate + '.json')).read_text()) for crate in m.CRATES]
    data[0]['_profile']=profile
    import effect_gate
    check_keys([b for crate in data for b in crate["bodies"]])
    import widget_gate
    widget_gate.check_surface(data[0], profile)
    widget_entries, widget_sites = widget_gate.check(data[1], profile)
    reviewed = effect_gate.check(profile, data)
    import compiled_bindings
    compiled_bindings.check(profile, data)
    result = analyze(data)
    gaps = effect_gate.obligations(graph, result['legacy_callable_fields_requiring_construction_proof'])
    # The separate state-schema job checks exact correspondence with rustdoc.
    # Join against actual compiler-discovered carriers, never proof_input labels.
    import state_schema
    schema = json.loads(state_schema.BASELINE.read_text())
    types = schema['common'] | schema['profiles'][profile]
    require(types and schema['common'], 'Empty state inventory')
    carriers = {item['owner'] for item in result['discovered_contracts']
                if item['generated'] and item['role'] == 'carrier'}
    gaps.extend({'kind': 'unbound-capability', 'type': name}
                for name in state_schema.unbound_capabilities(types) if name not in carriers)
    import service_proof
    import builder_proof
    commands = service_proof.prove(profile, data)
    hooks = builder_proof.protected_ingress(data)
    if result['status'] == 'registered-payload-confinement-checked':
        storage = widget_gate.checked_storage(types, data[0]['bodies'])
        # The checked constructor and dispatch graph above must be complete
        # before this single application entry can be linked to its proof.
        once_sites = {(name, 0, 'fairing::access::once::OnceAction::perform')
                      for name, body in graph[0].items()
                      if body['canonical_id'] == 'fairing::access::once::Impl::bind_action::Closure'}
        require(len(once_sites) == 1, 'Missing unique admitted action entry')
        token_sites = {(name, 0, CALL_ONCE) for name, body in graph[0].items()
                       if body['impl_owner'] == TOKEN}
        require(len(token_sites) == 1, 'Missing unique token consumption')
        result['direct_fn_once'] = widget_gate.direct_once_inventory(graph[0], widget_sites | token_sites)
        gaps, evidence = effect_gate.partition(gaps, set(result['guarded_sites']), commands, types,
                                              carriers, hooks, widget_sites, storage, once_sites | token_sites)
        import policy_boundary
        from protected_contracts import receipt
        receipt(m.ROOT / 'target/assurance/central-mediation/kernel-proof.json',
                'shared-production-admission-kernel-verified')
        gaps, policies = policy_boundary.partition(profile, graph[0], gaps)
        evidence.extend(policies)
        # Regenerate the private declarations in this job too. A stale alias
        # or an unsealed metadata trait must not suffice for a routing receipt.
        state_schema.build(profile)
        current = {}
        for package in state_schema.PACKAGES:
            path = state_schema.OUT / profile / (package.replace('-', '_') + '.json')
            current.update(state_schema.extract(path))
        require(types == current, 'Stale compiler type evidence in ' + profile)
        gaps, decision = widget_gate.policy_read(data[1], gaps)
        evidence.extend(decision)
        opaque = widget_gate.opaque_callback_fields(data, gaps, current, carriers)
        covered = {g.get('type', g.get('field')) for g in opaque}
        remaining = []
        key = KERNEL + 'protected::PermissionKey'
        domain = key + '::domain'
        fields, = [o['fields'] for o in data[0]['storage_schema'] if o['id'] == key and o['local']]
        require(len(fields) == 2 and fields[0]["type"] == "&'static str" and fields[1]['id'] == domain
                and fields[1]['shape'] == {'kind':'adt', 'id':'core::marker::PhantomData',
                     'arguments':[{'index':0,'value':{'kind':'callable'}}]}, 'Executable permission marker')
        for g in gaps:
            if g['kind'] in ('callable-storage','unbound-capability') and g.get('type',g.get('field')) in covered:
                continue
            if (g['kind'] == 'callable-storage' and g['field'] == domain
                    or g['kind'] == 'unbound-capability' and g['type'] == key):
                evidence.append(dict(g, proof='phantom-domain-no-runtime-payload'))
            elif g['kind'] == 'unresolved-dispatch' and g['callee'] == KERNEL+'protected::PermissionValue::grant':
                # permission_seal + check_keys: only a static name is copied.
                # The separate access decision remains a distinct obligation.
                evidence.append(dict(g, proof='sealed-static-grant-read'))
            else:
                remaining.append(g)
        require(len(remaining) + len(opaque) + sum(g['proof'] in
                ('phantom-domain-no-runtime-payload', 'sealed-static-grant-read') for g in evidence)
                == len(gaps), 'Overlapping typed storage evidence')
        gaps = remaining
        evidence.extend(opaque)
        # A verified dispatch covers its exact edge, never the effects in its body.
        import responsibility
        gaps, calculations = effect_gate.classify_calls(graph, gaps, widget_entries,
                                                        responsibility.closed_traits(profile),
                                                        responsibility.hidden_types(profile))
        import host_contracts
        from contract_types import Types
        definitions = Types(data, trusted_host=False).definitions
        gaps, host = host_contracts.partition(graph[0], definitions, gaps)
        import credential_writes
        gaps, writes = credential_writes.partition(profile, graph[0], gaps)
        import setting_writes
        gaps, commands_built = setting_writes.partition(graph[0], gaps)
        writes = writes + commands_built
        if profile == 'all':
            gaps, decided = service_proof.authority_sources(graph[0], gaps)
            writes = writes + decided
        gaps, hosted = service_proof.host_entries(graph[0], gaps)
        writes = writes + hosted
        import auth_flow
        gaps, bound = auth_flow.partition(profile, data, gaps)
        writes = writes + bound
        gaps, settled = effect_gate.settle(data, current, carriers | {KERNEL_CALLBACK, PAINTER_SLOT}, gaps)
        writes = writes + settled
        result['discharged_effects'] = evidence + calculations + host + writes
        result['read_only_calculations'] = sum(c['proof'] == 'read-only-mir' for c in calculations)
        result['local_closure_calls'] = sum(c['proof'] == effect_gate.LOCAL_CALL for c in calculations)
        result['product_trait_calls'] = dict(Counter(c['proof'] for c in calculations if c['proof'] in (
            effect_gate.IMPL_CALL, effect_gate.CLOSED_CALL, effect_gate.VALUE_CALL, effect_gate.FORWARDED)))
        # This review only annotates pending sites. It cannot grant an admission.
        import responsibility
        result['responsibility'] = responsibility.review(
            profile, responsibility.inventory(profile, graph[0]), gaps, result['discharged_effects'])
    result.update(widget_entries=widget_entries, reviewed_effect_sites=reviewed, unresolved_effects=gaps)
    if gaps:
        result['status'] = 'rejected'
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--skip-build', action='store_true')
    args = parser.parse_args()
    before = m.source_hashes()
    output = m.ROOT / 'target/assurance/central-mediation'
    output.mkdir(parents=True, exist_ok=True)
    path = output / 'confinement.json'
    path.unlink(missing_ok=True)
    reports = {}
    for profile in ['all', 'minimal']:
        if not args.skip_build:
            m.build(profile)
        reports[profile] = check(profile)
    require(before == m.source_hashes(), 'Sources changed while checking the admission cut')
    path.write_text(json.dumps({'profiles': reports, 'inputs': before}, indent=2) + '\n')
    print(json.dumps({p: {k: v[k] for k in ['status', 'errors', 'unguarded_payload_entries', 'unsupported_reachable']} for p, v in reports.items()}, indent=2))
    raise SystemExit(0 if all(r['status'] == 'registered-payload-confinement-checked' for r in reports.values()) else 1)


if __name__ == '__main__':
    main()
