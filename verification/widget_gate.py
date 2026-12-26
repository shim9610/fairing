"""All compiled public GUI entry points must have the sealed dispatch shape."""
import hashlib
import json
from pathlib import Path
import re
from validation import require

KERNEL = 'fairing_widgets::kernel::'
DISPATCH = KERNEL + 'dispatch'
GUI = re.compile(r"^&(?:mut )?(?:egui::(?:Ui|Painter|Context|InputState|Response)|cx::WidgetCx)(?:<.*>)?$")
UNWRAP = {'core::option::Impl::' + k for k in ('unwrap_or', 'unwrap_or_else', 'flatten', 'unwrap_or_default')}


def is_entry(b):
    if b['closure']:
        return False
    args = b['locals'][1:b['argument_count'] + 1]
    if b['impl_owner'] == 'fairing_widgets::widgets::painters::PainterSlot':
        return True
    if not (b['public'] or b['impl_protocol']):
        return False
    return (any(GUI.fullmatch(a['type']) and not (
                a['local'] == 1 and b['impl_owner'] == 'fairing_widgets::cx::WidgetCx'
                and b['id'].endswith('::reborrow')) for a in args)
            or b['id'].split('::')[-1] in {'paint', 'paint_display_warning', 'paint_image_preview'})


def wrapper(b, by_id):
    name = b['id']
    fail = 'Missing or non-exclusive widget admission: ' + name
    require(len(b['blocks']) == 3, fail)
    entry, unwrap, ret = b['blocks']
    require(entry.get('canonical_callee') == DISPATCH and entry['successors'] == [1]
            and unwrap.get('canonical_callee') in UNWRAP and unwrap['successors'] == [2]
            and ret['kind'] == 'return' and not ret['statements'], fail)
    require(all(re.match(r'^_\d+ = ', s) for block in (entry, unwrap)
                for s in block['statements']), 'Effect outside widget admission: ' + name)
    require(unwrap['argument_values'][0] == entry['destination_value'], fail)
    security, target, operation = entry['arguments']
    arguments = b['locals'][1:b['argument_count'] + 1]
    direct = [a['local'] for a in arguments if a['shape'].get('id') == KERNEL + 'SecurityContext']
    contexts = [a['local'] for a in arguments if 'cx::WidgetCx<' in a['type']]
    require(len(direct) + len(contexts) == 1, 'Missing or ambiguous security context: ' + name)
    if direct:
        require(security['value'] == f'copy _{direct[0]}' and not any(
            s.startswith(f'_{direct[0]} = ') for s in entry['statements']), 'Replaced security input: ' + name)
    else:
        local = security['value'].removeprefix('move ')
        require(re.fullmatch(r'_\d+', local) and
                [s for s in entry['statements'] if s.startswith(local + ' = ')] ==
                [f"{local} = copy ((*_{contexts[0]}).0: kernel::SecurityContext<'_>)"],
                'Detached widget policy: ' + name)
    require(target['value'] in ('copy _1', 'move _1', 'const kernel::Primitive')
            and operation['type'].startswith('{closure@')
            and entry['closure_arguments'] == ['fairing_widgets::' + name + '::{closure#0}'], fail)
    if b['impl_owner'] and b['impl_owner'].split('::')[-1] in b['locals'][1]['type']:
        require(target['value'] != 'const kernel::Primitive', 'Detached widget receiver: ' + name)
    if unwrap['canonical_callee'].endswith('::unwrap_or_else'):
        require(len(unwrap['closure_arguments']) == 1, fail)
        fallback = by_id[unwrap['closure_arguments'][0]]
        calls = [q.get('canonical_callee') for q in fallback['blocks'] if q['kind'] == 'call']
        require(calls in ([KERNEL + 'denied'], [KERNEL + 'denied', 'alloc::vec::Impl::new']) and all(
            re.match(r'^_\d+ = ', s) for q in fallback['blocks'] for s in q['statements']), fail)


BASELINE = Path(__file__).with_name('widget-signatures.json')
CONTROL = KERNEL + 'Control'
OUTPUT = KERNEL + 'ControlOutput'


def stable_predicate(predicate):
    # Rustc's debug spelling of late-bound regions contains session-local
    # indices and a crate disambiguator. Keep the crate and entire item path.
    predicate = re.sub(r'DefId\(\d+:\d+ ~ (\w+)\[[0-9a-f]+\]::', r'DefId(\1::', predicate)
    # A closure type is spelled with where it stands. Its file is kept; its line
    # moves with every edit above it and is no part of the signature.
    return re.sub(r'(\{closure@[^{}:]+):\d+:\d+: \d+:\d+\}', r'\1}', predicate)


