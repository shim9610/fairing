#!/usr/bin/env python3
"""Review tripwires for production session proof inputs; not a Rust refinement proof."""
from pathlib import Path
import re
ROOT = Path(__file__).resolve().parents[1]

def inputs():
    return [ROOT / path for path in [
        'crates/fairing/src/access/session_rules.rs', 'crates/fairing/src/access/session_shared.rs',
        'crates/fairing/src/access/session.rs', 'crates/fairing/src/access/mod.rs',
        'crates/fairing/src/access/mediation.rs', 'crates/fairing/src/access/operation_admission.rs',
        'crates/fairing/src/access/credential_kernel.rs',
        'crates/fairing/src/screen/cx.rs',
        'crates/fairing/src/access/auth.rs', 'crates/fairing/src/access/rules.rs', 'crates/fairing/src/config.rs',
        'crates/fairing/src/shell/authentication.rs', 'crates/fairing/src/shell/navigation.rs',
        'crates/fairing/src/shell/settings_dispatch.rs', 'crates/fairing/src/shell/background.rs', 'crates/fairing/src/shell/update.rs',
        'crates/fairing/src/shell/mod.rs', 'crates/fairing/src/shell/builder.rs',
        'verification/kani_access.rs', 'verification/kani_session.rs', 'verification/verus/access.py', 'verification/verus/session.py', 'verification/proofs.py', 'verification/proof_obligations.py',
        'verification/session_bindings.py', 'verification/src/session_publication.rs',
        'verification/src/sessions.rs', 'crates/fairing/tests/session_tokens.rs',
        'crates/fairing/tests/timing_access_regressions.rs', 'verification/controls.py',
    ]]

def ordered(body, fragments):
    return all(body.count(fragment) == 1 for fragment in fragments) and all(
        body.index(first) < body.index(second) for first, second in zip(fragments, fragments[1:])
    )

