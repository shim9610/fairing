"""Compile isolated faults of the authentication flow and require auth_flow.check
to reject each one."""
from types import SimpleNamespace

import auth_flow
from test_credential_writes import run
from validation import require

AUTH = 'crates/fairing/src/shell/authentication.rs'
OSK = 'crates/fairing/src/osk/mod.rs'
REPLACE = '''        self.osk.0.revoke_edits();
        self.pending_auth = None;
        if self.access.uses_session_tokens() {
            let from = self
                .access
                .reset(self.mono, SessionEnd::AuthenticatorChanged);'''
ACCESS = 'crates/fairing/src/access/mod.rs'
UPDATE = 'crates/fairing/src/shell/update.rs'
SHELL = 'crates/fairing/src/shell/mod.rs'
RENDER = 'crates/fairing/src/shell/render.rs'
REGIONS = 'crates/fairing/src/shell/gesture_regions.rs'
KNOCK_GATE = """                    Some(gate) if !self.access.allows(&gate) => {
                        self.request_unlock(gate, Some(action));
                    }
                    _ => self.launch_in(action, app),"""
REGION_GATE = """                Some(gate) if !self.access.allows(&gate) => {
                    self.request_unlock(gate, Some(action));
                }
                _ => self.launch_in(action, app),"""

SUBMIT = '''        self.prompt.bind_request(request);
        let called_off = self.prompt.take_wait();
        let outcome = self.access.authenticator_mut().map(|auth| {
            if called_off {
                auth.cancel();
            }
            auth.submit(request, credential, now)
        });
        if let Some(outcome) = outcome {'''
WIFI = '''            backend.attach(shell.handle.waker().clone());
            shell
                .pending_bools
                .remove(&crate::settings::SettingKey::from(
                    crate::settings::keys::WIFI_ENABLED,'''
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
    'level granted where the rule refused': (
        AUTH, '|| !crate::access::rules::grant_allowed(!unknown, lock, held.0, level.0)',
        '|| (lock && !crate::access::rules::grant_allowed(!unknown, lock, held.0, level.0))'),
    'level granted outside the completion': (AUTH, None, '''
impl Shell {
    pub(super) fn raise(&mut self, subject: crate::access::Subject) {
        let _ = self.access.unlock(subject, std::time::Instant::now());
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
    'request announced under another gate': (
        AUTH, 'auth.begin(request, &gate, now);',
        'auth.begin(request, &crate::access::prompt::LOCK_GATE, now);'),
    'previous identity announced': (
        AUTH, '        let request = self.new_auth_request(target)?;\n',
        '        let request = self.new_auth_request(target)?;\n'
        '        let request = self.prompt.request().unwrap_or(request);\n'),
    'request announced outside its issue': (AUTH, None, '''
impl Shell {
    pub(super) fn announce_again(&mut self) {
        if let Some(request) = self.prompt.request() {
            let now = self.mono;
            if let Some(auth) = self.access.authenticator_mut() {
                auth.begin(request, &crate::access::prompt::LOCK_GATE, now);
            }
        }
    }
}
'''),
    'credential submitted under the previous identity': (
        AUTH, SUBMIT, SUBMIT.replace('auth.submit(request,', 'auth.submit(stale,').replace(
            '        let called_off', '        let stale = self.prompt.request().unwrap_or(request);\n        let called_off')),
    'credential submitted before the prompt is bound': (
        AUTH, SUBMIT, SUBMIT.replace('        self.prompt.bind_request(request);\n', '').replace(
            '        if let Some(outcome)', '        self.prompt.bind_request(request);\n        if let Some(outcome)')),
    'ended session named by another token': (
        ACCESS, 'auth.session_ended_because(token.id(), reason, now);',
        'auth.session_ended_because(self.token.as_ref().map_or(token.id(), SessionToken::id), reason, now);'),
    'backend attached to a foreign waker': (
        'crates/fairing/src/shell/operations.rs', WIFI,
        WIFI.replace('shell.handle.waker().clone()', 'crate::services::Waker::new(&egui::Context::default())')),
    'entries listed in a level session below the screen gate': (
        ACCESS, '        if !self.allows_name(CREDENTIALS_SCREEN) {',
        '        if self.token_sessions && !self.allows_name(CREDENTIALS_SCREEN) {'),
    'administrator listed where only its presence is asked': (
        ACCESS, '.is_some_and(|auth| auth.admin().is_some())',
        '.is_some_and(|auth| auth.admin().map(|admin| admin.list().len()).is_some())'),
    'hidden entry opened without its gate': (UPDATE, KNOCK_GATE, "                    _ => self.launch_in(action, app),"),
    'hidden entry opened under another record': (
        UPDATE, "                    _ => self.launch_in(action, app),",
        "                    _ => self.launch_in(crate::LaunchAction::Open { id: String::new(), in_other_pane: false }, app),"),
    'trigger answer handled beside the gated handler': (
        SHELL, """        let step = self.hidden.get_mut(idx).map(|e| e.trigger.feed(&input));
        if let Some(step) = step {
            self.after_knock(idx, step, app);
        }
    }

    /// Feed this frame's input""", """        let step = self.hidden.get_mut(idx).map(|e| e.trigger.feed(&input));
        if let Some(crate::access::KnockStep::Opened) = step {
            let action = self.hidden[idx].action.clone();
            self.launch_in(action, app);
        }
    }

    /// Feed this frame's input"""),
    'trigger fed the frame behind the prompt': (
        RENDER, """        if modal {
            self.tap_press = None;
            self.last_screen = screen;
        } else {
            self.poll_knocks(ctx, screen, now, app);
        }""", "        self.poll_knocks(ctx, screen, now, app);"),
    'region launch opened without its gate': (REGIONS, REGION_GATE, "                _ => self.launch_in(action, app),"),
    'region handed a request list the shell does not read': (
        REGIONS, "            out: &mut self.region_out,", "            out: Box::leak(Box::default()),"),
    'region paints with a theme that is not the shell\'s': (
        REGIONS, "                theme,\n                icons: &mut *icons,",
        "                theme: Box::leak(Box::default()),\n                icons: &mut *icons,"),
    'display kept awake without a declaration': (
        'crates/fairing/src/chrome/guard.rs', 'display.set_idle_inhibit(policy.keep_awake);',
        'display.set_idle_inhibit(true);'),
}


def check(data):
    """Every external call with a contract meets it, except those of the separately proved credential kernel."""
    sites = auth_flow.check('all', data)
    met, unmet = auth_flow.protocol(data)
    unmet = sorted(site for site in unmet if not site[0].startswith('fairing::access::credential_kernel::'))
    require(not unmet, 'external call outside its contract: ' + str(unmet[:1]))
    return sites | met


if __name__ == '__main__':
    run(SimpleNamespace(check=check), CASES, AUTH, 15 + 47, whole=True)