def signatures(inventory):
    # Independent of GUI recognition. Include private trait implementations,
    # including blanket implementations, and the internal kernel helpers.
    modules = {}
    for b in inventory['bodies']:
        if b['closure'] or not (b['public'] or b['impl_protocol'] or b['id'].startswith('kernel::')):
            continue
        module = (b['impl_owner'] or inventory['crate'] + '::' + b['id']).split('::')[:2]
        args = [stable_predicate(a['type']) for a in b['locals'][1:b['argument_count'] + 1]]
        bounds = sorted(stable_predicate(c['predicate']) for c in b['bounds'])
        record = [b['id'], b['visibility'], b['impl_owner'], b['impl_protocol'], args,
                  stable_predicate(b['return_type']), bounds]
        modules.setdefault('::'.join(module), []).append(json.dumps(record))
    return {k: hashlib.sha256('\n'.join(sorted(v)).encode()).hexdigest() for k, v in modules.items()}


def check_binding(inventory):
    # These are distinct from public helper arguments. The shell and the
    # reborrow path must copy the original context, not mint a public one.
    bodies = {b['id']:b for b in inventory['bodies']}
    def blocks(name):
        require(name in bodies, 'Missing binding path: '+name)
        return bodies[name]['blocks']

    if inventory['crate'] == 'fairing':
        prefix = "screen::cx::Cx::<'a>::"
        # Check both discriminants and both successors. Even a well-typed
        # substitution of standalone() on Some must fail.
        for method, base, local in [('widgets',1,8), ('security',0,2)]:
            path = blocks(prefix+method)
            fail = 'Detached security context: '+method
            require(len(path)==base+5, fail)
            branch, invalid, public, protected, ret = path[base:]
            if base:
                require(path[0]['successors']==[1] and path[0]['callee'].endswith('::unique')
                        and all(re.match(r'^_\d+ = ',s) for q in path[:2] for s in q['statements']), fail)
            require(branch['statements'][-2:] == [
                    f"_{local} = &((*_1).0: std::option::Option<screen::cx::ProtectedBinding<'_>>)",
                    f"_{local+1} = discriminant((*_{local}))"]
                    and branch['terminator']==f'switchInt(move _{local+1}) -> [0: bb{base+2}, 1: bb{base+3}, otherwise: bb{base+1}]'
                    and invalid['kind']=='unreachable' and ret['kind']=='return' and not ret['statements']
                    and public['successors']==protected['successors']==[base+4]
                    and protected['statements']==[
                        f"_{local+2} = &(((*_{local}) as Some).0: screen::cx::ProtectedBinding<'_>)",
                        f"_{local+3} = copy ((*_{local+2}).0: fairing_widgets::kernel::ProtectedContext<'_>)"]
                    and protected['destination_value']['local']==0,fail)
            if base:
                require(not public['statements'] and public['callee']=="fairing_widgets::WidgetCx::<'a>::standalone"
                        and public['destination_value']['local']==0
                        and protected['callee']=="fairing_widgets::WidgetCx::<'a>::protected"
                        and [a['value'] for a in protected['arguments']]==['move _11','copy _2'], fail)
            else:
                require(public['kind']=='goto' and public['statements']==['_0 = const SHELL_UI']
                        and protected['callee']=="fairing_widgets::kernel::ProtectedContext::<'a>::security"
                        and [a['value'] for a in protected['arguments']]==['move _5'],fail)
        read, invalid, empty, inherited, ret = blocks(prefix+'authority_path')
        require(read['statements']==[
                    "_2 = &((*_1).0: std::option::Option<screen::cx::ProtectedBinding<'_>>)",
                    "_3 = discriminant((*_2))"]
                and read['terminator']=='switchInt(move _3) -> [0: bb2, 1: bb3, otherwise: bb1]'
                and invalid['kind']=='unreachable'
                and empty['kind']==inherited['kind']=='goto' and empty['successors']==inherited['successors']==[4]
                and empty['statements']==["_0 = std::option::Option::<&access::mediation::AuthorityPath<'_>>::None"]
                and inherited['statements']==[
                    "_4 = &(((*_2) as Some).0: screen::cx::ProtectedBinding<'_>)",
                    "_5 = no_retag copy ((*_4).1: &access::mediation::AuthorityPath<'_>)",
                    "_0 = std::option::Option::<&access::mediation::AuthorityPath<'_>>::Some(copy _5)"]
                and ret['kind']=='return' and not ret['statements'], 'Parent authority path not inherited')
        return

    prefix = "cx::WidgetCx::<'a>::"
    fail = 'Detached WidgetCx authority'
    constructors = [(name,field['value']) for name,body in bodies.items()
                    for c in body['constructions'] for field in c['fields']
                    if field['field']=='fairing_widgets::cx::WidgetCx::security']
    require(sorted(constructors)==[(prefix+'bind','copy _1'),(prefix+'reborrow','move _2')],fail)
    read, = blocks(prefix+'security')
    require(read['kind']=='return' and read['statements']==["_0 = copy ((*_1).0: kernel::SecurityContext<'_>)"],fail)
    issue, bind, ret = blocks(prefix+'protected')
    require(issue['callee']=="kernel::ProtectedContext::<'a>::security"
            and [a['value'] for a in issue['arguments']]==['copy _1']
            and issue['successors']==[1] and bind['callee']==prefix+'bind'
            and bind['argument_values'][0]==issue['destination_value']
            and bind['destination_value']['local']==0 and bind['successors']==[2]
            and ret['kind']=='return' and not any(q['statements'] for q in (issue,bind,ret)),fail)
    make, = blocks(prefix+'bind')
    require(make['kind']=='return' and all(re.match(r'^_(?!1 )\d+ = ',s) for s in make['statements']),fail)
    defs = [s for q in blocks(prefix+'reborrow') for s in q['statements'] if s.startswith('_2 = ')]
    require(defs == ["_2 = copy ((*_1).0: kernel::SecurityContext<'_>)"],fail)


