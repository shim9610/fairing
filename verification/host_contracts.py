"""Prove the Fairing half of host calls. A host answer is arbitrary data.

This is not a purity analysis of an application trait object. No result of
this module is an admission token or covers another site in the same body.
"""
from contract_types import Values
from validation import require

SERVICES = 'fairing::services::'
AUTH = 'fairing::access::auth::'
KNOCK = 'fairing::access::knock::'
SLOTS = {
    'ClockSource': 'clock', 'PowerBackend': 'power', 'WifiBackend': 'wifi',
    'BluetoothBackend': 'bluetooth', 'DisplayBackend': 'display',
    'AudioBackend': 'audio', 'NetworkBackend': 'network', 'InfoBackend': 'info',
}
# Semantic query contracts. A shared receiver alone is insufficient (e.g.
# credential listings disclose account metadata and have separate obligations).
QUERIES = {SERVICES + method: answer for method, answer in {
    'ClockSource::now': 'time::WallTime',
    'Backend::capabilities': 'services::Capabilities',
    'Backend::next_wake': 'std::option::Option<std::time::Instant>',
    'PowerBackend::battery': 'std::option::Option<services::BatterySnapshot>',
    'AudioBackend::volume': 'std::option::Option<services::AudioSnapshot>',
    'DisplayBackend::brightness': 'std::option::Option<u8>',
    'DisplayBackend::info': 'services::DisplayInfo',
    'InfoBackend::device': 'services::DeviceInfo',
    'BluetoothBackend::snapshot': 'services::BtSnapshot',
    'BluetoothBackend::enabled': 'bool',
    'BluetoothBackend::any_connected': 'bool',
    'WifiBackend::snapshot': 'services::WifiSnapshot',
    'WifiBackend::strength': 'u8',
    'WifiBackend::enabled': 'bool',
    'NetworkBackend::interfaces': 'std::vec::Vec<services::IfaceSnapshot>',
    'NetworkBackend::hostname': 'std::option::Option<std::string::String>',
    'NetworkBackend::ethernet_up': 'std::option::Option<bool>',
}.items()}
QUERIES[AUTH + 'Authenticator::methods'] = 'std::vec::Vec<access::auth::AuthMethod>'
QUERIES[KNOCK + 'KnockTrigger::remaining'] = 'std::option::Option<u8>'

# Check nested product fields, including every enum variant. Do not accept an
# arbitrary callback-free ADT: even a plain session handle is not a snapshot.
RECORDS = {SERVICES + name for name in (
    'Capabilities', 'AudioSnapshot', 'BatterySnapshot', 'DisplayInfo', 'DeviceInfo',
    'WifiSnapshot', 'WifiState', 'Network', 'BtSnapshot', 'BtDevice', 'PairingRequest',
    'IfaceSnapshot', 'IfaceKind', 'Ipv4Net', 'Ipv6Net',
)} | {'fairing::time::WallTime', AUTH + 'AuthMethod', 'fairing_widgets::widgets::text_field::Keys'}
VALUES = {'alloc::string::String', 'std::time::Instant', 'core::net::ip_addr::IpAddr',
          'core::net::ip_addr::Ipv4Addr', 'core::net::ip_addr::Ipv6Addr'}


def data_only(shape, definitions, stack=()):
    kind = shape['kind']
    if kind == 'scalar':
        return True
    if kind == 'tuple':
        return all(data_only(item, definitions, stack) for item in shape['values'])
    if kind != 'adt':
        return False
    name = shape['id']
    args = [arg['value'] for arg in shape['arguments']]
    if name == 'alloc::vec::Vec':
        return (len(args) == 2 and args[1] == {'kind': 'adt', 'id': 'alloc::alloc::Global', 'arguments': []}
                and data_only(args[0], definitions, stack))
    if name == 'core::option::Option':
        return len(args) == 1 and data_only(args[0], definitions, stack)
    if args or name in stack:
        return False
    if name in VALUES:
        return True
    return (name in RECORDS and name in definitions and
            all(data_only(f['shape'], definitions, stack + (name,))
                for f in definitions[name]['fields']))


def local(body, operand):
    require(operand['kind'] == 'place' and not operand['projections'], 'Projected host operand')
    item = body['locals'][operand['local']]
    require(item['local'] == operand['local'] and item['shape'] == operand['shape'],
            'Inconsistent host operand')
    return item


