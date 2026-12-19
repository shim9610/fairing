"""Confine CredentialAdmin mutations to the credential kernel and prove its decisions.

Three independent parts. `prove` runs Kani over the production kernel source,
compiled verbatim, and requires every injected fault to fail a security
assertion. `check` reads compiler MIR: each mutation has exactly one call site,
inside the matching kernel method, reached only through the true edges of the
required guard calls on the session's own guard, administrator and operands.
`partition` credits a compiled site only with a current proof receipt.
Unknown lowerings fail closed.
"""
import hashlib
import json
import os
import re
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from validation import require

ROOT = Path(__file__).resolve().parents[1]
ACCESS = ROOT / 'crates/fairing/src/access'
KERNEL_SOURCE = ACCESS / 'credential_kernel.rs'
MODEL = Path(__file__).with_name('credential_model.rs')
OUT = ROOT / 'target/assurance/credential-kernel'
STATUS = 'production-credential-kernel-verified'
INPUTS = ('crates/fairing/src/access/credential_kernel.rs', 'crates/fairing/src/access/session_rules.rs',
          'verification/credential_model.rs', 'verification/credential_writes.py', 'verification/tools.json')

KERNEL = 'fairing::access::credential_kernel::'
SESSION = KERNEL + "AdminSession::<'a>::"
GUARD = "access::credential_kernel::CredentialGuard::<'_>::"
ADMIN = 'fairing::access::auth::CredentialAdmin'
PROOF = 'credential-kernel-write'
# The kernel's own non-mutating calls and the two types that hold a callable reference.
SESSION_PROOF = 'credential-kernel-session'
POLICY = 'dyn access::AccessPolicy'
# method: required true guard results in order, parameters after self, write operands after the receiver
OPS = {
    'set_secret': (('allows', 'in_scope'), ('id', 'secret'), ('id', 'credential')),
    'set_level': (('allows', 'in_scope', 'fits'), ('id', 'level'), ('id', 'level')),
    'add': (('allows', 'fits', 'free'), ('id', 'level', 'secret'), ('id', 'level', 'credential')),
    'remove': (('allows', 'in_scope'), ('id',), ('id',)),
}
# Every CredentialAdmin call the kernel may make, and where.
KERNEL_CALLS = {(SESSION + method, ADMIN + '::' + method) for method in OPS} | {
    (SESSION + 'open', ADMIN + '::set_actor'), (SESSION + 'open', ADMIN + '::list'),
    (SESSION + 'settle', ADMIN + '::list')}
# Every compiled body that may hold an administrator reference, and how many
# locals of such a type it has. A new holder is a new way to reach a mutation.
HOLDER = 'dyn access::auth::CredentialAdmin'
HOLDERS = {SESSION + 'open': 5, SESSION + 'open::{closure#1}': 1, SESSION + 'settle': 2,
           'fairing::access::Access::has_admin::{closure#0}': 2,
           'fairing::access::Access::refresh_credentials': 1,
           'fairing::access::Access::refresh_credentials::{closure#0}': 2,
           'fairing::access::auth::Authenticator::admin': 1} | {SESSION + method: 1 for method in OPS}
# The guard's policy reference is built in open and read only by the two
# decisions that policy_boundary.py binds to their Kani roles.
POLICY_HOLDERS = {SESSION + 'open': 3, 'fairing::' + GUARD + 'allows': 1,
                  'fairing::' + GUARD + 'allows::{closure#0}': 1, 'fairing::' + GUARD + 'current': 1}
ACQUIRE = (SESSION + 'open::{closure#1}', 'fairing::access::auth::Authenticator::admin')
ASSERTIONS = ('credential write disagrees with live authority',
              'credential session opened without admission',
              'administrator reached without admission',
              'credential write used different operands',
              'administrator was given a different actor',
              'a batch did not see its own change')