def check_issuance(bodies):
    issuers = {b['id']: b for b in bodies if any(
        f['owner'] in (KERNEL + 'Policy', KERNEL + 'SecurityContext', KERNEL + 'ProtectedContext') for f in b['constructions'])}
    expected = {
        "kernel::Policy::<'a>::new": ["_0 = kernel::Policy::<'_> { check: copy _1 }"],
        "kernel::Policy::<'a>::context": [
            "_0 = kernel::ProtectedContext::<'_> { policy: copy _1 }"],
        "kernel::ProtectedContext::<'a>::security": [
            "_3 = no_retag copy (_1.0: &kernel::Policy<'_>)",
            "_2 = std::option::Option::<&kernel::Policy<'_>>::Some(copy _3)",
            "_0 = kernel::SecurityContext::<'_> { policy: move _2 }"],
        "kernel::SecurityContext::<'static>::public": [
            "_1 = std::option::Option::<&kernel::Policy<'_>>::None",
            "_0 = kernel::SecurityContext::<'_> { policy: move _1 }"],
    }
    require(issuers.keys() == expected.keys(), 'Unknown policy issuer')
    for name, body in issuers.items():
        blocks = body['blocks']
        require(len(blocks) == 1 and blocks[0]['kind'] == 'return'
                and blocks[0]['statements'] == expected[name], 'Invalid policy binding: ' + name)


def callback_sites(bodies):
    """Only the closure bound to the approved receiver may invoke F."""
    prefix = 'kernel::Callback::<F>::'
    by_id = {b['id']: b for b in bodies if b['id'].startswith(prefix)}
    sites = set()
    once = 'core::ops::function::FnOnce::call_once'
    for n in range(1, 4):
        name = prefix + f'call{n}'
        closure = name + '::{closure#0}'
        full = 'fairing_widgets::' + closure
        fail = 'Callback approval or argument substitution: ' + name
        for key, callee, args in (
            (name, DISPATCH, ['copy _2', 'copy _1', f'move _{3+n}']),
            (closure, once, ['move _3', 'move _4']),
        ):
            require(key in by_id and len(by_id[key]['blocks']) == 2, fail)
            q, ret = by_id.pop(key)['blocks']
            require(q.get('canonical_callee') == callee and q['successors'] == [1]
                    and [a['value'] for a in q['arguments']] == args
                    and q['destination_value']['local'] == 0
                    and ret['kind'] == 'return' and not ret['statements'], fail)
            if key == name:
                fields = ', '.join(f'{c}: move _{3+i}' for i,c in enumerate('abc'[:n]))
                require(q['closure_arguments'] == [full] and len(q['statements']) == 1
                        and re.fullmatch(fr'_{3+n} = \{{closure@[^}}]+\}} ' +
                                         re.escape('{ ' + fields + ' }'), q['statements'][0]), fail)
            else:
                values = ', '.join(f'move _{5+i}' for i in range(n)) + (',' if n == 1 else '')
                require(q['statements'] == ['_3 = move (_2.0: F)',
                        *[f'_{5+i} = move (_1.{i}: {c})' for i,c in enumerate('ABC'[:n])],
                        f'_4 = ({values})'], fail)
                sites.add((full, q['block'], once))
    require(set(by_id) == {prefix + k for k in ('new','by_mut','by_ref','boxed','boxed_ref')}
            and all(q.get('canonical_callee') in (None, 'alloc::boxed::Impl::new')
                    and not q.get('callable_trait') for b in by_id.values() for q in b['blocks']),
            'Unchecked callback operation')
    for method, signature in [('boxed', 'std::ops::Fn(A) -> R'),
                              ('boxed_ref', "for<'a> std::ops::Fn(&'a A) -> R")]:
        entry, ret = by_id[prefix + method]['blocks']
        boxed = 'std::boxed::Box<dyn ' + signature + '>'
        require(entry.get('canonical_callee') == 'alloc::boxed::Impl::new'
                and entry['statements'] == ['_4 = move (_1.0: F)']
                and entry['destination_value']['local'] == 3 and entry['successors'] == [1]
                and [a['value'] for a in entry['arguments']] == ['move _4']
                and ret['kind'] == 'return' and ret['statements'] == [
                    f'_2 = move _3 as {boxed} (PointerCoercion(Unsize, Implicit))',
                    f'_0 = kernel::Callback::<{boxed}>(move _2)'], 'Detached callback during boxing')
    for method, statements in {
        'new': ['_0 = kernel::Callback::<F>(copy _1)'],
        'by_ref': ['_2 = &((*_1).0: F)', '_0 = kernel::Callback::<&F>(copy _2)'],
        'by_mut': ['_2 = &mut ((*_1).0: F)', '_0 = kernel::Callback::<&mut F>(copy _2)'],
    }.items():
        ret, = by_id[prefix + method]['blocks']
        require(ret['kind'] == 'return' and ret['statements'] == statements,
                'Detached callback during binding: ' + method)
    return sites


