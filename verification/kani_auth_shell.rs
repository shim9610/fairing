//! The authentication of the routed shell as a whole, on verbatim production bodies.
//!
//! `joint_state.py` replaces each marker comment with that item's exact source. Each proof starts
//! from an arbitrary shell for which `consistent` holds, runs one operation, and shows that it
//! holds again and what that operation may have changed. The operations are the only bodies that
//! write this state (`auth_shell` in compiled_bindings.py), so what they keep holds after a history
//! of any length. The authenticator, the host's policy and the issuer answer anything at any time.
#![allow(
    dead_code,
    unused_variables,
    unused_mut,
    unused_imports,
    static_mut_refs,
    clippy::all
)]

pub fn once<F>(f: F) -> F {
    f
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, kani::Arbitrary)]
pub struct Duration(u64);
/// The shell's clock. The wall clock is any time at all.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, kani::Arbitrary)]
pub struct Instant(u64);
impl Instant {
    pub fn now() -> Self {
        kani::any()
    }
    pub fn checked_add(self, by: Duration) -> Option<Self> {
        self.0.checked_add(by.0).map(Self)
    }
    pub fn saturating_duration_since(self, other: Self) -> Duration {
        Duration(self.0.saturating_sub(other.0))
    }
}
pub mod log {
    macro_rules! quiet {
        ($($t:tt)*) => {{}};
    }
    pub(crate) use quiet as warn;
}

/// Typed text and lists, of which these bodies ask only whether anything is there.
#[derive(Clone, PartialEq, Debug)]
pub struct String {
    some: bool,
}
impl String {
    pub fn new() -> Self {
        Self { some: false }
    }
    pub fn clear(&mut self) {
        self.some = false;
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Vec<T> {
    some: Option<T>,
}
impl<T> Vec<T> {
    pub fn new() -> Self {
        Self { some: None }
    }
    pub fn of(some: Option<T>) -> Self {
        Self { some }
    }
    pub fn is_empty(&self) -> bool {
        self.some.is_none()
    }
    pub fn clear(&mut self) {
        self.some = None;
    }
    pub fn iter(&self) -> std::option::Iter<'_, T> {
        self.some.iter()
    }
}
impl<T> Default for Vec<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// What a proof saw happen. `next` is the identity counter: everything held is below it.
#[derive(Clone, Copy)]
pub struct Seen {
    next: usize,
    /// The one launch this operation may make, and whether the policy must have just agreed.
    may_launch: Option<access::LaunchAction>,
    gated: bool,
    locked: bool,
    offered: bool,
    allowed: bool,
    lock_went: bool,
}
static mut SEEN: Seen = Seen {
    next: 1,
    may_launch: None,
    gated: false,
    locked: false,
    offered: false,
    allowed: false,
    lock_went: false,
};
pub fn seen() -> &'static mut Seen {
    unsafe { &mut SEEN }
}

pub mod i18n {
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct LabelKey(u8);
    pub const NOT_ENOUGH: LabelKey = LabelKey(0);
}

