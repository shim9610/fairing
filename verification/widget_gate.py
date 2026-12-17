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
    return re.sub(r'DefId\(\d+:\d+ ~ (\w+)\[[0-9a-f]+\]::', r'DefId(\1::', predicate)


def signatures(inventory):
    # Independent of GUI recognition. Include private trait implementations,
    # including blanket implementations, and the internal kernel helpers.
    modules = {}
    for b in inventory['bodies']:
        if b['closure'] or not (b['public'] or b['impl_protocol'] or b['id'].startswith('kernel::')):
            continue
        module = (b['impl_owner'] or inventory['crate'] + '::' + b['id']).split('::')[:2]
        args = [a['type'] for a in b['locals'][1:b['argument_count'] + 1]]
        bounds = sorted(stable_predicate(c['predicate']) for c in b['bounds'])
        record = [b['id'], b['visibility'], b['impl_owner'], b['impl_protocol'], args,
                  b['return_type'], bounds]
        modules.setdefault('::'.join(module), []).append(json.dumps(record))
    return {k: hashlib.sha256('\n'.join(sorted(v)).encode()).hexdigest() for k, v in modules.items()}


def check_binding(inventory):
    # These are distinct from public helper arguments. The shell and the
    # reborrow path must copy the original context, not mint a public one.
    widgets = inventory['crate'] == 'fairing_widgets'
    name = "cx::WidgetCx::<'_>::reborrow" if widgets else "screen::cx::Cx::<'a>::widgets"
    matches = [b for b in inventory['bodies'] if b['id'] == name]
    fail = 'Detached security context: ' + name
    require(len(matches) == 1, fail)
    body = matches[0]
    policy = 'kernel::SecurityContext' if widgets else KERNEL + 'SecurityContext'
    defs = [s for block in body['blocks'] for s in block['statements'] if s.startswith('_2 = ')]
    fields = [field['value'] for c in body['constructions'] for field in c['fields']
              if field['field'] == 'fairing_widgets::cx::WidgetCx::security']
    require(defs == [f"_2 = copy ((*_1).0: {policy}<'_>)"] and fields == ['move _2'], fail)


def check_issuance(bodies):
    issuers = {b['id']: b for b in bodies if any(
        f['owner'] in (KERNEL + 'Policy', KERNEL + 'SecurityContext') for f in b['constructions'])}
    expected = {
        "kernel::Policy::<'a>::new": ["_0 = kernel::Policy::<'_> { check: copy _1 }"],
        "kernel::Policy::<'a>::context": [
            "_2 = std::option::Option::<&kernel::Policy<'_>>::Some(copy _1)",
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


def check_surface(inventory, profile):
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


def check(inventory, profile='all'):
    bodies = inventory['bodies']
    by_id = {'fairing_widgets::' + b['id']: b for b in bodies}
    check_surface(inventory, profile)
    check_issuance(bodies)
    entries = []
    sites = set()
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
        elif is_entry(b):
            wrapper(b, by_id)
        else:
            continue
        entries.append(b['id'])
    constructors = [b['id'] for b in bodies for fact in b['constructions']
                    if fact['owner'] == KERNEL + 'Approved']
    require(constructors == ['kernel::approve'], 'Unexpected widget approval construction')
    require(sorted(entries) == json.loads(BASELINE.read_text())['entries'], 'Widget admission coverage changed')
    require(len(sites) == 2, "Missing compiled widget branches")
    return sorted(entries), sites