def checked_storage(types, bodies):
    """Join rustdoc field types to the compiled binder and checked consumer."""
    wrapper = KERNEL + 'Callback'
    grid = 'fairing::layout::Grid'
    fields = {f['name']: f['type'] for f in types[grid]['fields']}
    methods = {b['id']: b for b in bodies if b['id'].startswith("layout::Grid::")}
    proof = {}
    for name, method in [('cell_height', 'boxed'), ('fill_with', 'boxed_ref')]:
        fail = 'Grid callback escaped its carrier: ' + name
        option = fields[name].get('resolved_path', {})
        require(option.get('symbol') == 'core::option::Option', fail)
        args = option['args']['angle_bracketed']['args']
        require(len(args) == 1, fail)
        alias = args[0]['type'].get('resolved_path', {}).get('symbol')
        require(alias in types and types[alias]['kind'] == 'type_alias'
                and types[alias]['type'].get('resolved_path', {}).get('symbol') == wrapper, fail)
        setter = methods["layout::Grid::<'a, T>::" + name]
        entry, pack, store = setter['blocks'][:3]
        require(entry.get('callee') == wrapper + '::<F>::' + method
                and not entry['statements'] and entry['successors'] == [1, 4]
                and [a['value'] for a in entry['arguments']] == ['copy _2']
                and entry['destination_value']['shape'].get('id') == wrapper
                and entry['destination_value']['local'] == 4, fail)
        boxed = setter['locals'][4]['type']
        index = list(fields).index(name)
        slot = 'std::option::Option<' + boxed + '>'
        require(pack['statements'] == [f'_3 = std::option::Option::<{boxed}>::Some(move _4)']
                and pack['kind'] == 'drop' and pack['successors'] == [2, 3]
                and store['statements'] == [f'(_1.{index}: {slot}) = move _3', '_0 = move _1']
                and store['kind'] == 'return', fail)
        # The policy provenance and absence of raw calls in these bodies are
        # checked separately by check_layout_bindings before this join.
        receiver = boxed if method == 'boxed' else boxed.replace('Callback<', 'Callback<&', 1)
        calls = [q for b in methods.values() for q in b['blocks']
                 if q.get('callee') == wrapper + '::<F>::call1'
                 and q['arguments'][0]['type'] == receiver]
        require(len(calls) == 1, fail)
        proof[grid + '::' + name] = alias
    return proof


def check_layout_bindings(bodies):
    from contract_types import Values, normalized_borrow
    seen = []
    for b in bodies:
        if not b['id'].startswith('layout::'):
            continue
        for q in b['blocks']:
            require(not q.get('callable_trait') and not q.get('indirect_function')
                    and not q.get('local_protocol'), 'Raw layout callback: ' + b['id'])
            if q.get('callee') == 'layout::transit::steer':
                v = Values(b)
                args = q['argument_values']
                exit_op = v.operand(args[4])
                require(b['id'] == 'layout::transit::transit'
                        and normalized_borrow(v.operand(args[3])) == ('parameter',2)
                        and exit_op[0] == 'constant'
                        and exit_op[1].endswith('{<K as layout::transit::Transit>::exit}>'),
                        'Unbound transition exit')
            if not q.get('callee','').startswith(KERNEL + 'Callback::<F>::call'):
                continue
            args = q['argument_values']
            v = Values(b)
            policy = v.operand(args[1])
            fail = 'Incorrect layout callback authority: ' + b['id']
            if b['id'] == 'layout::rows::accordion':
                require(policy == ('parameter',3), fail)
            else:
                require(policy and policy[:2] == ('call','fairing::screen::cx::Impl::security')
                        and len(policy[3]) == 1, fail)
                source = normalized_borrow(policy[3][0])
                require(source and source[0] in ('field','parameter'), fail)
                if b['id'] == 'layout::transit::steer':
                    require(source == ('parameter',4) and v.operand(args[0]) == ('parameter',5)
                            and v.operand(args[3]) == ('parameter',2), fail)
                elif b['id'] == 'layout::transit::transit' and len(args) == 4:
                    enter = v.operand(args[0])
                    require(source == ('parameter',2) and enter[0] == 'constant'
                            and enter[1].endswith('{<K as layout::transit::Transit>::enter}>'), fail)
                elif len(args) > 3:
                    require(source == normalized_borrow(v.operand(args[3])), fail)
                else:
                    require(b['id'].startswith("layout::Grid::") and source in (
                        ('parameter',3), ('field',('parameter',1),None,0)), fail)
            seen.append(b['id'])
    require(len(seen) == 21, 'Layout callback coverage changed: ' + str(seen))


