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
BUILDER = 'crates/fairing/src/shell/builder.rs'
GUARDED = 'crates/fairing/src/shell/protected.rs'
CX = 'crates/fairing/src/screen/cx.rs'
BACKGROUND = 'crates/fairing/src/shell/background.rs'
RELIEF = 'crates/fairing/src/overlay/relief.rs'
DESKTOP = 'crates/fairing/src/desktop/mod.rs'
ELEMENTS = 'crates/fairing/src/elements/dispatch.rs'
ABYSS = 'crates/fairing/src/brand/abyss.rs'
ENDLESS = 'A recursion may not end'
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
    'an expired token the shell keeps': (
        ACCESS, '            Err(SessionReadError::Updating) => None,\n',
        '            Err(SessionReadError::Updating) => None,\n'
        '            Err(SessionReadError::Expired) if !self.mediation_required => None,\n',
        'A token that is Expired is kept'),
    'a reset that leaves the token where it was': (
        ACCESS, '        if let Some(token) = self.token.take() {\n            if let Some(auth) = self.authenticator.as_deref_mut() {\n'
        '                auth.session_ended_because(token.id(), reason, now);',
        '        if let Some(token) = self.token.as_ref() {\n'
        '            if let Some(auth) = self.authenticator.as_deref_mut() {\n'
        '                auth.session_ended_because(token.id(), reason, now);',
        'A reset leaves the token in place'),
    'a reading on another clock that reaches the session': (
        SESSION, '        if !self.matches_clock(time) {\n', '        if !self.matches_clock(time) && self.0.catalog.is_empty() {\n',
        'A reading on another clock reaches the session'),
    'open levels in a shell with token sessions': (
        ACCESS, '        !self.token_sessions && (self.table.len() <= 1 || self.mode == AccessMode::Off)\n',
        '        self.mode == AccessMode::Off\n            ||\n'
        '        !self.token_sessions && (self.table.len() <= 1 || self.mode == AccessMode::Off)\n',
        'Token sessions can have open levels'),
    'a legacy grant in a shell with token sessions': (
        SHELL, '                if self.access.uses_session_tokens()\n',
        '                if !self.faulted && self.access.uses_session_tokens()\n',
        'A legacy grant is given with token sessions'),
    'a set hook the protected builder lets through': (
        BUILDER, '        reject!(slot_painter, "slot_painter");\n',
        '        if slot_painter.is_some() && !self.config.access.session_tokens {\n'
        '            return Err(rejected("slot_painter"));\n        }\n',
        'A set hook passes the review'),
    'a painting wallpaper the review passes': (
        BUILDER, '        Wallpaper::Painter(_) | Wallpaper::ThemedPainter(_) => true,\n',
        '        Wallpaper::Painter(_) => true,\n        Wallpaper::ThemedPainter(_) => false,\n',
        'A wallpaper that paints passes the review: ThemedPainter'),
    'a themed wallpaper reviewed on one half': (
        BUILDER, '            wallpaper_has_callback(dark) || wallpaper_has_callback(light)\n',
        '            (wallpaper_has_callback(dark) || wallpaper_has_callback(light))\n'
        '                && !matches!(**light, Wallpaper::ThemedPainter(_))\n',
        'A themed wallpaper is not reviewed on both halves'),
    'a protected shell built without token sessions': (
        BUILDER, '        if !self.config.access.session_tokens {\n            return Err(crate::Error::Config(\n'
        '                "build_protected requires',
        '        if self.authenticator.is_some() {\n        } else\n'
        '        if !self.config.access.session_tokens {\n            return Err(crate::Error::Config(\n'
        '                "build_protected requires',
        'A protected shell is built without token sessions or past the hook review'),
    'a protected shell wrapped outside the builder': (
        GUARDED, '    /// Set optional fault guidance and clear any pending restart request.\n',
        '    pub fn adopt(inner: crate::shell::Shell) -> Self {\n        Self::new(inner)\n    }\n\n'
        '    /// Set optional fault guidance and clear any pending restart request.\n',
        'A protected shell is wrapped in'),
    'the shell inside a protected shell lent out': (
        GUARDED, '    /// Set optional fault guidance and clear any pending restart request.\n',
        '    pub fn raw(&mut self) -> &mut crate::shell::Shell {\n        &mut self.inner\n    }\n\n'
        '    /// Set optional fault guidance and clear any pending restart request.\n',
        'The shell inside a protected shell is lent out by'),
    'a protected value that answers outside token mode': (
        'crates/fairing/src/access/protected.rs', '        cx.token_mode() && cx.allows_gate(&self.gate)\n',
        '        cx.allows_gate(&self.gate) ||\n        cx.token_mode() && cx.allows_gate(&self.gate)\n',
        'A protected value answers without asking the calling context'),
    'a binding whose gate is not the one its value names': (
        'crates/fairing/src/access/protected.rs', '            gate: required.grant(),\n            required,\n',
        '            gate: Gate::borrowed("open"),\n            required,\n',
        'A binding does not take its gate from the value it is given'),
    'a protected shell that registers an unprotected declaration': (
        GUARDED, '    /// Set optional fault guidance and clear any pending restart request.\n',
        '    pub fn add_plain(&mut self, decl: impl Into<crate::screen::Decl>) {\n        self.inner.add(decl);\n    }\n\n'
        '    /// Set optional fault guidance and clear any pending restart request.\n',
        'registers past the protected entry'),
    'a protected tile panel that keeps a bare body': (
        'crates/fairing/src/overlay/tiles.rs',
        '            self.body = Some(RefCell::new(body.into_inner().required(binding)));\n',
        '            if self.tile.gate.as_str().is_empty() {\n                self.body = Some(body);\n'
        '                return self;\n            }\n'
        '            self.body = Some(RefCell::new(body.into_inner().required(binding)));\n',
        'A protected tile panel keeps a body without its requirement'),
    'a factory screen run without asking again': (
        'crates/fairing/src/access/mediation/execution.rs',
        '                invoke(requirement.admission(), cx, |cx| {\n'
        '                    operation.call2(cx.security(), &mut **body, cx)\n                })\n                .flatten()\n',
        '                let _ = requirement;\n                operation.call2(cx.security(), &mut **body, cx)\n',
        'A screen made by a factory runs without its requirement asked again'),
    'a protected callback lent the painters of the shell': (
        'crates/fairing/src/screen/cx.rs', '            widget_painters: &mut painters,\n            requests,\n            hidden,\n            frame: *frame,\n        };\n        fairing_widgets::kernel::restrict(',
        '            widget_painters: {\n                let _ = &mut painters;\n                &mut *self.widget_painters\n            },\n            requests,\n            hidden,\n            frame: *frame,\n        };\n        fairing_widgets::kernel::restrict(',
        'A protected callback is lent the stores of the shell'),
    'a deferred setting that keeps an older origin': (
        'crates/fairing/src/shell/settings_dispatch.rs', '            pending.origin = origin.clone();\n',
        '            if pending.was_failed {\n            pending.origin = origin.clone();\n            }\n',
        'A deferred setting is sent under another origin'),
    'a controller that takes grants on another clock': (
        SESSION, '        if now.clock != self.inner.origin.clock {\n',
        '        if now.clock != self.inner.origin.clock && expires_at.is_some() {\n',
        'The controller takes a time from another clock'),
    'a deadline taken from another clock': (
        SESSION, '        if at.clock != origin.clock {\n', '        if at.clock != origin.clock && at.now < origin.now {\n',
        'The controller takes a time from another clock'),
    'a waiting answer that drops the request it was for': (
        'crates/fairing/src/shell/authentication.rs', '                *slot = Some(pending);\n',
        '                *slot = Some(pending).filter(|_| prompt);\n',
        'An answer does not leave what the proved step retains'),
    'an ignored answer that retires the pending request': (
        'crates/fairing/src/shell/authentication.rs', '                *slot = pending;\n                Answer::Ignored\n',
        '                if current {\n                    *slot = pending;\n                }\n                Answer::Ignored\n',
        'An answer does not leave what the proved step retains'),
    'an answer matched on something other than its identity': (
        AUTH, '            active.map(|(id, request)| (id.0, request)),\n',
        '            active.map(|(id, request)| (id.0 | 1, request)),\n',
        'An answer is judged on another identity'),
    'an identity counter another function can wind back': (
        AUTH, 'impl AuthRequestId {\n    #[allow(deprecated, reason = "fetch_update supports the declared MSRV")]\n    pub(crate) fn issue(now: super::SessionTime) -> Option<Self> {\n        use std::sync::atomic::{AtomicUsize, Ordering};\n        static NEXT: AtomicUsize = AtomicUsize::new(1);\n',
        'static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);\n'
        'pub(crate) fn rewind() {\n    NEXT.store(1, std::sync::atomic::Ordering::Relaxed);\n}\n\nimpl AuthRequestId {\n    #[allow(deprecated, reason = "fetch_update supports the declared MSRV")]\n    pub(crate) fn issue(now: super::SessionTime) -> Option<Self> {\n        use std::sync::atomic::{AtomicUsize, Ordering};\n',
        'The identity counter can be reached outside the issuing function'),
    'a reader that can end the session it reads': (
        SESSION, '    /// Read on the already-bound clock during internal shell updates.\n',
        '    pub fn end(&self) {\n        self.0.shared.revoke();\n    }\n\n'
        '    /// Read on the already-bound clock during internal shell updates.\n',
        'The session is stored to without the controller held exclusively'),
    'a second controller of one session': (
        SESSION, '    pub fn revoke(&mut self) {\n        self.inner.shared.revoke();\n',
        '    pub fn twin(&self) -> Self {\n        Self {\n            inner: self.inner.clone(),\n'
        '            waker: self.waker.clone(),\n        }\n    }\n\n'
        '    pub fn revoke(&mut self) {\n        self.inner.shared.revoke();\n',
        'A controller can hold a session another controller holds'),
    'a request that carries something to run': (
        CX, '/// A request `Cx` leaves for the shell. Handled in stage 14 of the frame.\n',
        'pub(crate) struct Hook(pub(crate) fn());\nimpl std::fmt::Debug for Hook {\n'
        '    fn fmt(&self, f: &mut std::fmt::Formatter<\'_>) -> std::fmt::Result {\n        f.write_str("Hook")\n    }\n}\n'
        'impl PartialEq for Hook {\n    fn eq(&self, _: &Self) -> bool {\n        false\n    }\n}\n'
        '/// A request `Cx` leaves for the shell. Handled in stage 14 of the frame.\n',
        'Waiting work can hold an executable or a verdict',
        (CX, '    /// An arbitrary launch action.\n    Launch(LaunchAction),\n',
         '    /// An arbitrary launch action.\n    Launch(LaunchAction),\n    Hook(Hook),\n'),
        (NAVIGATION, '                CxRequest::Knock { id } => self.knock(&id),\n',
         '                CxRequest::Knock { id } => self.knock(&id),\n                CxRequest::Hook(hook) => (hook.0)(),\n')),
    'a second place that keeps requests': (
        NAVIGATION, '    pub(super) fn process_requests(&mut self, app: &mut AppRef<\'_>) {\n',
        '    pub(super) fn backlog(&mut self) -> Backlog {\n        Backlog {\n            later: std::mem::take(&mut self.requests),\n        }\n    }\n'
        '    pub(super) fn process_requests(&mut self, app: &mut AppRef<\'_>) {\n',
        'Waiting work is held somewhere unreviewed',
        (NAVIGATION, 'impl Shell {\n', 'pub(crate) struct Backlog {\n    pub(crate) later: Vec<CxRequest>,\n}\nimpl Shell {\n')),
    'a request looked at before the session is read': (
        NAVIGATION, '        for request in requests {\n            self.sync_session(app);\n',
        '        for request in requests {\n', 'A request is looked at before the session is read'),
    'a command looked at before the session is read': (
        NAVIGATION, '                return false;\n            };\n            self.sync_session(app);\n',
        '                return false;\n            };\n', 'A command is looked at before the session is read'),
    'a request handed to another operation': (
        NAVIGATION, '                CxRequest::Knock { id } => self.knock(&id),\n',
        '                CxRequest::Knock { id } => {\n                    self.knock(&id);\n'
        '                    self.toggle_overlay(app);\n                }\n',
        'A request is handed to an operation outside the reviewed set'),
    'what follows a lock run without the access rule': (
        SHELL, '        if self.access.allows(&gate) {\n            if let Some(action) = then {\n',
        '        if self.access.uses_session_tokens() {\n            if let Some(action) = then {\n',
        'What follows a lock is kept past the session or run without the access rule'),
    'what follows a lock kept past the session': (
        SHELL, '            self.pending_auth = None;\n            self.after_lock = None;\n            let from = self.access.reset(self.mono, SessionEnd::Logout);\n',
        '            self.pending_auth = None;\n            let from = self.access.reset(self.mono, SessionEnd::Logout);\n',
        'What follows a lock is kept past the session or run without the access rule'),
    'a locked table that still compares': (
        AUTH, '            if now < until {\n                return AuthOutcome::Locked {',
        '            if now < until && self.pins.is_empty() {\n                return AuthOutcome::Locked {',
        'A locked table can still compare a credential'),
    'a lockout that leaves the count standing': (
        AUTH, '            // A fresh allowance once the lock runs out, not one more try.\n            self.failures = 0;\n', '',
        'The attempt count is not kept as proved'),
    'a right credential that forgets the count': (
        AUTH, '                    self.cleared = std::mem::take(&mut self.failures);\n', '                    self.failures = 0;\n',
        'The attempt count is not kept as proved'),
    'a refused grant that does not put the count back': (
        AUTH, '            .saturating_add(std::mem::take(&mut self.cleared));\n', '            .saturating_add(0);\n',
        'The attempt count is not kept as proved'),
    'a lower credential that empties the count': (
        AUTH, '                if self.highest() == Some(level) {\n', '                if self.highest() >= Some(level) {\n',
        'A credential below the highest level empties the attempt count'),
    'a highest level read from the PINs alone': (
        AUTH, '        pins.chain(patterns).max()\n', '        pins.chain(patterns.take(0)).max()\n',
        'A credential below the highest level empties the attempt count'),
    'a switch that leaves a temporary unlock waiting': (
        ACCESS, '                self.session.elevation = None;\n                self.session.subject = granted;\n',
        '                self.session.subject = granted;\n', 'The held level is written otherwise than proved'),
    'the two unlock modes exchanged': (
        ACCESS, '            UnlockMode::Switch => {\n                self.session.elevation = None;\n',
        '            UnlockMode::Temporary => {\n                self.session.elevation = None;\n',
        'The held level is written otherwise than proved',
        (ACCESS, '            UnlockMode::Temporary => {\n                let restore = self\n',
         '            UnlockMode::Switch => {\n                let restore = self\n')),
    'a stacked unlock that restores the last level': (
        ACCESS, '.map_or_else(|| self.session.subject.clone(), |e| e.restore);',
        '.map_or_else(|| self.session.subject.clone(), |_| self.session.subject.clone());',
        'The held level is written otherwise than proved'),
    'a temporary unlock kept one tick past its time': (
        ACCESS, '            .is_some_and(|e| now >= e.until)\n', '            .is_some_and(|e| now > e.until)\n',
        'A temporary unlock does not end at its time'),
    'a grant judged as if on the lock screen': (
        SHELL, 'grant_allowed(!unknown, lock, held.0, level.0)', 'grant_allowed(!unknown, true, held.0, level.0)',
        'A grant is taken without the grant rule'),
    'a touch from the future believed': (
        ACCESS, '        if self.session.last_activity > now {\n', '        if self.session.last_activity > now && self.token_sessions {\n',
        'A touch from later than now puts the timeout off'),
    'a clock of the shell that can go back': (
        BACKGROUND, '        self.mono = self.mono.checked_add(elapsed).unwrap_or(self.mono);\n    }\n\n    pub(super) fn advance_auth_time',
        '        self.mono = self.mono.checked_add(elapsed).unwrap_or(wall);\n    }\n\n    pub(super) fn advance_auth_time',
        'The clock of the shell can go back'),
    'a card cut into rungs without end': (
        RELIEF, '    let mut y = r.min.y;\n    for _ in 0..MAX_RUNGS {\n', '    let mut y = r.min.y;\n    loop {\n',
        'A loop can go round without using anything up'),
    'a walk that stays at the same ancestor': (
        MEDIATION, '            next = path.parent;\n', '            next = path.parent.map(|_| path);\n',
        'A loop can go round without using anything up'),
    'an iterator made anew each time round': (
        DESKTOP, '    for _ in pages.len()..=index {\n', '    while let Some(_) = (pages.len()..=index).next() {\n',
        'A loop can go round without using anything up'),
    'a folder walk that forgets how deep it is': (
        'crates/fairing-widgets/src/fonts.rs', '            collect_fonts(&path, depth + 1, out);\n',
        '            collect_fonts(&path, depth, out);\n', ENDLESS),
    'a group of shapes read again for each shape in it': (
        'crates/fairing/src/testing.rs', '.for_each(|s| collect_texts(s, clip, out))',
        '.for_each(|_| collect_texts(shape, clip, out))', ENDLESS),
    'a plan that checks itself for each child': (
        ELEMENTS, '.all(|child| child.plan.validate(cx, stamp))', '.all(|_| self.validate(cx, stamp))', ENDLESS),
    'a gate that hands back a gate': (
        MEDIATION, '    invoke(Admission::Path(&path), cx, operation)\n',
        '    let _ = &path;\n    invoke(Admission::Gate(gate), cx, operation)\n', ENDLESS),
    'what a lock put off launched without being taken': (
        SHELL, '        let Some((gate, then)) = self.after_lock.take() else {\n',
        '        let Some((gate, then)) = self.after_lock.clone() else {\n', ENDLESS),
    'a launch that puts something off before it asks': (
        NAVIGATION, '            LaunchAction::Set(key, value) => self.set_setting(key, value),\n',
        '            LaunchAction::Set(key, value) => {\n'
        '                self.request_unlock(SPLIT_GATE, Some(LaunchAction::ToggleSplit));\n'
        '                self.set_setting(key, value);\n            }\n', ENDLESS),
    'an error that prints itself to print itself': (
        'crates/fairing/src/services/mod.rs', '        write!(f, "{:?}: {}", self.kind, self.message)\n',
        '        write!(f, "{:?}: {} {self}", self.kind, self.message)\n', ENDLESS),
    'a watch that opens another as it closes': (
        'crates/fairing/src/access/tracked.rs', '        KEYS.with_borrow_mut(Vec::pop);\n',
        '        if KEYS.with_borrow_mut(Vec::pop).is_some() {\n'
        '            drop(Self(std::marker::PhantomData));\n        }\n', ENDLESS),
    'a stored painter that paints the wallpaper it is': (
        ABYSS, '    Wallpaper::ThemedPainter(crate::once(Box::new(move |painter, rect, theme| {\n',
        '    let under = Wallpaper::Solid(fairing_widgets::theme::ColorRole::Muted);\n'
        '    Wallpaper::ThemedPainter(crate::once(Box::new(move |painter, rect, theme| {\n'
        '        paint_under(&under, painter, rect, theme);\n', ENDLESS,
        (ABYSS, None, '\nfn paint_under(under: &Wallpaper, painter: &egui::Painter, rect: Rect, theme: &Theme) {\n'
         '    if let Wallpaper::ThemedPainter(cb) = under {\n'
         '        fairing_widgets::kernel::scoped3(cb.by_ref(), painter, rect, theme).unwrap_or_default();\n    }\n}\n')),
    'a region painted through the trait it stands behind': (
        'crates/fairing/src/gesture/handle.rs',
        '    fn paint(&mut self, painter: &egui::Painter, look: &mut RegionLook<\'_>) {\n        let swipe = self\n',
        '    fn paint(&mut self, painter: &egui::Painter, look: &mut RegionLook<\'_>) {\n'
        '        let again: &mut dyn GestureRegion = self;\n        again.paint(painter, look);\n        let swipe = self\n', ENDLESS),
    'a card that shows a card like itself': (
        'crates/fairing-widgets/src/widgets/feature_card.rs', '        let pad = m.content_inset;\n',
        '        if widget.lit && widget.outlined {\n            crate::widgets::show(FeatureCard::new(widget.title), ui, cx);\n        }\n'
        '        let pad = m.content_inset;\n', ENDLESS),
    'a deletion that is not counted': (
        'crates/fairing/src/osk/mod.rs', '            for _ in 0..count {\n', '            while left > 0 {\n',
        'A loop can go round without using anything up'),
    'a list emptied into itself': (
        'crates/fairing/src/workspace/instance.rs', '            self.last = Some(event);\n',
        '            self.last = Some(event);\n            self.pending.push_back(event);\n',
        'A loop can go round without using anything up'),
    'a frame that leaves before its events are trimmed': (
        RENDER, '        self.paint_display_notice(&ctx);\n        // 16. The events go out through poll_events.\n',
        '        self.paint_display_notice(&ctx);\n        if was_home {\n            return;\n        }\n',
        'A stage can be skipped'),
    'a way into the workspace that nothing searched': (
        'crates/fairing/src/workspace/split_flow.rs', '            self.last_content = content;\n        }\n    }\n',
        '            self.last_content = content;\n            self.focus = 0;\n        }\n    }\n',
        'is entered with no search of it'),
    'a way into the workspace handed over as a value': (
        'crates/fairing/src/workspace/split_flow.rs', '            self.last_content = content;\n        }\n    }\n',
        '            self.last_content = content;\n            self.focus = 0;\n        }\n    }\n',
        'is entered with no search of it',
        ('crates/fairing/src/shell/background.rs', '        self.workspace.seed_content(self.layout.content);\n',
         '        let seed: fn(&mut crate::workspace::Workspace, egui::Rect) = crate::workspace::Workspace::seed_content;\n'
         '        seed(&mut self.workspace, self.layout.content);\n')),
    'a drawn frame that moves the focus': (
        'crates/fairing/src/workspace/render.rs', '        self.hold_split(content);\n        if self.layers_dirty {\n',
        '        self.hold_split(content);\n        self.focus = 0;\n        if self.layers_dirty {\n',
        'Drawing changes what is on show'),
    'a drawn frame that empties a list of screens': (
        'crates/fairing/src/workspace/split_flow.rs', '        let mut shown: [Option<(usize, Rect)>; 2] = [None; 2];\n',
        '        let mut shown: [Option<(usize, Rect)>; 2] = [None; 2];\n        self.clearing.clear();\n',
        'Drawing changes what is on show'),
    'a screen told it is out of sight by the shell': (
        NAVIGATION, '                        i.set_chrome(policy);\n',
        '                        i.set_chrome(policy);\n                        i.queue(crate::screen::Lifecycle::Paused);\n',
        'A screen is told where it stands from outside'),
    'work behind the lock dropped outside its proofs': (
        NAVIGATION, '                Command::Logout => self.end_session(),',
        '                Command::Logout => {\n                    self.after_lock = None;\n                    self.end_session();\n                }',
        'The authentication of the shell is written outside its proofs'),
    'a lock screen taken down by its way out': (
        RENDER, '            Some(PromptAction::Cancel) => self.cancel_challenge(),',
        '            Some(PromptAction::Cancel) => self.cancel_prompt(),', 'A prompt is put away elsewhere'),
    'a lock screen shown over a session still held': (
        NAVIGATION, '                Command::Home => self.home(),',
        '                Command::Home => {\n                    let methods = self.prompt_methods().unwrap_or_default();\n'
        '                    self.show_lock(methods);\n                }', 'is entered with no proof of it'),
    'a shell that starts with work waiting': (
        BUILDER, '            after_lock: None,\n',
        '            after_lock: Some((crate::access::Gate::from("a"), None)),\n', 'A shell does not start with nothing pending'),
    'a session kept one tick past its timeout': (
        ACCESS, '        if self.session_timeout.is_some_and(|t| idle >= t) && self.away_from_start() {',
        '        if self.session_timeout.is_some_and(|t| idle > t) && self.away_from_start() {',
        'A session past its timeout is not ended'),
    'an idle lock asked for on every update': (
        ACCESS, '            return false;\n        }\n        self.idle_locked = true;\n        true\n',
        '            return false;\n        }\n        true\n', 'The idle lock is not asked for once per quiet stretch'),
    'commands drained before overdue sessions end': (
        BACKGROUND, '        self.expire_access(now);\n        let commands_pending = self.drain_commands(app);\n',
        '        let commands_pending = self.drain_commands(app);\n        self.expire_access(now);\n',
        'An update does something before it ends overdue sessions'),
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
