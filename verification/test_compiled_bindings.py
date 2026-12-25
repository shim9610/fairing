"""Compile defects that keep the text of the product where it was, and require
compiled_bindings.check to refuse each for its own reason."""
from types import SimpleNamespace

import compiled_bindings
from test_credential_writes import run
from test_foreign_effects import Cases, WANT

SHARED = 'crates/fairing/src/access/session_shared.rs'
ACCESS = 'crates/fairing/src/access/mod.rs'
SESSION = 'crates/fairing/src/access/session.rs'
ADMISSION = 'crates/fairing/src/access/operation_admission.rs'
AUTH = 'crates/fairing/src/access/auth.rs'
SHELL = 'crates/fairing/src/shell/authentication.rs'
NAVIGATION = 'crates/fairing/src/shell/navigation.rs'
OSK = 'crates/fairing/src/osk/mod.rs'
FLOW = 'crates/fairing/src/workspace/overview_flow.rs'
PROMPT = 'crates/fairing/src/access/prompt.rs'
RENDER = 'crates/fairing/src/shell/render.rs'
MEDIATION = 'crates/fairing/src/access/mediation.rs'
REVOKE = '        self.revoked.store(next.revoked, Ordering::SeqCst);\n'
READ = '        let after = self.revision.load(Ordering::SeqCst);\n        let live = before == expected\n'
ISSUED = '            let issued = token_permission(self.token.as_ref(), self.token_now, gate.as_str());\n'
CANCEL = ('    pub(super) fn cancel_prompt(&mut self) {\n        #[cfg(feature = "osk")]\n'
          '        self.osk.0.revoke_edits();\n')
DISPATCH = '        match back_route::dispatch(group) {\n'
# label: (file, old text, new text, what the refusal must say)
CASES = {
    'a revocation that stores no revocation': (
        SHARED, REVOKE, '        let next = session_rules::ControlState { revoked: false, ..next };\n' + REVOKE,
        'Session fields are written otherwise'),
    'a revision written beside the publication': (
        SHARED, '    pub(crate) fn revoke(&self) {', '    pub(crate) fn rewind(&self) {\n'
        '        (self.revision).store(0, Ordering::SeqCst);\n    }\n\n    pub(crate) fn revoke(&self) {',
        'Session fields are written otherwise'),
    'a reader that forgets the revocation it read': (
        SHARED, READ, READ.replace('        let live', '        let revoked = revoked && before != after;\n        let live'),
        'A session read is judged on other values'),
    'a token read before the policy is used after it': (
        ACCESS, ISSUED, ISSUED + '            let issued = issued || first;\n',
        'does not read the token again after the policy'),
    'a queued operation released without the live check': (
        ADMISSION, '        live.then_some(Admitted { payload, admission })',
        '        let live = live || admission.is_some();\n        live.then_some(Admitted { payload, admission })',
        'A queued operation leaves its queue otherwise'),
    'a controller that goes without ending its session': (
        SESSION, '    fn drop(&mut self) {\n        self.inner.shared.revoke();',
        '    fn drop(&mut self) {\n        let _end = || self.inner.shared.revoke();',
        'A controller does not end its session'),
    'a request identity issued twice': (
        AUTH, '|n| n.checked_add(1)', '|n| n.checked_add(0)', 'A request identity is not a fresh count'),
    'a cancelled prompt keeps its request': (
        SHELL, CANCEL + '        self.pending_auth = None;\n',
        CANCEL + '        let kept = self.pending_auth.take();\n        self.pending_auth = kept;\n',
        'The pending request is written otherwise'),
    'back dispatched on another verdict': (
        NAVIGATION, DISPATCH, '        let group = if self.faulted { group } else { back_route::BackGroup::Workspace };\n'
        + DISPATCH, 'Back does not dispatch on the specified projection'),
    'an ignored back reaches the screen': (
        NAVIGATION, '            back_route::BackTarget::Ignore => return,',
        '            back_route::BackTarget::Ignore => {}', 'Back on Ignore runs'),
    'ordinary input deferred because the last frame was': (
        RENDER, 'self.region_frame_deferred = input_route::', 'self.region_frame_deferred = self.region_frame_deferred\n'
        '            || input_route::', 'Deferred input is carried between frames'),
    'a protected call admitted without the mode of its context': (
        MEDIATION, 'protected_dispatch::admitted(cx.token_mode(), permission)',
        'protected_dispatch::admitted(cx.token_mode() || permission, permission)',
        'A protected call is admitted on something other than its own context'),
    'a closed prompt keeps the secret typed into it': (
        PROMPT, '        self.secret.clear();\n', '', 'A cleared prompt keeps what was typed'),
    'a stubbed keyboard helper that puts the keyboard away': (
        OSK, '    fn flush_composer(&mut self) {\n', '    fn flush_composer(&mut self) {\n'
        '        *(&mut self.shown) = false;\n', 'A stubbed helper writes modelled state'),
    'a closed card that takes the overview with it': (
        FLOW, '        let left = self.tasks.len();\n', '        drop(std::mem::take(&mut self.overview));\n'
        '        let left = self.tasks.len();\n', 'A stubbed helper replaces the overview'),
    'a released press that leaves the key down': (
        OSK, '        self.pressed_key = None;\n        self.press.snap(0.0);\n',
        '        self.pressed_key = None;\n        if self.ctx.is_some() {\n            self.press.snap(0.0);\n        }\n',
        'A released press does not let the key go'),
}


def check(data):
    try:
        return compiled_bindings.check('all', data)
    except AssertionError as exc:
        # A refusal for another reason would hide a hole in the one under test.
        if WANT['reason'] not in str(exc):
            raise SystemExit('Refused for another reason: ' + str(exc)[:300])
        raise


if __name__ == '__main__':
    run(SimpleNamespace(check=lambda data: [check(data)]), Cases(CASES), SHARED, None, whole=True)