def check_surface(inventory, profile):
    if inventory['crate'] == 'fairing':
        check_layout_bindings(inventory['bodies'])
    check_binding(inventory)
    actual = signatures(inventory)
    expected = json.loads(BASELINE.read_text())[profile][inventory['crate']]
    drift = sorted(k for k in actual.keys() | expected.keys() if actual.get(k) != expected.get(k))
    require(not drift, 'Unreviewed compiled signature changes: ' + str(drift))


def render(b):
    fail = 'Unapproved render signature: ' + b['id']
    require(b['argument_count'] == 1 and b['id'].endswith('::render'), fail)
    arg = b['locals'][1]['shape']
    require(arg.get('id') == KERNEL + 'Approved' and
            [a['value'].get('id') for a in arg['arguments']] == [b['impl_owner'], KERNEL + 'Frame'], fail)
    first = b['blocks'][0]
    require(first.get('canonical_callee') == KERNEL + 'Impl::into_frame'
            and [a['value'] for a in first['arguments']] == ['copy _1']
            and all(re.fullmatch(r'_\d+ = const false', s) for s in first['statements']), fail)


def check_show(b):
    fail = 'Non-exclusive Control dispatch'
    require(any(c['self_type'] == 'W' and c['trait'] == CONTROL for c in b['bounds']), fail)
    blocks = b['blocks']
    require(len(blocks) == 7, fail)
    issue, branch, unreachable, deny, run, fallback, ret = blocks
    require(issue.get('canonical_callee') == KERNEL + 'approve'
            and issue['statements'] == ["_5 = copy ((*_3).0: kernel::SecurityContext<'_>)",
                                         "_6 = kernel::Frame::<'_, '_, '_> { ui: copy _2, cx: copy _3 }"]
            and [a['value'] for a in issue['arguments']] == ['move _5', 'copy _1', 'move _6']
            and issue['successors'] == [1] and issue['destination_value']['local'] == 4
            and branch['statements'] == ['_7 = discriminant(_4)']
            and branch['terminator'] == 'switchInt(move _7) -> [0: bb4, 1: bb3, otherwise: bb2]'
            and unreachable['kind'] == 'unreachable'
            and run.get('canonical_callee') == CONTROL + '::render'
            and run['statements'] == ["_8 = move ((_4 as Ok).0: kernel::Approved<W, kernel::Frame<'_, '_, '_>>)"]
            and [a['value'] for a in run['arguments']] == ['copy _8']
            and deny.get('canonical_callee') == KERNEL + 'denied' and deny['successors'] == [5]
            and deny['statements'] == ["_9 = move ((_4 as Err).0: kernel::Frame<'_, '_, '_>)",
                                       '_12 = no_retag copy (_9.0: &mut egui::Ui)', '_11 = &(*_12)']
            and [a['value'] for a in deny['arguments']] == ['move _11']
            and not fallback['statements'] and len(fallback['argument_values']) == 1
            and fallback.get('canonical_callee') == OUTPUT + '::denied'
            and deny['destination_value'] == fallback['argument_values'][0]
            and all(q['successors'] == [6] and q['destination_value']['local'] == 0 for q in (run, fallback))
            and ret['kind'] == 'return' and not ret['statements'], fail)
    return {('fairing_widgets::' + b['id'], q['block'], q['canonical_callee'])
            for q in (run, fallback)}


