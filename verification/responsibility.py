"""Require exact compiler evidence for reviewed obligations. A role never grants credit."""
from collections import Counter
from hashlib import sha256
import json
import tomllib
from pathlib import Path

import state_schema
from validation import require

REVIEW = Path(__file__).with_name('responsibility.json')
PRODUCT = ('fairing', 'fairing_widgets')
# The labels describe the caller's obligation. None is an exemption.
ROLES = {
    'authentication': 'Correlate requests, session and actor. Enforce the screen and operation grants.',
    'device': 'Check receiver, argument and lifecycle. Require authority for changes.',
    'extension': 'Mediate managed callback entry, then independently check new protected actions.',
    'execution': 'Enforce fresh admission, target, generation and single consumption.',
    'storage': 'Prove confinement through storage, projection and use.',
    'delegation': 'Bind actual implementation, operands and scope through forwarding.',
    'calculation': 'Separate local calculations and rendering from protected effects.',
    'host': 'Check host ingress, configuration, environment and file access boundaries.',
}
EXTERNAL = {
    'authentication': 'Credential validity, account rules and permission assignment',
    'device': 'Device operation, physical completion and reported observations',
    'extension': 'Application logic inside a downstream callback',
}


def surface(doc, crate):
    """Only declarations owned by this product crate. Never traverse downstream impls."""
    index = doc['index']
    traits = {}
    for key, item in index.items():
        if item['crate_id'] != 0 or 'trait' not in item['inner']:
            continue
        path = doc['paths'][key]['path']
        require(path[0] == crate, 'Wrong trait owner')
        name = '::'.join(path)
        trait = item['inner']['trait']
        shape = {k: v for k, v in trait.items() if k not in ('items', 'implementations')}
        members = [index[str(i)] for i in trait['items']]
        require(all(m['crate_id'] == 0 for m in members), 'Foreign trait member')
        # Includes the required/default distinction, argument and return types,
        # bounds and associated items. Ignore unstable rustdoc numeric IDs.
        shape['members'] = [[m['name'], m['inner']] for m in members]
        # Include marker and default-only implementations, even with no MIR method.
        local = [index[str(i)]['inner']['impl'] for i in trait['implementations']
                 if index[str(i)]['crate_id'] == 0]
        shape['local_impls'] = sorted(
            json.dumps(state_schema.normalize({k: v for k, v in impl.items() if k != 'items'}, doc),
                       sort_keys=True) for impl in local)
        normalized = state_schema.normalize(shape, doc)
        digest = sha256(json.dumps(normalized, sort_keys=True).encode()).hexdigest()
        require(name not in traits, 'Ambiguous product trait ' + name)
        traits[name] = [digest, sorted(m['name'] for m in members)]
    return traits


def nameable(doc):
    """Local items that code outside the crate can name: public, through public modules or re-exports."""
    index, seen, stack = doc['index'], set(), [str(doc['root'])]
    while stack:
        key = stack.pop()
        item = index.get(key)
        if key in seen or item is None or item['crate_id'] != 0:
            continue
        seen.add(key)
        for child in map(str, item['inner'].get('module', {}).get('items', [])):
            entry = index.get(child)
            if entry is None or entry['visibility'] != 'public':
                continue
            use = entry['inner'].get('use')
            if use is None:
                stack.append(child)
            elif use['is_glob']:
                # A glob re-exports the public items of the module it names.
                target = index.get(str(use['id']), {'inner': {}})
                stack.extend(g for g in map(str, target['inner'].get('module', {}).get('items', []))
                             if index.get(g, {}).get('visibility') == 'public')
            elif use.get('id') is not None:
                stack.append(str(use['id']))
    return seen


def closed(doc, crate):
    """Product traits that only this crate can implement, with the number of their implementations.

    A trait is closed when it cannot be named outside the crate, or when it
    requires a local trait that cannot be named outside and is implemented
    only for local types. A blanket implementation of that required trait
    would let a downstream type meet it, so it does not close anything.
    """
    index, reach, found = doc['index'], nameable(doc), {}

    def sealing(key):
        item = index.get(key)
        if item is None or item['crate_id'] != 0 or key in reach:
            return False
        targets = [index[str(i)]['inner']['impl']['for'] for i in item['inner']['trait']['implementations']]
        return all(index.get(str(t.get('resolved_path', {}).get('id')), {}).get('crate_id') == 0 for t in targets)

    for key, item in index.items():
        if item['crate_id'] != 0 or 'trait' not in item['inner']:
            continue
        trait = item['inner']['trait']
        required = [str(b['trait_bound']['trait']['id']) for b in trait['bounds'] if 'trait_bound' in b]
        if key not in reach or any(map(sealing, required)):
            path = doc['paths'][key]['path']
            require(path[0] == crate, 'Wrong trait owner')
            found['::'.join(path)] = sum(index[str(i)]['crate_id'] == 0 for i in trait['implementations'])
    return found


def closed_traits(profile):
    found = {}
    for crate in PRODUCT:
        found.update(closed(json.loads((state_schema.OUT / profile / (crate + '.json')).read_text()), crate))
    return found


def hidden_types(profile):
    """Local types that code outside their crate cannot name."""
    found = set()
    for crate in PRODUCT:
        doc = json.loads((state_schema.OUT / profile / (crate + '.json')).read_text())
        reach = nameable(doc)
        found |= {'::'.join(item['path']) for key, item in doc['paths'].items()
                  if item['crate_id'] == 0 and item['kind'] in ('struct', 'enum', 'union') and key not in reach}
    return found