def audit():
    texts = {str(path.relative_to(ROOT)): path.read_text() for path in inputs()}
    reader = texts['crates/fairing/src/access/session.rs']
    shared = texts['crates/fairing/src/access/session_shared.rs']
    rules = texts['crates/fairing/src/access/session_rules.rs']
    access = texts['crates/fairing/src/access/mod.rs']
    auth = texts['crates/fairing/src/shell/authentication.rs']
    shell = texts['crates/fairing/src/shell/mod.rs']
    publisher = shared.split('pub(crate) fn publish(', 1)[1].split('pub(crate) fn revoke(', 1)[0]
    writing = shared.split("impl<'a> WritingPublication<'a>", 1)[1].split("impl WrittenPublication<'_>", 1)[0]
    commit = shared.split("impl WrittenPublication<'_>", 1)[1].split('impl Shared', 1)[0]
    permission_reader = shared.split('pub(crate) fn allows(', 1)[1].split('pub(crate) fn next_deadline(', 1)[0]
    token_policy = access.split('pub fn allows(&self, gate: &Gate)', 1)[1].split('pub(crate) fn require_mediation(', 1)[0]
    token_sync = access.split('pub(crate) fn sync_token(', 1)[1].split('pub fn session(', 1)[0]
    admission = texts['crates/fairing/src/access/operation_admission.rs']
    kernel = texts['crates/fairing/src/access/credential_kernel.rs']
    redeem = admission.split('pub(crate) fn redeem(', 1)[1].split('pub(crate) struct Admitted<T>', 1)[0]
    navigation = texts['crates/fairing/src/shell/navigation.rs']
    settings = texts['crates/fairing/src/shell/settings_dispatch.rs']
    checks = {
        'opaque-reader': 'pub struct SessionToken(Arc<SessionInner>);' in reader,
        'private-writer-storage': 'pub struct SessionController {\n    inner: Arc<SessionInner>,\n    waker: Waker,\n}' in reader,
        'single-writer-capability': not re.search(r'#\[derive\([^\]]*Clone[^\]]*\)\]\s*pub struct SessionController', reader),
        'controller-disposal': 'impl Drop for SessionController' in reader and reader.count('self.inner.shared.revoke();') == 2,
        'source-bound-identity': 'super::session_rules::next_identity' in reader,
        'source-bound-transition': (
            shared.count('session_rules::transition(') == 1
            and shared.count('session_rules::prepare_publication(') == 1
            and 'let next = transition(state, ControlEvent::Publish { now, until });' in rules
        ),
        'revoke-event-binding': 'session_rules::transition(state, session_rules::ControlEvent::Revoke)' in shared,
        'actual-control-fields': (
            'revision: before,' in writing
            and 'revoked: shared.revoked.load(Ordering::SeqCst)' in writing
            and 'prepare_publication(state, now, shared.until.load(Ordering::SeqCst))' in writing
        ),
        'publication-epoch-stores': ordered(publisher, [
            'WritingPublication::begin(self, now, grants)',
            'publication.write(until).commit();',
        ]) and ordered(writing, [
            'session_rules::prepare_publication(state, now, shared.until.load(Ordering::SeqCst))',
            'shared.revision.store(revision.writing, Ordering::SeqCst);',
            'commit_revision: revision.committed,',
            "fn write(self, until: u64) -> WrittenPublication<'a>",
            'self.shared.until.store(until, Ordering::SeqCst);',
            'cell.base.store(base, Ordering::SeqCst);',
            'cell.temporary.store(temporary, Ordering::SeqCst);',
            'commit_revision: self.commit_revision,',
        ]) and ordered(commit, [
            'fn commit(self)',
            '.store(self.commit_revision, Ordering::SeqCst);',
        ]) and len(re.findall(r'\brevision\s*\.store\(', shared)) == 2,
        'monotone-revocation-storage': shared.count('self.revoked.store(') == 1 and 'self.revoked.store(next.revoked, Ordering::SeqCst)' in shared,
        'sequential-consistency': set(re.findall(r'Ordering::(\w+)', shared)) == {'SeqCst'},
        'stable-reader-binding': ordered(permission_reader, [
            'let before = self.revision.load(Ordering::SeqCst);',
            'let base = cell.base.load(Ordering::SeqCst);',
            'let temporary = cell.temporary.load(Ordering::SeqCst);',
            'let until = self.until.load(Ordering::SeqCst);',
            'let revoked = self.revoked.load(Ordering::SeqCst);',
            'let after = self.revision.load(Ordering::SeqCst);',
            'before == expected',
            'session_rules::observe(revoked, before, after, now, until)',
            'session_rules::permission_allows(live, now, base, temporary)',
        ]),
        'actual-permission-cells': 'cell.base.load(Ordering::SeqCst)' in shared and 'cell.temporary.load(Ordering::SeqCst)' in shared and 'session_rules::permission_allows(live, now, base, temporary)' in shared,
        'authority-recheck-after-policy': access.count('token_permission(') == 5 and kernel.count('token_permission(') == 2 and ordered(token_policy, [
            'let first = token_permission(self.token.as_ref(), self.token_now, gate.as_str());',
            'self.policy.allows(&self.session.subject, gate));',
            'let issued = token_permission(self.token.as_ref(), self.token_now, gate.as_str());',
            'return session_rules::authorize(self.quarantined, issued, policy);',
        ]),
        'deferred-operation-keeps-original-authority': (
            ordered(admission, ['\n        current()\n', 'self.gates.iter().all', '&& current()']) and admission.count('current()') == 2
            and 'self.set_setting_from_callback(change.key, change.value, admission);' in navigation
            and 'pending.authority = authority.cloned();' in settings
            and 'self.send_bool_target(&key, desired, request.authority.as_ref())' in settings
        ),
        # A queued payload leaves storage only through the live check, and the
        # dispatcher holds no other test for it.
        'queued-release-binding': (
            ordered(redeem, [
                'let Self { payload, admission } = self;',
                '!access.uses_session_tokens()',
                'admission.as_ref().is_some_and(|admission| {',
                'T::GRANT.is_none_or(|name| access.allows_name(name))',
                '&& access.still_allows_operation(admission)',
                'live.then_some(Admitted { payload, admission })',
            ])
            and admission.count('Admitted {') == 1
            and navigation.count('.redeem(&self.access)') == 5
            and 'allows_queued_operation' not in navigation
            and len(re.findall(r'CxRequest::\w+\(Queued::new\(', texts['crates/fairing/src/screen/cx.rs'])) == 5
        ),
        'local-policy-intersection': access.count('session_rules::authorize(') == 2 and kernel.count('session_rules::authorize(') == 1,
        'no-one-level-bypass': '!self.token_sessions && (self.table.len() <= 1 || self.mode == AccessMode::Off)' in access,
        'token-terminal-detach': (
            re.search(r'SessionReadError::Revoked\s*\| SessionReadError::Expired\s*\| SessionReadError::ClockMismatch,\s*\) => \{\s*let from = self.reset\(now, SessionEnd::Expired\);', token_sync) is not None
            and 'self.token.take()' in access
        ),
        'request-target-binding': (
            'pub(super) struct PendingAuthorization {' in auth
            and 'request: crate::access::AuthRequestId,' in auth
            and 'target: AuthorizationTarget,' in auth
            and 'let active = slot.take().map(|pending| (pending.request(), pending));' in auth
            and auth.count('response.request.transition(active, current, terminal)') == 1
            and auth.count('CompletedAuthorization(pending.target, outcome)') == 1
            and 'completed: authorization::CompletedAuthorization,' in auth
            and 'pending.target.references_declaration(id)' in auth
            and shell.count('self.cancel_authorization_for_decl(') == 2
        ),
        'response-deadline-order': (
            'struct Ready(SessionTime);' in auth
            and ordered(auth.split('impl Ready {', 1)[1].split('pub(super) fn into_session_time', 1)[0], [
                'shell.observe_subject_change(app);',
                'shell.expire_access(now);',
                'Self(shell.session_time())',
            ])
            and 'ready: authorization::Ready,' in auth
            and 'let time = ready.into_session_time();' in auth
            and 'self.access.install_session(token, time)' in auth
        ),
        'session-clock-binding': (
            'pub struct SessionDeadline(SessionTime);' in reader
            and 'now.clock != self.inner.origin.clock' in reader
            and 'at.clock != origin.clock' in reader
            and '!self.matches_clock(time)' in reader
            and 'token.snapshot(time)' in access
        ),
        'legacy-grant-denial': 'self.access.uses_session_tokens()\n                    || !crate::access::rules::grant_allowed' in auth,
    }
    failed = [name for name, passed in checks.items() if not passed]
    if failed: raise SystemExit('Review session security wiring: ' + ', '.join(failed))
    return checks

if __name__ == '__main__':
    print(audit())
