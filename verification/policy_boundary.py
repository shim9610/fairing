"""Bind host policy observations to checked consumers, never to the whole trait."""
from pathlib import Path
import re

from validation import require
from verus.mediation_path import function

ROOT = Path(__file__).resolve().parents[1]
ACCESS = ROOT / 'crates/fairing/src/access'
TRAIT = 'fairing::access::AccessPolicy::'
OP = 'access::operation_admission::OperationAdmission::still_allows'


def methods():
    source = (ACCESS / 'mod.rs').read_text()
    operation = (ACCESS / 'operation_admission.rs').read_text()
    kernel = (ACCESS / 'credential_kernel.rs').read_text()
    result = {}
    for key, text, marker in [
        ('ALLOWS', source, 'pub fn allows(&self, gate: &Gate)'),
        ('NAME', source, 'pub(crate) fn allows_name(&self, name: &str)'),
        ('CREDENTIAL', kernel, "fn allows(&self, name: &'static str)"),
        ('HINT', source, 'pub fn hint(&self, gate: &Gate)'),
        ('OP', operation, 'pub(super) fn still_allows('),
        ('STILL', source, 'pub(crate) fn still_allows_operation('),
        ('REDEEM', operation, 'pub(crate) fn redeem(self, access: &Access)'),
    ]:
        require(text.count(marker) == 1, 'Ambiguous policy consumer ' + key)
        result[key] = function(text, marker)
    return result


def binding(parts):
    # The Boolean model abstracts gate identity. Bind the actual operands and
    # ordering separately, including the all-gates walk over queued operations.
    def compact(text):
        return ''.join(text.split())

    for key, gate, name in [('ALLOWS', 'gate', 'gate.as_str()'), ('NAME', '&Gate::from(name)', 'name')]:
        read = f'token_permission(self.token.as_ref(), self.token_now, {name})'
        decision = f'self.policy.allows(&self.session.subject, {gate})'
        contract = f'''if self.quarantined {{ return false; }}
        if self.token_sessions {{
            let first = {read};
            let policy = first && (!self.token_policy || {decision});
            let issued = {read};
            return session_rules::authorize(self.quarantined, issued, policy);
        }}
        if self.levels_open() {{ return true; }}
        {decision}'''
        require(compact(parts[key].split('{', 1)[1]) == compact(contract) + '}', 'Policy operands ' + key)
    for key, contract in {
        'CREDENTIAL': '''if self.faulted { return false; }
            if !self.token_mode { return true; }
            let first = token_permission(self.token, self.now, name);
            let policy = first && self.policy.is_none_or(|p| p.allows(self.actor, &Gate::borrowed(name)));
            session_rules::authorize(self.faulted, token_permission(self.token, self.now, name),
                policy,) && self.current()''',
        'HINT': 'self.policy.hint(gate)',
        'OP': '''let Some(token) = token else { return false };
            let current = || {
                token.id() == self.stamp.0 && token.snapshot_at(now)
                    .is_ok_and(|snapshot| snapshot.revision() == self.stamp.1)
            };
            current() && self.gates.iter().all(|gate| {
                token_permission(Some(token), now, gate.as_str())
                && policy.is_none_or(|policy| policy.allows(subject, gate))
            }) && current()''',
    }.items():
        require(compact(parts[key].split('{', 1)[1]) == compact(contract) + '}', 'Policy binding ' + key)


