"""All compiled public GUI entry points must have the sealed dispatch shape."""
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
    target, operation = entry['arguments']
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


def check(inventory):
    bodies = inventory['bodies']
    by_id = {'fairing_widgets::' + b['id']: b for b in bodies}
    entries = [b for b in bodies if is_entry(b)]
    require(entries and any(b['id'].endswith('::show') for b in entries), 'Empty widget inventory')
    for b in entries:
        wrapper(b, by_id)
    constructors = [b['id'] for b in bodies for fact in b['constructions']
                    if fact['owner'] == KERNEL + 'Approved']
    require(constructors == ['kernel::dispatch'], 'Unexpected widget approval construction')
    return sorted(b['id'] for b in entries)