def auxiliary_sites(bodies):
    """Prove the two generic call edges, never the contents of their callbacks."""
    by_id = {b['id']:b for b in bodies}
    execute = KERNEL+'FairingElement::execute'
    once = 'core::ops::function::FnOnce::call_once'
    fail = 'Non-exclusive auxiliary dispatch'
    # There is one blanket implementation. No concrete override may introduce
    # an alternative consumer of Approved.
    require([b['id'] for b in bodies if b['impl_protocol']==KERNEL+'FairingElement' and not b['closure']
                    ]==['kernel::FairingElement::execute'],fail)
    calls = [(b['id'], q['block']) for b in bodies for q in b['blocks']
             if q.get('canonical_callee')==execute]
    require(calls==[('kernel::dispatch',5)], fail)
    blocks = by_id['kernel::dispatch']['blocks']
    require(len(blocks)==13,fail)
    issue, ok, test, branch, invalid, run, deny, skip, wrap, ret = blocks[:10]
    def call(q, callee, args, out, successors):
        require(q.get('canonical_callee')==callee and q['destination_value']['local']==out
                and [a['value'] for a in q['arguments']]==args and q['successors']==successors,fail)
    call(issue, KERNEL+'approve', ['copy _1','copy _2','copy _3'], 7, [1])
    call(ok,'core::result::Impl::ok',['move _7'],6,[2])
    call(test,'core::ops::try_trait::Try::branch',['move _6'],5,[3])
    require(issue['statements']==['_12 = const false'] and not ok['statements'] and not test['statements']
            and branch['statements']==['_8 = discriminant(_5)']
            and branch['terminator']=='switchInt(move _8) -> [0: bb5, 1: bb6, otherwise: bb4]'
            and invalid['kind']=='unreachable' and run['statements']==[
                '_9 = move ((_5 as Continue).0: kernel::Approved<T, F>)','_12 = const true',
                '_4 = move _9','_12 = const false','_11 = move _4'],fail)
    call(run,execute,['move _11'],10,[8,10])
    require(deny.get('canonical_callee')=='core::ops::try_trait::FromResidual::from_residual'
            and not deny['statements'] and deny['successors']==[7]
            and skip['statements']==['_12 = const false'] and skip['kind']==wrap['kind']=='goto'
            and skip['successors']==wrap['successors']==[9]
            and wrap['statements']==['_0 = std::option::Option::<R>::Some(move _10)','_12 = const false']
            and ret['kind']=='return' and not ret['statements']
            and all(q['cleanup'] and q['kind'] in ('switch','drop','unwind') and not q['statements']
                    and all(n>=10 for n in q['successors']) for q in blocks[10:]),fail)
    invoke, end = by_id['kernel::FairingElement::execute']['blocks']
    call(invoke,once,['move _2','move _3'],0,[1])
    require(invoke['statements']==['_2 = move (_1.1: F)','_4 = move (_1.0: Self)','_3 = (move _4,)']
            and end['kind']=='return' and not end['statements'],fail)
    return {(DISPATCH,run['block'],execute),(execute,invoke['block'],once)}


def direct_once_inventory(bodies, verified):
    """Close the FnOnce inventory against actual consuming proofs.
    TLS forwarding is audited separately and stays in the residual ledger.
    """
    from collections import Counter
    from contract_types import Values
    fn = 'core::ops::function::FnOnce::call_once'
    tls = "kernel::_::<impl kernel::POLICY<'static>>::"
    observed, forwarded, users = set(), set(), []
    for name, b in bodies.items():
        for q in b['blocks']:
            target = q.get('callee', '')
            if target in (tls+'with', tls+'set'):
                require(name.startswith('fairing_widgets::kernel::') and q['local_callee']
                        and len(q['closure_arguments']) == 1, 'Unbound scope caller')
                users.append((name, target.split('::')[-1], q['closure_arguments'][0]))
            if q.get('canonical_callee') != fn:
                continue
            edge = (name, q['block'], fn)
            observed.add(edge)
            if name in ('fairing_widgets::'+tls+'set', 'fairing_widgets::'+tls+'with'):
                index = 3 if name.endswith('::set') else 2
                require(Values(b).operand(q['argument_values'][0]) == ('parameter', index)
                        and q['destination_value']['local'] == 0, 'Detached TLS callback')
                pending, seen = list(q['successors']), set()
                while pending:
                    idx = pending.pop()
                    require(idx != q['block'], 'Replayed TLS callback')
                    if idx not in seen:
                        seen.add(idx)
                        pending.extend(b['blocks'][idx]['successors'])
                forwarded.add(edge)
    expected = [(KERNEL+parent, method, KERNEL+parent+'::{closure#'+str(n)+'}')
                for parent, method, n in [('allowed','with',0), ('scoped','with',0), ('scoped2','with',0), ('scoped3','with',0),
                    ('restrict','with',0), ('restrict','set',1), ('restrict::{closure#0}','set',0)]]
    require(Counter(users) == Counter(expected) and len(forwarded) == 2, 'Unclassified TLS forwarding')
    checked = {edge for edge in verified if edge[2] == fn}
    require(observed == checked | forwarded,
            'Unproved direct FnOnce or missing consumer: ' + str(observed ^ (checked | forwarded)))
    return sorted(observed)