def query(body, block, definitions):
    method = block['canonical_callee']
    protocol = method.rsplit('::', 1)[0]
    require(block['canonical_trait'] == protocol and block['local_protocol']
            and not block['closure_arguments'] and not block['indirect_function']
            and len(block['arguments']) == len(block['argument_values']) == 1,
            'Host observation must take only its receiver')
    operand, = block['argument_values']
    receiver = local(body, operand)
    shape = receiver['shape']
    require(shape['kind'] == 'reference' and not shape['mutable']
            and block['arguments'][0]['type'] == receiver['type'], 'Expected shared receiver')
    dest = local(body, block['destination_value'])
    require(dest['type'] == QUERIES[method] and data_only(dest['shape'], definitions),
            'Host observation must return only the declared data')
    source = Values(body).operand(operand)
    inner = shape['value']
    if inner['kind'] == 'parameter':
        require(body['impl_protocol'] == protocol and receiver['type'] == '&Self'
                and source == ('parameter', 1), 'Wrong default-method receiver')
        return 'self'
    require(inner['kind'] == 'dynamic' and len(inner['protocols']) == 1, 'Missing host receiver')
    concrete, = inner['protocols']
    if source[0] == 'reference':
        source = source[1]
    if method == AUTH + 'Authenticator::methods' and not body['closure']:
        # A write to the credentials cache aliases self in Values. Check the
        # actual field borrow, Option projection and successful arm instead.
        blocks = body['blocks']
        require(concrete == protocol and block['block'] == 8 and
                body['id'] == 'access::Access::refresh_credentials' and
                blocks[6]['canonical_callee'] == 'core::option::Impl::as_deref_mut' and
                blocks[6]['argument_values'][0]['local'] == 14 and
                blocks[6]['destination_value']['local'] == 13 and
                blocks[6]['statements'] == [
                    '_14 = &mut ((*_1).19: std::option::Option<std::boxed::Box<dyn access::auth::Authenticator>>)'] and
                blocks[7]['statements'] == ['_15 = discriminant(_13)'] and
                blocks[7]['terminator'] == 'switchInt(move _15) -> [1: bb8, 0: bb9, otherwise: bb24]' and
                block['statements'] == [
                    '_12 = move ((_13 as Some).0: &mut dyn access::auth::Authenticator)', '_20 = &(*_12)'] and
                operand['local'] == 20 and
                [b['block'] for b in blocks if 7 in b['successors']] == [6] and
                [b['block'] for b in blocks if 8 in b['successors']] == [7] and
                source[0] == 'field' and source[1][0] == 'call' and
                source[1][3][0][1][2] == 'fairing::access::Access::authenticator',
                'Wrong active authenticator')
        return 'installed-authenticator'
    if method == SERVICES + 'Backend::next_wake' or method == AUTH + 'Authenticator::methods':
        require(concrete == protocol and body['closure'] and source == ('parameter', 2),
                'Expected borrowed host parameter')
        return 'borrowed-parameter'
    require(source[0] == 'field' and source[2:] == ('alloc::boxed::Box::0', 0)
            and source[1][0] == 'field', 'Missing installed receiver')
    owner = source[1][2]
    if method == KNOCK + 'KnockTrigger::remaining':
        require(concrete == protocol and owner == KNOCK + 'HiddenEntry::trigger', 'Wrong trigger')
    else:
        slot = SLOTS.get(concrete.removeprefix(SERVICES))
        require(slot and concrete.startswith(SERVICES)
                and (protocol == concrete or method == SERVICES + 'Backend::capabilities')
                and owner == SERVICES + 'Services::' + slot, 'Wrong service receiver')
    return owner


FORWARD = {
    AUTH + 'Authenticator::session_ended_because': (AUTH + 'Authenticator::session_ended', [1, 2, 4]),
    SERVICES + 'Backend::poll_at': (SERVICES + 'Backend::poll', [1]),
}


def forward(body, block, method, indices):
    """Default delegation preserves the receiver and all required arguments."""
    require(len(body['blocks']) == 2 and block['block'] == 0 and block['successors'] == [1]
            and body['blocks'][1]['kind'] == 'return' and not body['blocks'][1]['statements']
            and not block['statements'] and block['canonical_callee'] == method
            and block['canonical_trait'] == body['impl_protocol'] == method.rsplit('::', 1)[0]
            and body['return_type'] == '()' and local(body, block['destination_value'])['type'] == '()'
            and [Values(body).operand(arg) for arg in block['argument_values']]
            == [('parameter', i) for i in indices], 'Invalid lifecycle forwarding')


def partition(bodies, definitions, pending):
    remaining, evidence = [], []
    for gap in pending:
        name, method = gap.get('body'), gap.get('callee')
        if (gap['kind'] not in ('service-or-auth-protocol', 'unresolved-dispatch')
                or (method not in QUERIES and name not in FORWARD)):
            remaining.append(gap)
            continue
        body = bodies[name]
        block = body['blocks'][gap['block']]
        require(block['kind'] == 'call' and block['block'] == gap['block']
                and block['canonical_callee'] == method, 'Mismatched host site')
        if name in FORWARD:
            forward(body, block, *FORWARD[name])
            evidence.append(dict(gap, proof='exact-lifecycle-forwarding'))
        else:
            origin = query(body, block, definitions)
            evidence.append(dict(gap, proof='host-data-observation', receiver=origin))
    return remaining, evidence