def key(g):
    return json.dumps([g['kind'], g.get('body') or g.get('type') or g.get('field'),
                       g.get('block'), g.get('callee'), g.get('resolved_receiver')],
                      separators=(',', ':'))


def features():
    return {name: tomllib.loads((state_schema.ROOT / 'crates' / name / 'Cargo.toml').read_text())
            .get('features', {}) for name in state_schema.PACKAGES}


def inventory(profile, bodies):
    traits = {}
    for crate in PRODUCT:
        doc = json.loads((state_schema.OUT / profile / (crate + '.json')).read_text())
        traits.update(surface(doc, crate))
    return compiled(traits, bodies)


def compiled(traits, bodies):
    implementations, calls = [], []
    for name, body in bodies.items():
        require(body['crate'] in PRODUCT and name == body['crate'] + '::' + body['id'],
                'Unexpected MIR body ownership: ' + name)
        # A library-provided implementation, closure or default method stays
        # in the product graph even when its trait is open to the application.
        protocol = body['impl_protocol']
        if protocol in traits:
            implementations.append([name, protocol, body['impl_owner']])
        for block in body['blocks']:
            if block['kind'] != 'call':
                continue
            protocol = block.get('canonical_trait')
            if not block['local_protocol'] and protocol not in traits:
                continue
            require(protocol in traits, 'Unknown product protocol: ' + str(protocol))
            calls.append([name, block['block'], protocol, block['canonical_callee']])
    return {'traits': traits, 'implementations': sorted(implementations), 'calls': sorted(calls)}


def review(profile, actual, pending, discharged):
    policy = json.loads(REVIEW.read_text())
    require(policy['features'] == features(), 'Review feature changes and profile coverage')
    expected = policy[profile]
    for label in ('traits', 'implementations', 'calls'):
        before = expected[label]
        after = actual[label]
        if before != after:
            if label == 'traits':
                diff = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
            else:
                diff = sorted(set(map(str, before)) ^ set(map(str, after)))
            raise AssertionError(f'Unreviewed {profile} {label}: {diff[:5]}')
    result = account(actual['calls'], pending, discharged, policy['common'] + expected['obligations'])
    result.update(traits=len(actual['traits']), local_protocol_bodies=len(actual['implementations']))
    return result


HOST_PROOFS = {'host-data-observation', 'exact-lifecycle-forwarding'}
CREDENTIAL_PROOFS = {'credential-kernel-write', 'credential-kernel-session', 'setting-write-kernel',
                     'settings-command-decision', 'trusted-host-entry', 'fixed-notification-cue',
                     'auth-completion-binding', 'fresh-request-binding',
                     'authenticator-replacement-order', 'edit-revocation-only',
                     'external-call-argument-binding'}


def account(calls, pending, discharged, entries):
    # Even a proved outgoing call needs a matching site. No host method,
    # namespace, review label or signature can substitute for this evidence.
    sites = Counter((g['body'], g['block'], g['callee']) for g in pending + discharged
                    if 'block' in g)
    for caller, block, _, callee in calls:
        require(sites[caller, block, callee] == 1,
                f'Missing or duplicate protocol obligation: {caller} bb{block} {callee}')
    # Evidence is produced by the MIR checkers before reading any classification.
    # A review entry may demand a proof but cannot manufacture one.
    require(all(g.get('proof') for g in discharged), 'Missing effect evidence')
    evidence = Counter((key(g), g['proof']) for g in discharged)
    required = set()
    roles = {}
    for role, *site in entries:
        identifier = json.dumps(site, separators=(',', ':'))
        require(identifier not in roles and identifier not in required,
                'Duplicate responsibility: ' + identifier)
        if role.startswith('require:'):
            proof = role.removeprefix('require:')
            require(proof in HOST_PROOFS | CREDENTIAL_PROOFS | {'read-only-mir'} and evidence[identifier, proof] == 1,
                    'Missing exact proof: ' + identifier)
            required.add(identifier)
            continue
        require(role in ROLES, 'Invalid responsibility: ' + identifier)
        roles[identifier] = role
    require(all(key(g) in required for g in discharged if g['proof'] in HOST_PROOFS | CREDENTIAL_PROOFS),
            'Unexpected host contract credit')
    counts = Counter()
    for gap in pending:
        # An obligation nobody has reviewed stays open under its own name.
        role = roles.pop(key(gap), 'unreviewed')
        gap['responsibility'] = role
        counts[role] += 1
    require(not roles, 'Stale responsibility review: ' + str(list(roles)[:3]))
    lanes = {'kernel': sum(counts[r] for r in ('execution', 'storage', 'delegation')),
             'caller_contracts': sum(counts[r] for r in EXTERNAL),
             'calculation_and_host': counts['calculation'] + counts['host'],
             'unreviewed': counts['unreviewed']}
    require(sum(lanes.values()) == len(pending), 'Incomplete responsibility coverage')
    return {'obligations': dict(sorted(counts.items())), 'protocol_calls': len(calls),
            'open_by_gate': lanes, 'required_proofs_checked': len(required),
            'product_body_scope': list(PRODUCT), 'external_implementation_bodies': 'excluded',
            'fairing_contracts': ROLES, 'downstream_responsibility': EXTERNAL}
