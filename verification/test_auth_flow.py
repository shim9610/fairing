"""Compile isolated faults of the authentication flow and require auth_flow.check
to reject each one."""
from types import SimpleNamespace

import auth_flow
from test_credential_writes import run

AUTH = 'crates/fairing/src/shell/authentication.rs'
OSK = 'crates/fairing/src/osk/mod.rs'
REPLACE = '''        self.osk.0.revoke_edits();
        self.pending_auth = None;
        if self.access.uses_session_tokens() {
            let from = self
                .access
                .reset(self.mono, SessionEnd::AuthenticatorChanged);'''
# label: (file, old text or None to append, new text)
CASES = {
    'session installed at an unprepared time': (
        AUTH, 'if !self.access.install_session(token, time) {',
        'if !self.access.install_session(token, self.session_time()) {'),
    'session installed outside the completion': (AUTH, None, '''
impl Shell {
    pub(super) fn reinstall(&mut self, token: crate::access::SessionToken) -> bool {
        let time = self.session_time();
        self.access.install_session(token, time)
    }
}
'''),
    'response time prepared without expiring access': (AUTH, '            shell.expire_access(now);\n', ''),
    'completion built for a waiting request': (
        AUTH, '''                let prompt = matches!(pending.target, AuthorizationTarget::Prompt(_));
                *slot = Some(pending);''',
        '''                let prompt = matches!(pending.target, AuthorizationTarget::Prompt(_));
                if current {
                    return Answer::Completed(CompletedAuthorization(
                        pending.target,
                        TerminalOutcome::Denied { message: String::new() },
                    ));
                }
                *slot = Some(pending);'''),
    'prompt bound to the previous identity': (
        AUTH, '''        self.prompt.open(purpose, methods, hint, now);
        self.prompt.bind_request(request);''',
        '''        let request = self.prompt.request().unwrap_or(request);
        self.prompt.open(purpose, methods, hint, now);
        self.prompt.bind_request(request);'''),
    'issued identity is not retained': (
        AUTH, 'self.pending_auth = request.map(|request| PendingAuthorization { request, target });',
        'drop(target);\n        self.pending_auth = None;'),
    'authenticator replaced with a request retained': (
        AUTH, REPLACE, REPLACE.replace('        self.pending_auth = None;\n', '')),
    'token session survives a replacement': (
        AUTH, REPLACE, REPLACE.replace('if self.access.uses_session_tokens() {',
                                       'if self.access.uses_session_tokens() && self.prompt.is_open() {')),
    'authenticator replaced by product code': (AUTH, None, '''
impl Shell {
    pub(super) fn swap_authenticator(&mut self, next: impl Authenticator + 'static) {
        self.set_authenticator_in(next);
    }
}
'''),
    'lock does not revoke edits': (
        AUTH, '''    pub(super) fn lock_now(&mut self, idle: bool) {
        #[cfg(feature = "osk")]
        self.osk.0.revoke_edits();
''', '    pub(super) fn lock_now(&mut self, idle: bool) {\n'),
    'revocation delivers input': (
        OSK, '''        self.last_focus = None;
        if let Some(ctx) = &self.ctx {
            inject::revoke(ctx);''',
        '''        self.last_focus = None;
        if let Some(ctx) = &self.ctx {
            let _ = inject_compose(ctx, 0, "x");
            inject::revoke(ctx);'''),
}

if __name__ == '__main__':
    run(SimpleNamespace(check=lambda data: auth_flow.check('all', data)), CASES, AUTH, 14, whole=True)