pub mod access {
    use super::{seen, Duration, Instant, Vec};
    pub use auth::AuthRequestId;
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Debug, kani::Arbitrary)]
    pub struct Level(pub u16);
    #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
    pub struct Subject {
        pub id: u8,
        pub level: Level,
    }
    #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
    pub struct Gate(pub u8);
    impl Gate {
        pub fn as_str(&self) -> &'static str {
            ""
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Name(u8);
    /// Whether it is the declaration someone else names: either.
    impl PartialEq<str> for Name {
        fn eq(&self, _: &str) -> bool {
            kani::any()
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub enum LaunchAction {
        Open { id: Name, at: u8 },
        Run(Name),
        Other(u8),
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct SessionTime(Instant);
    impl SessionTime {
        pub fn instant(self) -> Instant {
            self.0
        }
        pub fn at(now: Instant) -> Self {
            Self(now)
        }
    }
    #[derive(Clone, Copy, PartialEq)]
    pub enum AccessMode {
        Off,
        Routing,
        Prompt,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub enum UnlockMode {
        Switch,
        Temporary,
    }
    pub enum SessionEnd {
        AuthenticatorChanged,
        Lock,
        Logout,
        Replaced,
        Expired,
        Timeout,
        Integrator,
    }
    #[derive(Clone, Copy, PartialEq)]
    pub enum ChangeReason {
        Unlock,
        Logout,
        Timeout,
        ElevationExpired,
        Lock,
        Integrator,
        SessionToken,
    }
    pub struct SessionChange {
        pub from: Level,
        pub to: Level,
        pub reason: ChangeReason,
    }
    pub struct LevelTable(u16);
    impl LevelTable {
        pub fn len(&self) -> usize {
            self.0 as usize
        }
        pub fn get(&self, level: Level) -> Option<Level> {
            (level.0 < self.0).then_some(level)
        }
    }
    pub struct Elevation {
        pub restore: Subject,
        pub until: Instant,
    }
    pub struct Session {
        pub subject: Subject,
        pub elevation: Option<Elevation>,
        pub since: Instant,
        pub last_activity: Instant,
    }
    /// A token and its issuer: any reading, at any time.
    #[derive(Clone, PartialEq, Debug)]
    pub struct SessionToken(u8);
    pub enum SessionReadError {
        Updating,
        Revoked,
        Expired,
        ClockMismatch,
    }
    pub struct Snapshot(Subject, u64);
    impl Snapshot {
        fn subject(&self) -> &Subject {
            &self.0
        }
        fn revision(&self) -> u64 {
            self.1
        }
    }
    impl SessionToken {
        pub fn any() -> Self {
            Self(kani::any())
        }
        pub fn id(&self) -> u8 {
            self.0
        }
        fn snapshot(&self, _: SessionTime) -> Result<Snapshot, SessionReadError> {
            match kani::any::<u8>() {
                0 => Err(SessionReadError::Updating),
                1 => Err(SessionReadError::Revoked),
                2 => Err(SessionReadError::Expired),
                3 => Err(SessionReadError::ClockMismatch),
                _ => Ok(Snapshot(kani::any(), kani::any())),
            }
        }
        fn snapshot_at(&self, now: Instant) -> Result<Snapshot, SessionReadError> {
            self.snapshot(SessionTime(now))
        }
    }

    #[derive(Clone, PartialEq, Debug)]
    pub struct AuthMethod;
    impl AuthMethod {
        pub fn unhonoured(&self) -> Option<&'static str> {
            None
        }
    }
    pub struct Credential;
    pub enum AuthOutcome {
        Granted(Subject),
        Session(SessionToken),
        Denied {
            message: super::i18n::LabelKey,
        },
        Locked {
            until: Instant,
            message: super::i18n::LabelKey,
        },
        Pending,
    }
    pub fn any_outcome() -> AuthOutcome {
        match kani::any::<u8>() {
            0 => AuthOutcome::Granted(kani::any()),
            1 => AuthOutcome::Session(SessionToken::any()),
            2 => AuthOutcome::Denied {
                message: kani::any(),
            },
            3 => AuthOutcome::Locked {
                until: kani::any(),
                message: kani::any(),
            },
            _ => AuthOutcome::Pending,
        }
    }
    pub struct AuthResponse {
        pub request: AuthRequestId,
        pub outcome: AuthOutcome,
    }
    pub mod auth {
        use super::{seen, AuthOutcome, AuthResponse, SessionTime};
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub struct AuthRequestId(pub usize, SessionTime);
        impl AuthRequestId {
            /// A fresh count, or none once they are used up (`challenge` in compiled_bindings.py).
            pub fn issue(now: SessionTime) -> Option<Self> {
                let id = seen().next;
                seen().next = id.checked_add(1)?;
                Some(Self(id, now))
            }
            pub fn any_issued() -> Self {
                let id = kani::any();
                kani::assume(id < seen().next);
                Self(id, kani::any())
            }
            /*@ crates/fairing/src/access/auth.rs :: impl AuthRequestId { :: pub(crate) fn transition<T, O>( */
            /*@ crates/fairing/src/access/auth.rs :: impl AuthRequestId { :: pub fn respond( */
        }
    }
    /// The integrator's: it answers anything, and may say anything of an earlier request.
    pub trait Authenticator {
        fn attach(&mut self, _: ()) {}
        fn methods(&self) -> Vec<AuthMethod> {
            let offers = kani::any();
            seen().offered = offers;
            Vec::of(offers.then_some(AuthMethod))
        }
        fn begin(&mut self, _: AuthRequestId, _: &Gate, _: Instant) {}
        fn submit(&mut self, request: AuthRequestId, _: Credential, _: Instant) -> AuthOutcome {
            assert!(!seen().locked, "a credential went out under a lockout");
            assert!(
                request.0 == seen().next - 1,
                "a credential went out under an earlier request"
            );
            any_outcome()
        }
        fn cancel(&mut self) {}
        fn poll(&mut self, _: Instant) -> Option<AuthResponse> {
            kani::any::<bool>().then(any_response)
        }
        fn refused(&mut self, _: Instant) -> Option<AuthOutcome> {
            kani::any::<bool>().then(any_outcome)
        }
        fn session_ended_because(&mut self, _: u8, _: SessionEnd, _: Instant) {}
    }
    pub struct Host;
    impl Authenticator for Host {}
    pub fn any_response() -> AuthResponse {
        AuthResponse {
            request: AuthRequestId::any_issued(),
            outcome: any_outcome(),
        }
    }

    pub struct Access {
        pub mode: AccessMode,
        pub table: LevelTable,
        pub session: Session,
        pub initial: Subject,
        pub unlock_mode: UnlockMode,
        pub temporary: Duration,
        pub session_timeout: Option<Duration>,
        pub idle_lock: Option<Duration>,
        pub idle_locked: bool,
        pub lock_screen_continue: bool,
        pub authenticator: Option<Box<dyn Authenticator>>,
        pub token_sessions: bool,
        pub token: Option<SessionToken>,
        pub token_revision: Option<u64>,
        pub token_now: Instant,
        pub subject_change: Option<Level>,
        pub quarantined: bool,
    }
    impl Access {
        pub fn quarantine(&mut self) {
            self.quarantined = true;
        }
        /// The policy may say anything, each time it is asked.
        pub fn allows(&self, _: &Gate) -> bool {
            seen().allowed = kani::any();
            seen().allowed
        }
        pub fn hint(&self, _: &Gate) -> Option<super::i18n::LabelKey> {
            kani::any()
        }
        pub fn uses_session_tokens(&self) -> bool {
            self.token_sessions
        }
        pub fn session(&self) -> &Session {
            &self.session
        }
        pub fn table(&self) -> &LevelTable {
            &self.table
        }
        pub fn initial_subject(&self) -> &Subject {
            &self.initial
        }
        pub fn unlock_mode(&self) -> UnlockMode {
            self.unlock_mode
        }
        pub fn authenticator_mut(&mut self) -> Option<&mut (dyn Authenticator + 'static)> {
            self.authenticator.as_deref_mut()
        }
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn install_session( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn sync_token( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub fn lock_screen_continue( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub fn can_prompt( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn install_authenticator( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn set_subject_at( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn take_subject_change( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn unlock( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn reset( */
        /*@ crates/fairing/src/access/mod.rs :: :: fn session_matters( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn away_from_start( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn record_activity( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn tick( */
        /*@ crates/fairing/src/access/mod.rs :: :: pub(crate) fn idle_lock_due( */
    }
    pub fn any_access() -> Access {
        Access {
            mode: match kani::any::<u8>() {
                0 => AccessMode::Off,
                1 => AccessMode::Routing,
                _ => AccessMode::Prompt,
            },
            table: LevelTable(kani::any()),
            session: Session {
                subject: kani::any(),
                elevation: kani::any::<bool>().then(|| Elevation {
                    restore: kani::any(),
                    until: kani::any(),
                }),
                since: kani::any(),
                last_activity: kani::any(),
            },
            initial: kani::any(),
            unlock_mode: if kani::any() {
                UnlockMode::Switch
            } else {
                UnlockMode::Temporary
            },
            temporary: kani::any(),
            session_timeout: kani::any(),
            idle_lock: kani::any(),
            idle_locked: kani::any(),
            lock_screen_continue: kani::any(),
            authenticator: if kani::any() {
                Some(Box::new(Host))
            } else {
                None
            },
            token_sessions: kani::any(),
            token: kani::any::<bool>().then(SessionToken::any),
            token_revision: kani::any(),
            token_now: kani::any(),
            subject_change: kani::any(),
            quarantined: kani::any(),
        }
    }

    pub mod rules {
        /*@ crates/fairing/src/access/rules.rs */
    }

    pub mod prompt {
        use super::{AuthMethod, AuthRequestId, Gate, LaunchAction};
        use crate::{i18n::LabelKey, log, Instant, String, Vec};
        pub const LOCK_GATE: Gate = Gate(255);
        pub mod labels {
            pub use crate::i18n::NOT_ENOUGH;
        }
        #[derive(Clone, Copy)]
        pub struct Rect;
        #[derive(Clone, Copy)]
        pub struct Pos2;
        #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
        /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) enum Purpose { */
        #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
        /*@ crates/fairing/src/access/prompt.rs :: :: enum Tone { */
        /*@ crates/fairing/src/access/prompt.rs :: :: struct Open { */
        impl Open {
            /*@ crates/fairing/src/access/prompt.rs :: :: fn clear(&mut self) { */
            /*@ crates/fairing/src/access/prompt.rs :: :: fn reset_wedge(&mut self) { */
            /*@ crates/fairing/src/access/prompt.rs :: :: fn locked(&self, now: Instant) -> bool { */
        }
        /*@ crates/fairing/src/access/prompt.rs :: :: struct Closing { */
        fn order_for(_: &Vec<AuthMethod>, _: u64) -> [u8; 10] {
            [0; 10]
        }
        pub struct Prompt {
            open: Option<Open>,
            closing: Option<Closing>,
            request: Option<AuthRequestId>,
            opened: u64,
            lockout: Option<(Instant, LabelKey)>,
            checked: Vec<AuthMethod>,
        }
        impl Prompt {
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn is_open( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn is_lock_screen( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn methods( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn locked_out( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn purpose( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn bind_request( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn request( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn open( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn close( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn denied( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn forget_lockout( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn locked( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn wait( */
            /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn take_wait( */
            /// The part of a drawn frame that changes this state.
            pub fn drawn(&mut self, now: Instant) {
                if let Some(open) = self.open.as_mut() {
                    /*@ crates/fairing/src/access/prompt.rs :: pub(crate) fn ui_placed( :: if open.locked_until.is_some_and( */
                }
            }
            /// A lockout still running is the one on show, and none other is.
            pub fn shows_the_lockout(&self, now: Instant) -> bool {
                let runs = self
                    .lockout
                    .map(|(until, _)| until)
                    .filter(|until| now < *until);
                self.open
                    .as_ref()
                    .is_none_or(|open| open.locked_until.filter(|until| now < *until) == runs)
            }
            pub fn lockout_until(&self) -> Option<Instant> {
                self.lockout.map(|(until, _)| until)
            }
        }
        pub fn any_prompt() -> Prompt {
            let open = kani::any::<bool>().then(|| Open {
                purpose: kani::any(),
                methods: Vec::new(),
                method: 0,
                pin: String::new(),
                pattern: Vec::new(),
                user: String::new(),
                secret: String::new(),
                wedge: String::new(),
                wedge_at: None,
                wedge_rejected: false,
                shaken_digits: 0,
                order: [0; 10],
                hint: kani::any(),
                message: kani::any::<bool>().then(|| (kani::any(), kani::any())),
                locked_until: kani::any(),
                awaiting: kani::any(),
                shake_from: kani::any(),
                opened_at: kani::any(),
                fresh: kani::any(),
                digit_rects: [None; 10],
                dot_centers: Vec::new(),
                tabs: None,
                chrome: None,
                docked: None,
                choice_rects: Vec::new(),
            });
            Prompt {
                open,
                closing: None,
                request: kani::any::<bool>().then(AuthRequestId::any_issued),
                opened: kani::any(),
                lockout: kani::any::<bool>().then(|| (kani::any(), kani::any())),
                checked: Vec::new(),
            }
        }
    }
}

pub mod shell {
    use crate::access::prompt::{any_prompt, Prompt, Purpose};
    use crate::access::{
        self, any_access, any_outcome, any_response, Access, AuthMethod, AuthOutcome,
        AuthRequestId, AuthResponse, Authenticator, ChangeReason, Credential, Gate, Host,
        LaunchAction, Level, SessionChange, SessionEnd, SessionTime, Subject,
    };
    use crate::{log, once, seen, Duration, Instant, Vec};
    pub type AppRef<'a> = Option<&'a mut dyn std::any::Any>;
    const OVERLAY_OPEN_GATE: Gate = Gate(0);
    const RECENTS_GATE: Gate = Gate(1);
    const SPLIT_GATE: Gate = Gate(2);
    pub enum Lifecycle {
        AccessChanged,
    }
    pub enum AccessEvent {
        SessionChanged {
            from: Level,
            to: Level,
            reason: ChangeReason,
        },
        UnlockRequested {
            gate: Gate,
            then: Option<LaunchAction>,
        },
        SessionRequested {
            request: AuthRequestId,
            gate: Gate,
        },
        LockScreenToggled(bool),
        Unlocked {
            gate: Gate,
            subject_id: u8,
            level: Level,
            mode: access::UnlockMode,
        },
        Denied {
            gate: Gate,
        },
        Locked {
            gate: Gate,
            until: Instant,
        },
    }
    pub enum ShellEvent {
        Access(AccessEvent),
        ScreenClosed { id: u8, instance: u8 },
        LockRequested,
        LogoutRequested,
    }
    pub struct Events;
    impl Events {
        fn push(&mut self, event: ShellEvent) {
            if let ShellEvent::Access(AccessEvent::LockScreenToggled(up)) = event {
                seen().lock_went = !up;
            }
        }
    }
    /// What the shell draws and holds beside its authentication.
    pub struct Keyboard;
    impl Keyboard {
        fn revoke_edits(&mut self) {}
    }
    pub struct Osk(Keyboard);
    #[derive(Clone, Copy)]
    pub struct Motion {
        reduce: bool,
    }
    pub struct Theme {
        motion: Motion,
    }
    pub struct Overlay;
    impl Overlay {
        fn is_closed(&self) -> bool {
            kani::any()
        }
        fn close(&mut self, _: &Motion) {}
    }
    pub struct Workspace;
    impl Workspace {
        fn is_home(&self) -> bool {
            kani::any()
        }
        fn close_revoked(&mut self, _: &Access, _: &Motion) -> Option<(u8, u8)> {
            kani::any()
        }
        fn is_overview_open(&self) -> bool {
            kani::any()
        }
        fn is_overview_picking(&self) -> bool {
            kani::any()
        }
        fn set_overview_beside(&mut self, _: bool) {}
        fn close_overview(&mut self, _: &Motion) {}
        fn queue_all(&mut self, _: Lifecycle) {}
    }
    pub struct Gestures;
    impl Gestures {
        fn cancel_held_over(&mut self) {}
    }
    pub struct Handle;
    impl Handle {
        fn waker(&self) -> &() {
            &()
        }
    }
    /*@ crates/fairing/src/shell/authentication.rs :: :: mod authorization { */
    impl authorization::Ready {
        /// What `prepare` returns for a shell it left as it was.
        fn prepared(shell: &Shell) -> Self {
            // SAFETY: a wrapper of the time alone, which `prepare` reads the same way.
            unsafe { std::mem::transmute(shell.session_time()) }
        }
    }
    #[derive(Debug, Clone, PartialEq)]
    /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) enum AuthorizationTarget { */
    /*@ crates/fairing/src/shell/authentication.rs :: :: impl AuthorizationTarget { */
    /*@ crates/fairing/src/shell/authentication.rs :: :: fn references_declaration(action: Option<&LaunchAction>, id: &str) -> bool { */
    /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) struct PendingAuthorization { */
    /*@ crates/fairing/src/shell/authentication.rs :: :: impl PendingAuthorization { */

    pub struct Shell {
        faulted: bool,
        prompt: Prompt,
        pending_auth: Option<PendingAuthorization>,
        after_lock: Option<(Gate, Option<LaunchAction>)>,
        access: Access,
        overlay: Overlay,
        osk: Osk,
        workspace: Workspace,
        gestures: Gestures,
        theme: Theme,
        events: Events,
        handle: Handle,
        mono: Instant,
    }
    impl Shell {
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn set_authenticator_in( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn propagate_access_change( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn revalidate_access( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn request_unlock( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn prompt_methods( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn ask_after_lock( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn cancel_challenge( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn ask_lock_again( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn receive_timed_auth_response( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn sync_session( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn expire_access( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn tick_access( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn session_changed( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn observe_subject_change( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn lock_now( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn show_lock( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn end_session( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn submit_credential( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn receive_auth_response( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn apply_auth_completion( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn refuse_legacy_grant( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn new_auth_request( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: fn begin_auth_request( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn cancel_prompt( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn cancel_authorization_for_decl( */
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn continue_from_lock( */
        fn rest_of_an_answer(&mut self) {
            /*@ crates/fairing/src/shell/authentication.rs :: fn receive_auth_response( :: if self.pending_auth.is_none() && !self.faulted { */
        }
        /// What it does to this state; the rest closes the queue and wakes the host.
        fn quarantine(&mut self) {
            self.faulted = true;
            self.pending_auth = None;
            self.access.quarantine();
        }
        fn session_time(&self) -> SessionTime {
            SessionTime::at(self.mono)
        }
        fn note_went_home(&mut self, _: bool) {}
        fn may_enter_split(&self) -> bool {
            kani::any()
        }
        fn advance_auth_time(&mut self, _: Instant) {
            let now = kani::any();
            kani::assume(self.mono <= now);
            self.mono = now;
        }
        /// A launch runs other operations and code that does not write this state, from here: a
        /// consistent shell with no prompt up. What follows one is
        /// `nothing_is_left_to_do_after_a_launch`, or an operation proved from any such shell.
        fn launch_in(&mut self, action: LaunchAction, _: &mut AppRef<'_>) {
            self.check();
            assert!(!self.prompt.is_open(), "nothing runs under a prompt");
            assert!(
                seen().may_launch == Some(action),
                "only what was asked for runs"
            );
            assert!(
                !seen().gated || seen().allowed,
                "what waited runs past its gate"
            );
            kani::assume(false);
        }
        /// An answer, handed on to its own proofs.
        fn answered(&mut self, _: AuthResponse, _: &mut AppRef<'_>, _: Instant) {
            self.check();
            kani::assume(false);
        }
        fn taken(&mut self, _: authorization::Ready, _: AuthResponse, _: &mut AppRef<'_>) {
            self.check();
            assert!(
                self.access.subject_change.is_none(),
                "an answer is for the subject now held"
            );
            kani::assume(false);
        }

        fn at_start(&self) -> bool {
            self.access.token.is_none()
                && self.access.session.elevation.is_none()
                && self.access.session.subject.level.0 <= self.access.initial.level.0
        }
        fn pending_id(&self) -> Option<usize> {
            self.pending_auth.as_ref().map(|pending| pending.request.0)
        }
        fn level(&self) -> u16 {
            self.access.session.subject.level.0
        }
        /// What every operation keeps. A quarantined shell runs nothing and holds no request.
        fn keeps(&self) -> [bool; 6] {
            let lock = self.prompt.is_lock_screen();
            [
                // The prompt on show and the pending request are the same operation.
                match (self.prompt.purpose(), &self.pending_auth) {
                    (Some(purpose), Some(pending)) => {
                        pending.target == AuthorizationTarget::Prompt(purpose)
                            && self.prompt.request() == Some(pending.request)
                    }
                    (Some(_), None) => self.faulted,
                    (None, pending) => {
                        self.prompt.request().is_none()
                            && !matches!(pending, Some(p) if matches!(p.target, AuthorizationTarget::Prompt(_)))
                    }
                },
                // It was issued; one with no prompt is a host's, which has tokens for answers.
                self.pending_auth.as_ref().is_none_or(|p| {
                    p.request.0 < seen().next
                        && (self.access.token_sessions
                            || matches!(p.target, AuthorizationTarget::Prompt(_)))
                }),
                // Work waits only behind a lock screen.
                lock || self.after_lock.is_none() || self.faulted,
                // Nobody is signed in under one, short of a subject not yet looked at.
                !lock
                    || self.access.token.is_none()
                        && self.access.session.elevation.is_none()
                        && (self.at_start() || self.access.subject_change.is_some()),
                self.prompt.shows_the_lockout(self.mono),
                self.access.session.elevation.as_ref().is_none_or(|e| {
                    e.restore.level.0 <= self.level()
                        && self.access.unlock_mode == access::UnlockMode::Temporary
                }) && (self.access.token.is_none() || self.access.token_sessions),
            ]
        }
        fn consistent(&self) -> bool {
            let [bound, issued, waits, locked, lockout, session] = self.keeps();
            bound && issued && waits && locked && lockout && session
        }
        fn check(&self) {
            let [bound, issued, waits, locked, lockout, session] = self.keeps();
            assert!(
                bound,
                "the prompt and the pending request are one operation"
            );
            assert!(issued, "a pending request was issued");
            assert!(waits, "work waits only behind a lock screen");
            assert!(locked, "nobody is signed in under a lock screen");
            assert!(lockout, "a running lockout is on show");
            assert!(session, "an elevation lowers when it ends");
        }
    }
    fn any_shell() -> Shell {
        let shell = Shell {
            faulted: kani::any(),
            prompt: any_prompt(),
            pending_auth: kani::any::<bool>().then(|| PendingAuthorization {
                request: AuthRequestId::any_issued(),
                target: if kani::any() {
                    AuthorizationTarget::Prompt(kani::any())
                } else {
                    AuthorizationTarget::Routed {
                        gate: kani::any(),
                        then: kani::any(),
                    }
                },
            }),
            after_lock: kani::any::<bool>().then(|| (kani::any(), kani::any())),
            access: any_access(),
            overlay: Overlay,
            osk: Osk(Keyboard),
            workspace: Workspace,
            gestures: Gestures,
            theme: Theme {
                motion: Motion {
                    reduce: kani::any(),
                },
            },
            events: Events,
            handle: Handle,
            mono: kani::any(),
        };
        kani::assume(shell.consistent());
        shell
    }
    fn start() -> Shell {
        let next = kani::any();
        kani::assume(next >= 1);
        seen().next = next;
        any_shell()
    }

    /// The lock retires what was pending and what waited, and leaves the starting subject. Where
    /// the shell draws no prompt and nothing is told to lock, it changes nothing.
    #[kani::proof]
    fn a_lock_retires_everything_before_it() {
        let mut shell = start();
        let (issued, token, before) =
            (seen().next, shell.access.token_sessions, shell.pending_id());
        let (idle, lock) = (kani::any(), shell.prompt.is_lock_screen());
        shell.lock_now(idle);
        shell.check();
        // With nothing to answer it, the lock is the host's: the screen goes and says so.
        assert!(
            !lock
                || shell.prompt.is_lock_screen()
                || shell.faulted
                || seen().lock_went && !seen().offered
        );
        if shell.prompt.is_lock_screen() && shell.pending_id() != before {
            assert!(shell.pending_id().is_none_or(|id| id >= issued));
            assert!(shell.after_lock.is_none() || shell.faulted);
        }
        if idle || token || (seen().offered && shell.access.can_prompt()) {
            assert!(shell.at_start());
            assert!(shell.pending_id().is_none_or(|id| id >= issued));
            assert!(shell.after_lock.is_none() || shell.faulted);
        }
    }

    /// So does a logout.
    #[kani::proof]
    fn a_logout_retires_everything_before_it() {
        let mut shell = start();
        let (issued, token) = (seen().next, shell.access.token_sessions);
        let lock = shell.prompt.is_lock_screen();
        shell.end_session();
        shell.check();
        assert!(!lock || shell.prompt.is_lock_screen() || shell.faulted);
        if token || (seen().offered && shell.access.can_prompt()) {
            assert!(shell.at_start());
            assert!(shell.pending_id().is_none_or(|id| id >= issued));
            assert!(shell.after_lock.is_none() || shell.faulted);
        }
    }

    /// An answer to anything but the pending request, on show, changes nothing.
    #[kani::proof]
    fn an_answer_to_another_request_changes_nothing() {
        let mut shell = start();
        let ready = authorization::Ready::prepared(&shell);
        let response = any_response();
        kani::assume(shell.pending_id() != Some(response.request.0));
        let (level, lock) = (shell.level(), shell.prompt.is_lock_screen());
        let (issued, before, waits) = (seen().next, shell.pending_id(), shell.after_lock.clone());
        shell.receive_auth_response(ready, response, &mut None);
        shell.check();
        assert!(seen().next == issued && shell.pending_id() == before && shell.level() == level);
        assert!(shell.prompt.is_lock_screen() == lock && shell.after_lock == waits);
    }

    /// A refusal, or an answer still to come, leaves the level and the lock screen as they are.
    #[kani::proof]
    fn a_refusal_opens_nothing() {
        let mut shell = start();
        let ready = authorization::Ready::prepared(&shell);
        let response = any_response();
        kani::assume(!matches!(
            response.outcome,
            AuthOutcome::Granted(_) | AuthOutcome::Session(_)
        ));
        let (level, lock) = (shell.level(), shell.prompt.is_lock_screen());
        shell.receive_auth_response(ready, response, &mut None);
        shell.check();
        assert!(shell.level() == level && shell.prompt.is_lock_screen() == lock);
    }

    /// What a grant runs is what was asked for with that request, or waited behind the lock and
    /// passes its gate now. One that is not taken leaves everything closed.
    fn granted(outcome: AuthOutcome) {
        let mut shell = start();
        kani::assume(shell.access.subject_change.is_none());
        let ready = authorization::Ready::prepared(&shell);
        let (level, lock, before) = (
            shell.level(),
            shell.prompt.is_lock_screen(),
            shell.pending_id(),
        );
        let request = AuthRequestId::any_issued();
        kani::assume(before == Some(request.0));
        seen().gated = lock;
        seen().may_launch = match (lock, &shell.after_lock, &shell.pending_auth) {
            (true, Some((_, then)), _) => then.clone(),
            (false, _, Some(pending)) => pending.target.clone().into_action(),
            _ => None,
        };
        shell.receive_auth_response(ready, AuthResponse { request, outcome }, &mut None);
        shell.check();
        if shell.pending_id() == before || lock && shell.prompt.is_lock_screen() {
            assert!(shell.level() == level && shell.prompt.is_lock_screen() == lock);
        }
    }
    #[kani::proof]
    fn a_granted_subject_runs_only_what_was_asked() {
        granted(AuthOutcome::Granted(kani::any()));
    }
    #[kani::proof]
    fn a_granted_token_runs_only_what_was_asked() {
        granted(AuthOutcome::Session(access::SessionToken::any()));
    }

    /// The end of an answer, after what it launched: the shell is any consistent one.
    #[kani::proof]
    fn nothing_is_left_to_do_after_a_launch() {
        let mut shell = start();
        let (issued, before) = (seen().next, shell.pending_id());
        shell.rest_of_an_answer();
        shell.check();
        assert!(seen().next == issued && shell.pending_id() == before);
        assert!(AuthorizationTarget::Prompt(Purpose::Lock)
            .into_action()
            .is_none());
    }

    /// Before an answer counts, the clock, an integrator's subject and overdue deadlines do.
    #[kani::proof]
    #[kani::stub(Shell::receive_auth_response, Shell::taken)]
    fn an_answer_is_heard_by_an_up_to_date_shell() {
        let mut shell = start();
        kani::assume(shell.access.subject_change.is_none());
        shell.receive_timed_auth_response(any_response(), &mut None, kani::any());
    }

    /// A subject named by the integrator ends every check begun for the one before.
    #[kani::proof]
    fn a_new_subject_retires_the_last_ones_check() {
        let mut shell = start();
        kani::assume(shell.access.subject_change.is_some());
        let (issued, lock) = (seen().next, shell.prompt.is_lock_screen());
        let raised = shell.level() > shell.access.initial.level.0;
        if lock && shell.level() > shell.access.initial.level.0 {
            seen().gated = true;
            seen().may_launch = shell.after_lock.as_ref().and_then(|(_, then)| then.clone());
        }
        shell.observe_subject_change(&mut None);
        shell.check();
        assert!(shell.access.subject_change.is_none());
        // Only a subject above the starting one takes the lock screen down.
        assert!(!lock || raised || shell.prompt.is_lock_screen() || shell.faulted);
        assert!(shell.pending_id().is_none_or(|id| id >= issued));
    }

    /// The new authenticator answers for nothing the old one was asked, and is locked by nothing.
    #[kani::proof]
    fn a_new_authenticator_starts_afresh() {
        let mut shell = start();
        let (issued, level, lock) = (seen().next, shell.level(), shell.prompt.is_lock_screen());
        shell.set_authenticator_in(Host);
        shell.check();
        assert!(shell.pending_id().is_none_or(|id| id >= issued));
        assert!(shell.prompt.lockout_until().is_none());
        assert!(shell.level() == level || shell.at_start());
        // The lock screen is up again, or went and said so.
        assert!(!lock || shell.prompt.is_lock_screen() || seen().lock_went || shell.faulted);
    }

    /// What asks for an unlock runs nothing and unlocks nothing; behind a lock screen it waits.
    #[kani::proof]
    fn asking_for_an_unlock_grants_nothing() {
        let mut shell = start();
        let (level, lock, before) = (
            shell.level(),
            shell.prompt.is_lock_screen(),
            shell.pending_id(),
        );
        let (gate, then): (Gate, Option<LaunchAction>) = (kani::any(), kani::any());
        shell.request_unlock(gate.clone(), then.clone());
        shell.check();
        assert!(shell.level() == level);
        if lock {
            assert!(shell.prompt.is_lock_screen() && shell.pending_id() == before);
            assert!(shell.after_lock == Some((gate, then)));
        }
    }

    /// What is typed goes to the authenticator under a request of its own, and never while a
    /// lockout it set is running.
    #[kani::proof]
    #[kani::stub(Shell::receive_timed_auth_response, Shell::answered)]
    fn a_credential_is_sent_once_and_not_under_a_lockout() {
        let mut shell = start();
        let now = shell.mono;
        seen().locked = shell.prompt.is_open()
            && shell
                .prompt
                .lockout_until()
                .is_some_and(|until| now < until);
        shell.submit_credential(Credential, &mut None);
        shell.check();
    }

    /// Overdue sessions end, an idle panel locks; nothing runs and no level rises.
    #[kani::proof]
    fn a_deadline_only_takes_away() {
        let mut shell = start();
        let (level, initial) = (shell.level(), shell.access.initial.level.0);
        let (now, lock) = (shell.mono, shell.prompt.is_lock_screen());
        shell.expire_access(now);
        shell.check();
        assert!(!lock || shell.prompt.is_lock_screen());
        assert!(shell.level() <= level || shell.level() == initial);
    }

    #[kani::proof]
    #[kani::stub(Shell::receive_timed_auth_response, Shell::answered)]
    fn a_tick_keeps_the_shell_consistent() {
        let mut shell = start();
        let lock = shell.prompt.is_lock_screen();
        shell.tick_access(kani::any(), kani::any(), &mut None);
        shell.check();
        assert!(!lock || shell.prompt.is_lock_screen());
    }

    /// Continue leaves a lock screen that offers it, as the starting subject, and nothing else.
    #[kani::proof]
    fn continue_leaves_only_a_lock_screen_that_offers_it() {
        let mut shell = start();
        let (level, before) = (shell.level(), shell.pending_id());
        let offered = shell.prompt.is_lock_screen() && shell.access.lock_screen_continue;
        if offered {
            seen().gated = true;
            seen().may_launch = shell.after_lock.as_ref().and_then(|(_, then)| then.clone());
        }
        shell.continue_from_lock(&mut None);
        shell.check();
        assert!(shell.level() == level);
        assert!(offered || shell.pending_id() == before);
        assert!(!offered || !shell.prompt.is_lock_screen());
    }

    /// Calling a check off runs nothing, unlocks nothing and retires it. A lock screen stays up,
    /// whatever the authenticator offers.
    #[kani::proof]
    fn cancelling_a_check_retires_it() {
        let mut shell = start();
        let (issued, level, lock) = (seen().next, shell.level(), shell.prompt.is_lock_screen());
        shell.cancel_challenge();
        shell.check();
        assert!(shell.level() == level);
        assert!(shell.pending_id().is_none_or(|id| id >= issued));
        assert!(!lock || shell.prompt.is_lock_screen() || shell.faulted);
    }

    /// A changed declaration takes the work that names it, and leaves the lock screen.
    #[kani::proof]
    fn a_changed_declaration_takes_its_work_with_it() {
        let mut shell = start();
        let (level, lock) = (shell.level(), shell.prompt.is_lock_screen());
        shell.cancel_authorization_for_decl("");
        shell.check();
        assert!(shell.level() == level);
        assert!(shell.prompt.is_lock_screen() == lock);
    }

    /// The rest of what changes this state: the integrator, the issuer, a drawn frame, time,
    /// and a fault.
    #[kani::proof]
    fn everything_else_keeps_the_shell_consistent() {
        let mut shell = start();
        let lock = shell.prompt.is_lock_screen();
        match kani::any::<u8>() {
            0 => {
                shell.access.set_subject_at(kani::any(), kani::any());
            }
            1 => shell.sync_session(&mut None),
            2 => {
                let drawn_at: Instant = kani::any();
                kani::assume(drawn_at <= shell.mono);
                shell.prompt.drawn(drawn_at);
            }
            3 => shell.advance_auth_time(kani::any()),
            4 => shell.quarantine(),
            5 => shell.access.record_activity(kani::any()),
            _ => {
                // Back and the prompt's own way out put away an unlock prompt.
                kani::assume(!shell.prompt.is_lock_screen());
                shell.cancel_prompt();
            }
        }
        shell.check();
        assert!(!lock || shell.prompt.is_lock_screen());
    }
}