LEVEL_GATE = '!self.guard.allows("settings.credentials.set_level")'
# label: (production text, replacement). Each must compile in the model and fail an assertion above.
MUTANTS = {
    'guard ignores quarantine': ('faulted: access.quarantined,', 'faulted: false,'),
    'guard drops the ceiling': ('            ceiling,\n            token:', '            ceiling: None,\n            token:'),
    'guard forgets token mode': ('token_mode: access.token_sessions,', 'token_mode: false,'),
    'guard drops the retained admission': ('            admission,\n        };', '            admission: None,\n        };'),
    'guard reads another subject': ('actor: &access.session.subject,', 'actor: &access.initial,'),
    'guard reads another clock': ('now: access.token_now,', 'now: access.since,'),
    'screen gate ignored': ('.filter(|_| access.allows(screen))', '.filter(|_| true)'),
    'stale admission opens a session': ('if !guard.current() {', 'if false {'),
    'administrator reached on refusal': (
        'if !guard.current() {\n            return',
        'if !guard.current() {\n            let _ = access.authenticator.as_deref_mut().and_then(|a| a.admin());\n            return'),
    'administrator listed before the screen gate': (
        '.filter(|_| access.allows(screen))',
        '.filter(|_| {\n                let _ = access.authenticator.as_deref_mut().and_then(|a| a.admin()).map(|a| a.list());\n'
        '                access.allows(screen)\n            })'),
    'token mode without admission': ('None => !self.token_mode,', 'None => true,'),
    'scope always passes': ('listed.peek().is_some() && listed.all(|e| e.level <= top)', 'true'),
    'scope accepts any matching entry': ('listed.all(|e| e.level <= top)', 'listed.any(|e| e.level <= top)'),
    'unlisted id passes': ('listed.peek().is_some() && ', ''),
    'ceiling always passes': ('self.ceiling.is_none_or(|top| level <= top)', 'self.ceiling.is_none_or(|_| true)'),
    'new id may shadow': ('.all(|e| self.fits(e.level))', '.all(|_| true)'),
    'second token read dropped': ('            token_permission(self.token, self.now, name),\n            policy,', '            first,\n            policy,'),
    'policy answer ignored': ('            policy,\n        ) && self.current()', '            first,\n        ) && self.current()'),
    'currency ignored': (') && self.current()', ') && true'),
    'actor not announced': ('        admin.set_actor(guard.actor);\n', ''),
    'change not listed': ('            self.entries = self.admin.list();', '            let _ = self.admin.list();'),
    'set_level: missing permission': (LEVEL_GATE + '\n            || ', ''),
    'set_level: ignored decision': (LEVEL_GATE, '{ let _ = ' + LEVEL_GATE + '; false }'),
    'set_level: wrong permission': (LEVEL_GATE, LEVEL_GATE.replace('set_level', 'remove')),
    'set_level: wrong account': ('self.admin.set_level(id, level)', 'self.admin.set_level("other", level)'),
    'set_level: wrong level': ('self.admin.set_level(id, level)', 'self.admin.set_level(id, Level(0))'),
    'set_level: execute on denial': ('return Err(admin_says::LEVEL_ABOVE.to_owned());\n        }\n        let result = self.admin.set_level',
                                     'return self.admin.set_level(id, level);\n        }\n        let result = self.admin.set_level'),
    'set_level: inverted ceiling': ('if !self.guard.fits(level) {', 'if self.guard.fits(level) {'),
    'set_level: wrong scope': ('''!self.guard.allows("settings.credentials.set_level")
            || !self.guard.in_scope(&self.entries, id)''', '''!self.guard.allows("settings.credentials.set_level")
            || !self.guard.in_scope(&self.entries, "other")'''),
    'set_secret: scope removed': ('''!self.guard.allows("settings.credentials.set_secret")
            || !self.guard.in_scope(&self.entries, id)''', '!self.guard.allows("settings.credentials.set_secret")'),
    'remove: scope removed': ('''!self.guard.allows("settings.credentials.remove")
            || !self.guard.in_scope(&self.entries, id)''', '!self.guard.allows("settings.credentials.remove")'),
    'remove: permission removed': ('!self.guard.allows("settings.credentials.remove")\n            || ', ''),
    'add: ceiling removed': (' || !self.guard.fits(level) {\n            return Err(admin_says::LEVEL_ABOVE', ' {\n            return Err(admin_says::LEVEL_ABOVE'),
    'add: shadow check removed': ('if !self.guard.free(&self.entries, id) {', 'if false {'),
    'set_secret: execute on denial': (
        'return Err(admin_says::ENTRY_ABOVE.to_owned());\n        }\n        let result = self.admin.set_secret',
        'return self.admin.set_secret(id, secret.into_credential(id));\n        }\n        let result = self.admin.set_secret'),
    'set_secret: wrong account': ('self.admin.set_secret(id, secret', 'self.admin.set_secret("other", secret'),
    'add: execute on denial': (
        'return Err(admin_says::LEVEL_ABOVE.to_owned());\n        }\n        if !self.guard.free',
        'return self.admin.add(id, level, secret.into_credential(id));\n        }\n        if !self.guard.free'),
    'add: wrong level': ('self.admin.add(id, level, secret', 'self.admin.add(id, Level(0), secret'),
    'remove: execute on denial': (
        'return Err(admin_says::ENTRY_ABOVE.to_owned());\n        }\n        let result = self.admin.remove(id);',
        'return self.admin.remove(id);\n        }\n        let result = self.admin.remove(id);'),
    'remove: wrong account': ('let result = self.admin.remove(id);', 'let result = self.admin.remove("other");'),
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inputs():
    return {name: digest(ROOT / name) for name in INPUTS}


def unique(items, what):
    items = list(items)
    require(len(items) == 1, 'Expected one ' + what)
    return items[0]


def model(kernel):
    text = MODEL.read_text()
    require(text.count('@KERNEL@') == 1 and text.count('@RULES@') == 1, 'Changed credential model template')
    return text.replace('@KERNEL@', str(kernel)).replace('@RULES@', str(ACCESS / 'session_rules.rs'))


def prove(run):
    """Kani over the production kernel, then over each fault. `run(path)` executes Kani."""
    OUT.mkdir(parents=True, exist_ok=True)
    receipt = OUT / 'proof.json'
    receipt.unlink(missing_ok=True)
    before = inputs()
    source = KERNEL_SOURCE.read_text()
    path = OUT / 'model.rs'
    path.write_text(model(KERNEL_SOURCE))
    checked = run(path)
    log = checked.stdout + checked.stderr
    require(checked.returncode == 0 and '2 successfully verified harnesses, 0 failures, 2 total' in log,
            'Credential kernel proof failed: ' + log[-3000:])
    def challenge(item):
        index, (label, (old, new)) = item
        require(source.count(old) == 1, 'Mutation site changed: ' + label)
        kernel = OUT / f'mutant-{index}-kernel.rs'
        kernel.write_text(source.replace(old, new))
        mutant = OUT / f'mutant-{index}.rs'
        mutant.write_text(model(kernel))
        rejected = run(mutant)
        log = rejected.stdout + rejected.stderr
        # The security assertion itself must fail. A compile error or an
        # unrelated failure is not a rejection.
        failures = [f.strip('"') for f in re.findall(r'Status: FAILURE\n\s*- Description: ([^\n]*)', log)]
        hit = [f for f in failures if f in ASSERTIONS]
        require(rejected.returncode and hit, 'Credential mutant escaped: ' + label + ' ' + log[-1500:])
        print(label + ': rejected, ' + hit[0], flush=True)
        return {'case': label, 'status': 'security-assertion-rejected', 'assertion': hit[0]}

    # Independent solver runs. The order of the receipt follows MUTANTS.
    with ThreadPoolExecutor(max_workers=os.cpu_count() or 1) as pool:
        controls = list(pool.map(challenge, enumerate(MUTANTS.items())))
    require(before == inputs(), 'Credential proof inputs changed during checking')
    receipt.write_text(json.dumps({'status': STATUS, 'inputs': before, 'controls': controls,
        'assumptions': 'Token reads, the retained admission, the screen gate and the host policy answer are '
                       'independent observations bound to the grant name, actor and clock. Entry ids are '
                       'compared as the kernel writes the comparison; the model uses one-byte ids and three '
                       'listed entries at most. The administrator is arbitrary host code that records calls. '
                       'Queued::redeem, Access::allows and OperationAdmission::still_allows have separate '
                       'bindings and proofs.'}, indent=2) + '\n')
    return controls


def proved():
    receipt = OUT / 'proof.json'
    require(receipt.is_file(), 'Missing credential kernel proof')
    data = json.loads(receipt.read_text())
    require(data['status'] == STATUS and data['inputs'] == inputs()
            and [c['case'] for c in data['controls']] == list(MUTANTS), 'Stale credential kernel proof')
    return digest(receipt)


def operands(block):
    values = []
    for arg, fact in zip(block['arguments'], block['argument_values'], strict=True):
        if fact['kind'] == 'constant':
            require(arg['value'] == fact['literal'], 'Changed constant')
            values.append(fact['literal'])
        else:
            require(fact['kind'] == 'place' and not fact['projections'], 'Projected argument')
            value = '_' + str(fact['local'])
            require(arg['value'] in ('copy ' + value, 'move ' + value), 'Changed operand')
            values.append(value)
    return values


def result(block):
    place = block['destination_value']
    require(place['kind'] == 'place' and not place['projections'], 'Projected result')
    return '_' + str(place['local'])


def check_method(body, method):
    """Follow the only path from entry to the mutation and bind every value on it."""
    checks, parameters, payload = OPS[method]
    blocks = body['blocks']
    pred = defaultdict(list)
    for index, block in enumerate(blocks):
        require(block['block'] == index, 'Broken MIR index')
        for successor in block['successors']:
            pred[successor].append(index)
    require(not pred[0], 'Entry re-entered: ' + method)
    require(body['locals'][1]['type'] == "&mut access::credential_kernel::AdminSession<'_>",
            'Wrong credential receiver')
    env = {'_1': 'self'} | {'_' + str(i + 2): name for i, name in enumerate(parameters)}
    fields = {'0': 'admin', '1': 'guard', '2': 'entries'}
    gate = f'const "settings.credentials.{method}"'
    expected = {'allows': ['&guard', gate], 'fits': ['&guard', 'level'],
                'in_scope': ['&guard', 'listing', 'id'], 'free': ['&guard', 'listing', 'id']}
    target = ADMIN + '::' + method

    def follow(block, edge=0):
        successor = block['successors'][edge]
        require(pred[successor] == [block['block']] and not blocks[successor]['cleanup'],
                'Alternative entry into credential operation: ' + method)
        return blocks[successor]

    block, passed, path = blocks[0], [], []
    while True:
        require(block['kind'] == 'call' and block['block'] not in path, 'Missing credential operation: ' + method)
        path.append(block['block'])
        for statement in block['statements']:
            lhs, _, rhs = statement.partition(' = ')
            require(re.fullmatch(r'_\d+', lhs) and lhs not in env, 'Credential reassignment: ' + statement)
            shared = re.fullmatch(r'&\(\(\*_1\)\.([12]): [^)]*\)', rhs)
            admin = re.fullmatch(r'no_retag copy \(\(\*_1\)\.0: &mut dyn access::auth::CredentialAdmin\)', rhs)
            if shared:
                env[lhs] = '&' + fields[shared[1]]
            elif admin:
                env[lhs] = 'admin'
            elif rhs in ('const true', 'const false'):
                require(body['locals'][int(lhs[1:])]['type'] == 'bool', 'Unexpected drop flag')
            elif rhs.startswith('move ') and env.get(rhs[5:]) == 'secret':
                env[lhs] = 'secret'
            else:
                require(False, 'Unexpected credential transformation: ' + statement)
        argv = [env.get(a, a) for a in operands(block)]
        name, out = block['callee'], result(block)
        require(out not in env, 'Overwritten credential value')
        if name == 'std::ops::Deref::deref':
            require(argv == ['&entries'], 'Unexpected dereference')
            env[out] = 'listing'
        elif name == 'access::Secret::into_credential':
            require(argv == ['secret', 'id'] and tuple(passed) == checks, 'Wrong secret binding')
            env[out] = 'credential'
        elif name.startswith(GUARD):
            test = name.removeprefix(GUARD)
            require(len(passed) < len(checks) and test == checks[len(passed)] and argv == expected[test],
                    'Wrong guard or arguments: ' + method)
            branch = follow(block)
            require(branch['kind'] == 'switch' and not branch['statements']
                    and len(branch['successors']) == 2, 'Unchecked guard')
            no, yes = branch['successors']
            require(no != yes and branch['terminator'] == f'switchInt(move {out}) -> [0: bb{no}, otherwise: bb{yes}]',
                    'Ignored or inverted guard')
            passed.append(test)
            block = follow(branch, 1)
            continue
        else:
            require(block['canonical_callee'] == target and block['canonical_trait'] == ADMIN
                    and block['local_protocol'] and tuple(passed) == checks and argv == ['admin', *payload],
                    'Unbound credential mutation: ' + method)
            return dict(checks=list(checks), gate=gate, path=path), block['block']
        block = follow(block)


def check(bodies):
    """All compiled CredentialAdmin calls: the kernel's own, plus listing for display."""
    calls = defaultdict(list)
    for name, body in bodies.items():
        for block in body['blocks']:
            if block['kind'] == 'call' and block.get('canonical_trait') == ADMIN:
                calls[name, block['canonical_callee']].append(block['block'])
    writes = {key for key in calls if key[1] != ADMIN + '::list'}
    kernel_writes = {key for key in KERNEL_CALLS if key[1] != ADMIN + '::list'}
    require(writes == kernel_writes and all(len(blocks) == 1 for blocks in calls.values()),
            'Credential administration outside the kernel or repeated: ' + str(sorted(writes ^ kernel_writes)))
    holders = {name: sum(HOLDER in local['type'] for local in body['locals']) for name, body in bodies.items()}
    holders = {name: count for name, count in holders.items() if count}
    # A downstream-shaped implementation inside the product only returns its own administrator.
    extra = {name: count for name, count in holders.items()
             if HOLDERS.get(name) != count and not name.endswith(' as access::auth::Authenticator>::admin')}
    require(not extra and set(HOLDERS) <= set(holders), 'Administrator reference outside its holders: ' + str(extra))
    require({key for key in calls if key[0].startswith(KERNEL)} == KERNEL_CALLS,
            'Changed kernel administrator calls')
    acquire = [(name, block['block']) for name, body in bodies.items() if name.startswith(KERNEL)
               for block in body['blocks']
               if block['kind'] == 'call' and block.get('canonical_callee') == ACQUIRE[1]]
    require(acquire == [(ACQUIRE[0], 0)], 'Changed administrator acquisition: ' + str(acquire))
    policies = {name: sum(POLICY in local['type'] for local in body['locals'])
                for name, body in bodies.items() if name.startswith(KERNEL)}
    require({name: count for name, count in policies.items() if count} == POLICY_HOLDERS,
            'Policy reference outside the guard decisions')
    sites = {}
    for method in OPS:
        evidence, block = check_method(bodies[SESSION + method], method)
        require([block] == calls[SESSION + method, ADMIN + '::' + method], 'Second credential mutation: ' + method)
        sites[SESSION + method, block, ADMIN + '::' + method] = evidence
    for caller, callee in KERNEL_CALLS - {(SESSION + m, ADMIN + '::' + m) for m in OPS}:
        sites[caller, calls[caller, callee][0], callee] = {'session': 'opened-after-admission'}
    sites[ACQUIRE[0], 0, ACQUIRE[1]] = {'session': 'opened-after-admission'}
    return sites


def partition(profile, bodies, gaps):
    if profile == 'minimal':
        require(not any(name.startswith(KERNEL) for name in bodies)
                and not any(block.get('canonical_trait') == ADMIN and block['canonical_callee'] != ADMIN + '::list'
                            for body in bodies.values() for block in body['blocks'] if block['kind'] == 'call'),
                'Review newly enabled credential administration')
        return gaps, []
    sites = check(bodies)
    receipt = proved()
    types = {KERNEL + 'AdminSession', KERNEL + 'CredentialGuard'}
    pending, evidence = [], []
    for gap in gaps:
        site = (gap.get('body'), gap.get('block'), gap.get('callee'))
        if gap['kind'] == 'service-or-auth-protocol' and site in sites:
            found = sites.pop(site)
            evidence.append(dict(gap, proof=SESSION_PROOF if 'session' in found else PROOF,
                                 kernel_proof=receipt, **found))
        elif gap['kind'] == 'unbound-capability' and gap.get('type') in types:
            # check() confined both references: the administrator to HOLDERS,
            # the policy to POLICY_HOLDERS. The fields are private to the leaf module.
            types.remove(gap['type'])
            evidence.append(dict(gap, proof=SESSION_PROOF, kernel_proof=receipt))
        else:
            pending.append(gap)
    require(not sites and not types, 'Missing credential kernel obligation')
    return pending, evidence


def main():
    import subprocess
    import install
    channel = install.PINS['kani_toolchain']
    sysroot = Path(subprocess.check_output(['rustup', 'run', channel, 'rustc', '--print', 'sysroot'], text=True).strip())
    kani = install.tool('kani')
    env = dict(os.environ, RUSTUP_TOOLCHAIN=channel)
    env['PATH'] = str(kani.parent) + os.pathsep + env.get('PATH', '')
    env['LD_LIBRARY_PATH'] = os.pathsep.join([str(sysroot / 'lib'), env.get('LD_LIBRARY_PATH', '')])

    def run(path):
        done = subprocess.run([str(kani), str(path)], cwd=ROOT, env=env, capture_output=True, text=True)
        path.with_suffix('.log').write_text(done.stdout + done.stderr)
        return done

    controls = prove(run)
    print(f'{STATUS} ({len(controls)} injected faults rejected)')


if __name__ == '__main__':
    main()