def prove(out, run):
    parts = methods()
    binding(parts)
    model = Path(__file__).with_name('policy_model.rs').read_text()
    model = model.replace('@RULES@', str(ACCESS / 'session_rules.rs'))
    for key in ('ALLOWS', 'NAME', 'CREDENTIAL', 'STILL', 'REDEEM'):
        require(model.count('@' + key + '@') == 1, 'Policy model slot ' + key)
        model = model.replace('@' + key + '@', parts[key])
    path = out / 'policy.rs'
    path.write_text(model)
    checked = run(path)
    log = checked.stdout + checked.stderr
    require(checked.returncode == 0 and '2 successfully verified harnesses, 0 failures, 2 total' in log,
            'Policy proof failed: ' + log[-1200:])
    controls = []
    for label, old, new in [
        ('stale_grant', 'let issued = token_permission(self.token.as_ref(), self.token_now, gate.as_str());',
         'let issued = first;'),
        ('ignore_check', '&& self.current()', '&& true'),
        ('ignore_policy', 'self.quarantined, issued, policy', 'self.quarantined, issued, first'),
        ('release_without_admission', 'admission.as_ref().is_some_and(|admission| {',
         'admission.as_ref().is_none_or(|admission| {'),
        ('release_ignores_grant', 'T::GRANT.is_none_or(|name| access.allows_name(name))', 'true'),
        ('release_ignores_currency', '&& access.still_allows_operation(admission)', ''),
        ('release_ignores_mode', 'let live = !access.uses_session_tokens()', 'let live = true'),
        ('release_drops_admission', 'live.then_some(Admitted { payload, admission })',
         'live.then_some(Admitted { payload, admission: None })'),
        ('release_ignores_quarantine', '!self.quarantined\n            && self.token_sessions\n            && admission.still_allows(',
         'self.token_sessions\n            && admission.still_allows('),
    ]:
        mutant = out / (label + '.rs')
        require(old in model, label)
        mutant.write_text(model.replace(old, new))
        rejected = run(mutant)
        failures = re.findall(r'Status: FAILURE\n\s*- Description: ([^\n]*)', rejected.stdout + rejected.stderr)
        wanted = {'policy decision mismatch'} if not label.startswith('release_') else {
            'queued release disagrees with live authority', 'queued release dropped its admission'}
        require(rejected.returncode and any(f.strip('"') in wanted for f in failures),
                'Policy mutant escaped: ' + label)
        controls.append({'case': label, 'status': 'security-assertion-rejected'})
    return controls


def partition(profile, bodies, gaps):
    """Match each compiled call to its exact production expression and proof role."""
    parts = methods()
    binding(parts)
    expected = {}
    for key, caller in [
        ('ALLOWS', 'access::Access::allows'),
        ('NAME', 'access::Access::allows_name'),
        ('HINT', 'access::Access::hint'),
        ('OP', OP + '::{closure#1}::{closure#0}'),
        ('CREDENTIAL', "access::credential_kernel::CredentialGuard::<'_>::allows::{closure#0}"),
    ]:
        if key == 'CREDENTIAL' and profile == 'minimal':
            continue
        file = ACCESS / {'OP': 'operation_admission.rs', 'CREDENTIAL': 'credential_kernel.rs'}.get(key, 'mod.rs')
        source = file.read_text()
        start = source.index(parts[key])
        method = 'hint' if key == 'HINT' else 'allows'
        calls = list(re.finditer(r'\.' + method + r'\(', parts[key]))
        roles = {
            'ALLOWS': ['kani-token-intersection', 'kani-legacy-policy'],
            'NAME': ['kani-token-intersection', 'kani-legacy-policy'],
            'HINT': ['host-label-only'],
            'CREDENTIAL': ['kani-credential-intersection'],
            'OP': ['queued-all-gates-and-stamp-binding'],
        }[key]
        for call, role in zip(calls, roles, strict=True):
            line = source.count('\n', 0, start + call.start()) + 1
            expected['fairing::' + caller, TRAIT + method, str(file.relative_to(ROOT)), line] = role

    sites = {}
    for name, body in bodies.items():
        for block in body['blocks']:
            callee = block.get('canonical_callee', '')
            if not callee.startswith(TRAIT):
                continue
            loc = block['location']
            key = (name, callee, loc['file'], loc['line'])
            require(key in expected, 'Unbound policy dispatch: ' + str(key))
            sites[name, block['block'], callee] = expected.pop(key)
    require(not expected, 'Missing policy calls: ' + str(expected))
    pending, evidence = [], []
    for gap in gaps:
        site = (gap.get('body'), gap.get('block'), gap.get('callee'))
        if gap['kind'] == 'unresolved-dispatch' and site in sites:
            evidence.append(dict(gap, proof=sites.pop(site), boundary='host-access-policy'))
        else:
            pending.append(gap)
    require(not sites, 'Unaccounted policy obligations: ' + str(sites))
    return pending, evidence