def check(inventory, profile='all'):
    bodies = inventory['bodies']
    by_id = {'fairing_widgets::' + b['id']: b for b in bodies}
    check_surface(inventory, profile)
    check_issuance(bodies)
    entries = []
    sites = auxiliary_sites(bodies) | callback_sites(bodies)
    for b in bodies:
        if b['closure']:
            continue
        if b['impl_protocol'] == CONTROL:
            render(b)
        elif b['impl_protocol'] == OUTPUT:
            require(all(q['kind'] == 'return' or (q['cleanup'] and q['kind'] == 'unwind')
                        or (q['kind'] == 'drop' and re.match(r'drop\(_[12]\) ->', q['terminator']))
                        or q.get('canonical_callee') == 'alloc::vec::Impl::new'
                        for q in b['blocks']) and all(re.match(r'^_\d+ = ', s)
                        for q in b['blocks'] for s in q['statements']), 'Effect on control denial: ' + b['id'])
            continue
        elif b['id'] == 'kernel::show':
            sites.update(check_show(b))
        elif b['id'] == "cx::WidgetCx::<'a>::security":
            # check_binding proves a single field read and return, no execution.
            require(is_entry(b), 'Authority read missing from inventory')
        elif is_entry(b):
            wrapper(b, by_id)
        else:
            continue
        entries.append(b['id'])
    constructors = [b['id'] for b in bodies for fact in b['constructions']
                    if fact['owner'] == KERNEL + 'Approved']
    require(constructors == ['kernel::approve'], 'Unexpected widget approval construction')
    require(sorted(entries) == json.loads(BASELINE.read_text())['entries'], 'Widget admission coverage changed')
    require(len(sites) == 7, "Missing compiled widget branches")
    return sorted(entries), sites


def opaque_callback_fields(inventory, gaps, types, owners=frozenset()):
    """Prove storage opacity only. Never infer execution approval from a field."""
    slot = 'fairing_widgets::widgets::painters::PainterSlot'
    callback = KERNEL + 'Callback'
    local = {owner['id']: owner['fields'] for crate in inventory
             for owner in crate['storage_schema'] if owner['local']}
    parameter = {'kind': 'parameter', 'index': 0}
    for name, shape in [(callback, parameter), (slot, {'kind': 'adt', 'id': callback,
                             'arguments': [{'index': 0, 'value': parameter}]})]:
        field, = local[name]
        require(field['shape'] == shape and field['visibility'] == name.rsplit('::', 1)[0],
                'Exposed callback payload: ' + name)
    # Rust privacy confines projections to the defining module. Reject new
    # method or free-function extraction there, including borrowed payloads.
    bodies = inventory[1]['bodies']
    callback_sites(bodies)
    for b in bodies:
        name = b['id']
        if name.startswith('kernel::') and not name.startswith('kernel::Callback::<F>::'):
            for q in b['blocks']:
                for statement in q['statements']:
                    for idx in re.findall(r'\(\(?\*?_(\d+)\)?\.0:', statement):
                        require(not re.match(r'^(?:&(?:mut )?)?kernel::Callback<', b['locals'][int(idx)]['type']),
                                'Unchecked kernel callback projection: ' + name)
    invoke, = [b for b in bodies if b['impl_owner'] == slot and not b['closure']]
    wrapper(invoke, {b['id']: b for b in bodies})
    inner, = [b for b in bodies if b['id'] == invoke['id'] + '::{closure#0}']
    borrow, execute, unwrap, ret = inner['blocks']
    require(borrow.get('callee') == 'kernel::Callback::<F>::by_mut'
            and borrow['statements'] == ['_6 = &mut ((*_2).0: kernel::Callback<F>)']
            and execute.get('callee') == 'kernel::Callback::<F>::call2'
            and execute['argument_values'][0] == borrow['destination_value']
            and unwrap.get('canonical_callee') == 'core::option::Impl::unwrap_or_default'
            and ret['kind'] == 'return' and [q['successors'] for q in inner['blocks']] == [[1], [2], [3], []],
            'Painter bypasses checked carrier')
    def sealed(shape):
        """Every executable leaf of the field sits inside a checked carrier, and there is one."""
        if shape.get('id') in {slot, callback}:
            return True
        inner = [a['value'] for a in shape.get('arguments', [])] + shape.get('values', []) + (
            [shape['value']] if 'value' in shape else [])
        return shape.get('kind') in ('adt', 'reference', 'sequence', 'tuple') and any(map(sealed, inner)) and all(
            sealed(part) or part.get('kind') == 'scalar' or part == {'kind': 'adt', 'id': 'alloc::alloc::Global',
                                                                     'arguments': []} for part in inner)
    fields = {field['id'] for owner in local.values() for field in owner if sealed(field['shape'])}
    direct = [dict(g, proof='private-checked-carrier-storage') for g in gaps
              if (g['kind'] == 'callable-storage' and g['field'] in fields)
              or (g['kind'] == 'unbound-capability' and types[g['type']]['kind'] == 'type_alias'
                  and types[g['type']]['type'].get('resolved_path', {}).get('symbol') == callback)]
    taken = {d.get('type') for d in direct}
    held = [dict(g, proof=CARRIED) for g in gaps
            if g['kind'] == 'unbound-capability' and g['type'] not in taken
            and types[g['type']]['kind'] == 'type_alias' and carried_only(types, g['type'], {slot, callback}, owners)]
    return direct + held


