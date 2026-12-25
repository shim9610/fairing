#!/usr/bin/env python3
"""Review tripwires on the text of what the session proofs do not reach; not a proof.

What the proved functions are handed, who calls them and what is stored from them is checked
on compiled bodies by compiled_bindings.
"""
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

def audit():
    texts = {str(path.relative_to(ROOT)): path.read_text() for path in inputs()}
    reader = texts['crates/fairing/src/access/session.rs']
    access = texts['crates/fairing/src/access/mod.rs']
    auth = texts['crates/fairing/src/shell/authentication.rs']
    shell = texts['crates/fairing/src/shell/mod.rs']
    token_sync = access.split('pub(crate) fn sync_token(', 1)[1].split('pub fn session(', 1)[0]
    navigation = texts['crates/fairing/src/shell/navigation.rs']
    settings = texts['crates/fairing/src/shell/settings_dispatch.rs']
    checks = {
        'opaque-reader': 'pub struct SessionToken(Arc<SessionInner>);' in reader,
        'private-writer-storage': 'pub struct SessionController {\n    inner: Arc<SessionInner>,\n    waker: Waker,\n}' in reader,
        'deferred-operation-keeps-original-authority': (
            'self.set_setting_from_callback(change.key, change.value, admission);' in navigation
            and 'pending.origin = origin.clone();' in settings
            and 'self.send_bool_target(&key, desired, &request.origin)' in settings
        ),
        'no-one-level-bypass': '!self.token_sessions && (self.table.len() <= 1 || self.mode == AccessMode::Off)' in access,
        'token-terminal-detach': (
            re.search(r'SessionReadError::Revoked\s*\| SessionReadError::Expired\s*\| SessionReadError::ClockMismatch,\s*\) => \{\s*let from = self.reset\(now, SessionEnd::Expired\);', token_sync) is not None
            and 'self.token.take()' in access
        ),
        'request-target-binding': (
            'pub(super) struct PendingAuthorization {' in auth
            and 'request: crate::access::AuthRequestId,' in auth
            and 'target: AuthorizationTarget,' in auth
            and 'pending.target.references_declaration(id)' in auth
            and shell.count('self.cancel_authorization_for_decl(') == 2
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