CARRIED = 'alias-stored-only-in-checked-carrier'


POLICY_READ = 'policy-decision-read'


def policy_read(inventory, gaps):
    """The widget kernel reads its policy predicate as a decision and nothing else.

    `Policy::check` is written by the constructor and read at one place, in
    `admits`. That place calls it without arguments and branches on the
    result, and the false edge denies. This covers the field, its type and
    the call. It says nothing about what the application's predicate does.
    """
    kernel, read = 'fairing_widgets::kernel::', ': &dyn std::ops::Fn() -> bool)'
    by = {body['id']: body for body in inventory['bodies']}
    texts = lambda body: [(block, text) for block in body['blocks']
                          for text in block['statements'] + [block.get('terminator', '')]]
    reads = [(body, block, text) for body in by.values() for block, text in texts(body) if read in text]
    built = {body['id'] for body in by.values() for block, text in texts(body) if re.search(r"= kernel::Policy::<'\w+> \{", text)}
    owner, = [o for o in inventory['storage_schema'] if o['id'] == kernel + 'Policy']
    admits = by['kernel::admits']
    blocks = {block['block']: block for block in admits['blocks']}
    calls = [block for block in admits['blocks'] if block.get('callable_trait')]
    require([f['id'] for f in owner['fields']] == [kernel + 'Policy::check']
            and owner['fields'][0]['visibility'] == kernel[:-2]
            and built == {"kernel::Policy::<'a>::new"} and len(reads) == 1 and len(calls) == 1
            and reads[0][:2] == (admits, calls[0]) and not admits['public'], 'Policy predicate read outside the decision')
    call, held = calls[0], reads[0][2].split(' = ')[0]
    answer = call['terminator'].split(' = ')[0]
    branch = blocks[call['successors'][0]]
    require([a['value'] for a in call['arguments']] == ['copy ' + held, 'const ()'] and len(call['successors']) == 1
            and not branch['statements'] and branch['terminator'].startswith(f'switchInt(move {answer}) -> [0: bb')
            and sum(bool(re.search(r'(?<![\w.])' + answer + r'\b', text)) for _, text in texts(admits)) == 2,
            'Policy answer used beyond the decision')
    denied = blocks[int(re.match(r'.*\[0: bb(\d+),', branch['terminator']).group(1))]
    require(denied['statements'] == ['_0 = const false'] and denied.get('callee') is None
            and blocks[denied['successors'][0]]['terminator'] == 'return', 'Refused policy does not deny')
    covered = lambda g: (g['kind'] == 'unresolved-dispatch' and (g['body'], g['block']) == (kernel + 'admits', call['block'])
                         or g.get('field') == kernel + 'Policy::check' or g.get('type') == kernel + 'Policy')
    return ([g for g in gaps if not covered(g)], [dict(g, proof=POLICY_READ) for g in gaps if covered(g)])


def carried_only(types, alias, carriers, owners=frozenset()):
    """Whether every declared type that names `alias` holds it directly inside a checked carrier.

    An alias of a callable names values the host builds. It is storage only
    where a declared type holds it. An alias no declared type holds is left
    open: this check says nothing about values that are never stored. A box
    of the alias is still the carrier's direct payload, and the fields of a
    compiler-discovered carrier in `owners` are private to its kernel.
    """
    parents = []

    def walk(value, parent):
        if isinstance(value, list):
            for item in value:
                walk(item, parent)
        elif isinstance(value, dict):
            path = value.get('resolved_path')
            if isinstance(path, dict):
                symbol = path.get('symbol')
                if symbol == alias:
                    parents.append(parent)
                walk(path.get('args'), parent if symbol == 'alloc::boxed::Box' and parent in carriers else symbol)
            for key, item in value.items():
                if key != 'resolved_path':
                    # Any other type constructor between the carrier and the alias exposes it.
                    walk(item, parent if key in ('args', 'angle_bracketed', 'type') else None)

    for name, item in types.items():
        if name in owners:
            found = len(parents)
            walk(item, None)
            parents[found:] = [name] * (len(parents) - found)
        elif name != alias:
            walk(item, None)
    return bool(parents) and all(parent in carriers | owners for parent in parents)
