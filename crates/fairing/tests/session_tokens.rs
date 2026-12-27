//! Product-level split-capability, multi-permission and revocation witnesses.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Test failures retain the violated contract"
)]

use fairing::access::{
    AccessPolicy, AuthMethod, AuthOutcome, AuthRequestId, AuthResponse, Authenticator, Credential,
    Gate, SessionController, SessionEnd, SessionError, SessionGrant, SessionReadError,
    SessionToken, Subject,
};
use fairing::services::Waker;
use fairing::shell::Command;
use fairing::testing::Harness;
use fairing::{action, screen, LaunchAction, Level, Shell, ShellConfig};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Authority {
    request: Option<AuthRequestId>,
    response: Option<AuthResponse>,
    ended: Vec<fairing::access::SessionId>,
    reasons: Vec<SessionEnd>,
    methods: bool,
    panic_on_end: bool,
    cancels: usize,
    begins: usize,
}
struct Auth(Rc<RefCell<Authority>>);
impl Authenticator for Auth {
    fn methods(&self) -> Vec<AuthMethod> {
        if self.0.borrow().methods {
            vec![AuthMethod::External {
                label: "Reader".into(),
            }]
        } else {
            Vec::new()
        }
    }
    fn begin(&mut self, request: AuthRequestId, _: &Gate, _: Instant) {
        let mut state = self.0.borrow_mut();
        state.request = Some(request);
        state.begins += 1;
    }
    fn submit(&mut self, request: AuthRequestId, _: Credential, _: Instant) -> AuthOutcome {
        self.0.borrow_mut().request = Some(request);
        AuthOutcome::Pending
    }
    fn poll(&mut self, _: Instant) -> Option<AuthResponse> {
        self.0.borrow_mut().response.take()
    }
    fn cancel(&mut self) {
        self.0.borrow_mut().cancels += 1;
    }
    fn session_ended(&mut self, session: fairing::access::SessionId, _: Instant) {
        self.0.borrow_mut().ended.push(session);
        assert!(!self.0.borrow().panic_on_end, "end-session callback fault");
    }
    fn session_ended_because(
        &mut self,
        session: fairing::access::SessionId,
        reason: SessionEnd,
        now: Instant,
    ) {
        self.0.borrow_mut().reasons.push(reason);
        self.session_ended(session, now);
    }
}
/// An authenticator written before the reason existed: it implements only `session_ended`.
struct OldHook(Auth);
impl Authenticator for OldHook {
    fn methods(&self) -> Vec<AuthMethod> {
        self.0.methods()
    }
    fn begin(&mut self, request: AuthRequestId, gate: &Gate, now: Instant) {
        self.0.begin(request, gate, now);
    }
    fn submit(
        &mut self,
        request: AuthRequestId,
        credential: Credential,
        now: Instant,
    ) -> AuthOutcome {
        self.0.submit(request, credential, now)
    }
    fn poll(&mut self, now: Instant) -> Option<AuthResponse> {
        self.0.poll(now)
    }
    fn session_ended(&mut self, session: fairing::access::SessionId, now: Instant) {
        self.0.session_ended(session, now);
    }
}
fn subject(id: &str) -> Subject {
    Subject {
        id: Some(id.into()),
        level: Level(0),
        ..Subject::default()
    }
}
type SessionHarness = (Harness, Rc<RefCell<Authority>>, Rc<Cell<usize>>);

fn harness() -> fairing::Result<SessionHarness> {
    harness_with(Auth)
}

fn harness_with<A: Authenticator + 'static>(
    make: impl FnOnce(Rc<RefCell<Authority>>) -> A + 'static,
) -> fairing::Result<SessionHarness> {
    harness_in(true, make)
}

fn harness_in<A: Authenticator + 'static>(
    session_tokens: bool,
    make: impl FnOnce(Rc<RefCell<Authority>>) -> A + 'static,
) -> fairing::Result<SessionHarness> {
    let state = Rc::new(RefCell::new(Authority {
        methods: true,
        ..Authority::default()
    }));
    let auth = Rc::clone(&state);
    let count = Rc::new(Cell::new(0));
    let work = Rc::clone(&count);
    let h = Harness::from_builder(fairing::once(move |ctx: &fairing::egui::Context| {
        let mut config = ShellConfig::default();
        config.access.session_tokens = session_tokens;
        config.motion.reduce = true;
        let mut shell = Shell::builder(config)
            .authenticator(make(auth))
            .command_queue_capacity(2)
            .max_commands_per_update(2)
            .build(ctx)?;
        shell.add(action("operate", move |_| work.set(work.get() + 1)).gate("measurement.run"));
        shell.add(
            screen("report", |ui, _| {
                ui.label("PROTECTED REPORT");
            })
            .gate("results.view"),
        );
        Ok(shell)
    }))?;
    Ok((h, state, count))
}
fn issue(
    h: &Harness,
    name: &str,
    grants: Vec<SessionGrant>,
    expiry: Option<fairing::access::SessionDeadline>,
) -> (SessionController, SessionToken) {
    SessionController::issue(
        subject(name),
        grants,
        expiry,
        h.shell.session_time(),
        Waker::new(&h.ctx),
    )
    .unwrap()
}
fn login(h: &mut Harness, state: &Rc<RefCell<Authority>>, token: SessionToken) {
    h.shell.launch(LaunchAction::run("operate"));
    let request = state.borrow().request.expect("authentication challenge");
    state.borrow_mut().response = Some(request.respond(AuthOutcome::Session(token)));
    h.frame();
    assert!(
        h.shell.access().session_token().is_some(),
        "current session token was not installed"
    );
}

#[test]
fn controller_rejects_times_and_deadlines_from_a_different_clock() {
    use fairing::access::SessionClock;
    let now = Instant::now();
    let local = SessionClock::new().unwrap().sample(now);
    let foreign = SessionClock::new().unwrap().sample(now);
    let foreign_deadline = foreign.checked_add(Duration::from_secs(10)).unwrap();
    let ctx = egui::Context::default();
    let waker = Waker::new(&ctx);
    assert!(matches!(
        SessionController::issue(
            subject("a"),
            Vec::new(),
            Some(foreign_deadline),
            local,
            waker.clone()
        ),
        Err(SessionError::ClockMismatch)
    ));
    let (mut owner, token) = SessionController::issue(
        subject("a"),
        vec![SessionGrant::base("read")],
        None,
        local,
        waker,
    )
    .unwrap();
    assert_eq!(
        owner.replace_grants(Vec::new(), None, foreign),
        Err(SessionError::ClockMismatch)
    );
    assert_eq!(
        owner.replace_grants(
            vec![SessionGrant::temporary("read", foreign_deadline)],
            None,
            local
        ),
        Err(SessionError::ClockMismatch)
    );
    assert!(matches!(
        token.snapshot(foreign),
        Err(SessionReadError::ClockMismatch)
    ));
    assert!(token.snapshot(local).unwrap().allows(&Gate::from("read")));
}

#[test]
fn controller_revoke_and_disposal_invalidate_all_readers_without_resurrection() {
    let now = Instant::now();
    let clock = fairing::access::SessionClock::new().unwrap();
    let ctx = egui::Context::default();
    let (mut controller, token) = SessionController::issue(
        subject("a"),
        vec![SessionGrant::base("read")],
        None,
        clock.sample(now),
        Waker::new(&ctx),
    )
    .unwrap();
    let peer = token.clone();
    assert!(token
        .snapshot(clock.sample(now))
        .unwrap()
        .allows(&Gate::from("read")));
    controller.revoke();
    assert!(matches!(
        token.snapshot(clock.sample(now)),
        Err(SessionReadError::Revoked)
    ));
    assert!(matches!(
        peer.snapshot(clock.sample(now)),
        Err(SessionReadError::Revoked)
    ));
    assert_eq!(
        controller.replace_grants(vec![SessionGrant::base("read")], None, clock.sample(now)),
        Err(SessionError::Ended)
    );
    let (controller, token) = SessionController::issue(
        subject("b"),
        vec![SessionGrant::base("read")],
        None,
        clock.sample(now),
        Waker::new(&ctx),
    )
    .unwrap();
    drop(controller);
    assert!(
        matches!(
            token.snapshot(clock.sample(now)),
            Err(SessionReadError::Revoked)
        ),
        "controller disposal left authority alive"
    );
}

#[test]
fn independent_permissions_and_temporary_expiry_never_restore_removed_base_rights() {
    let now = Instant::now();
    let clock = fairing::access::SessionClock::new().unwrap();
    let ctx = egui::Context::default();
    let end = now + Duration::from_secs(10);
    let (mut controller, token) = SessionController::issue(
        subject("engineer-analyst"),
        vec![
            SessionGrant::base("configure"),
            SessionGrant::base("export"),
        ],
        None,
        clock.sample(now),
        Waker::new(&ctx),
    )
    .unwrap();
    let old = token.snapshot(clock.sample(now)).unwrap();
    controller
        .replace_grants(
            vec![SessionGrant::temporary(
                "configure",
                clock
                    .sample(now)
                    .checked_add(Duration::from_secs(10))
                    .unwrap(),
            )],
            None,
            clock.sample(now),
        )
        .unwrap();
    assert!(
        !old.allows(&Gate::from("export")),
        "old snapshot survived a new publication"
    );
    assert!(token
        .snapshot(clock.sample(now))
        .unwrap()
        .allows(&Gate::from("configure")));
    assert!(!token
        .snapshot(clock.sample(now))
        .unwrap()
        .allows(&Gate::from("export")));
    assert!(
        !token
            .snapshot(clock.sample(end))
            .unwrap()
            .allows(&Gate::from("configure")),
        "expired elevation restored old rights"
    );
}

#[test]
fn expired_sessions_cannot_be_renewed_and_invalid_publications_preserve_previous_rights() {
    let now = Instant::now();
    let clock = fairing::access::SessionClock::new().unwrap();
    let end = now + Duration::from_secs(2);
    let ctx = egui::Context::default();
    let (mut controller, token) = SessionController::issue(
        subject("a"),
        vec![SessionGrant::base("read")],
        clock.sample(now).checked_add(Duration::from_secs(2)),
        clock.sample(now),
        Waker::new(&ctx),
    )
    .unwrap();
    assert_eq!(
        controller.replace_grants(vec![SessionGrant::base("other")], None, clock.sample(now)),
        Err(SessionError::UnknownGate)
    );
    assert!(token
        .snapshot(clock.sample(now))
        .unwrap()
        .allows(&Gate::from("read")));
    assert!(matches!(
        token.snapshot(clock.sample(end)),
        Err(SessionReadError::Expired)
    ));
    assert_eq!(
        controller.replace_grants(vec![SessionGrant::base("read")], None, clock.sample(end)),
        Err(SessionError::Ended)
    );
    assert!(matches!(
        token.snapshot(clock.sample(end)),
        Err(SessionReadError::Revoked)
    ));
}

#[test]
fn token_mode_denies_legacy_bypasses_and_supports_one_level_multi_permission_sessions(
) -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    assert!(
        !h.shell.access().allows(&Gate::from("measurement.run")),
        "single-level bypass opened token mode"
    );
    h.shell.set_subject(subject("injected"));
    h.frame();
    assert!(!h.shell.access().allows(&Gate::from("measurement.run")));
    let (_controller, token) = issue(
        &h,
        "operator",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::base("results.view"),
        ],
        None,
    );
    login(&mut h, &state, token);
    assert_eq!(count.get(), 1);
    assert!(h.shell.access().allows(&Gate::from("results.view")));
    assert!(!h.shell.access().allows(&Gate::from("settings.credentials")));
    Ok(())
}

#[test]
fn issuer_revocation_preempts_a_full_command_queue_and_closes_protected_content(
) -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let (mut controller, token) = issue(
        &h,
        "a",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::base("results.view"),
        ],
        None,
    );
    login(&mut h, &state, token);
    h.shell.launch(LaunchAction::open("report"));
    h.frame();
    assert!(h.texts().iter().any(|(text, _)| text == "PROTECTED REPORT"));
    let handle = h.shell.handle();
    assert!(handle
        .try_send(Command::Launch(LaunchAction::run("operate")))
        .is_ok());
    assert!(handle
        .try_send(Command::Launch(LaunchAction::run("operate")))
        .is_ok());
    controller.revoke();
    h.frame();
    assert_eq!(count.get(), 1, "revoked authority executed queued work");
    assert!(
        h.shell.access().session_token().is_none(),
        "revoked session token was retained"
    );
    assert!(
        !h.texts().iter().any(|(text, _)| text == "PROTECTED REPORT"),
        "revoked authority exposed protected content"
    );
    assert_eq!(state.borrow().ended.as_slice(), &[controller.id()]);
    h.frame();
    assert_eq!(count.get(), 1);
    Ok(())
}

#[test]
fn same_level_permission_publication_revalidates_open_screens_without_login() -> fairing::Result<()>
{
    let (mut h, state, _) = harness()?;
    let (mut controller, token) = issue(
        &h,
        "a",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::base("results.view"),
        ],
        None,
    );
    login(&mut h, &state, token);
    h.shell.launch(LaunchAction::open("report"));
    h.frame();
    controller
        .replace_grants(
            vec![SessionGrant::base("measurement.run")],
            None,
            h.shell.session_time(),
        )
        .unwrap();
    h.frame();
    assert!(h.shell.access().session_token().is_some());
    assert!(!h.texts().iter().any(|(text, _)| text == "PROTECTED REPORT"));
    assert!(h.shell.access().allows(&Gate::from("measurement.run")));
    Ok(())
}

#[test]
fn revocation_is_observed_by_direct_calls_and_logic_without_a_prompt_or_frame(
) -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let (mut controller, token) = issue(&h, "a", vec![SessionGrant::base("measurement.run")], None);
    login(&mut h, &state, token);
    controller.revoke();
    h.shell.launch(LaunchAction::run("operate"));
    assert_eq!(count.get(), 1, "direct call bypassed revoked token");
    assert!(h.shell.access().session_token().is_none());
    let (new_controller, token) = issue(&h, "b", vec![SessionGrant::base("measurement.run")], None);
    let request = state.borrow().request.unwrap();
    state.borrow_mut().response = Some(request.respond(AuthOutcome::Session(token)));
    h.shell.logic(&h.ctx);
    assert!(h.shell.access().session_token().is_some());
    drop(new_controller);
    h.shell.logic(&h.ctx);
    assert!(h.shell.access().session_token().is_none());
    Ok(())
}

struct OnlyMeasurement;
impl AccessPolicy for OnlyMeasurement {
    fn allows(&self, _: &Subject, gate: &Gate) -> bool {
        gate.as_str() == "measurement.run"
    }
}
#[test]
fn custom_policy_cannot_add_unissued_rights_and_logout_drops_tokens_without_methods(
) -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let (mut controller, token) = issue(
        &h,
        "a",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::base("results.view"),
        ],
        None,
    );
    login(&mut h, &state, token);
    h.shell.set_policy(Box::new(OnlyMeasurement));
    h.frame();
    assert!(
        !h.shell.access().allows(&Gate::from("results.view")),
        "local policy failed to narrow token rights"
    );
    controller
        .replace_grants(Vec::new(), None, h.shell.session_time())
        .unwrap();
    h.frame();
    assert!(
        !h.shell.access().allows(&Gate::from("measurement.run")),
        "local policy added unissued rights"
    );
    state.borrow_mut().methods = false;
    h.shell.handle().logout();
    h.frame();
    assert!(h.shell.access().session_token().is_none());
    h.shell.launch(LaunchAction::run("operate"));
    assert_eq!(count.get(), 1);
    Ok(())
}

#[test]
fn stale_responses_cannot_replace_a_new_device_session_and_old_controllers_are_isolated(
) -> fairing::Result<()> {
    let (mut h, state, _) = harness()?;
    h.shell.launch(LaunchAction::run("operate"));
    let old_request = state.borrow().request.unwrap();
    let (mut old, old_token) = issue(&h, "old", vec![SessionGrant::base("measurement.run")], None);
    h.shell.back();
    h.shell.launch(LaunchAction::run("operate"));
    let current = state.borrow().request.unwrap();
    assert_ne!(old_request, current);
    state.borrow_mut().response = Some(old_request.respond(AuthOutcome::Session(old_token)));
    h.frame();
    assert!(
        h.shell.access().session_token().is_none(),
        "stale response installed authority"
    );
    let (_new, new_token) = issue(&h, "new", vec![SessionGrant::base("measurement.run")], None);
    let new_id = new_token.id();
    state.borrow_mut().response = Some(current.respond(AuthOutcome::Session(new_token)));
    h.frame();
    old.revoke();
    h.frame();
    assert_eq!(h.shell.access().session_token().unwrap().id(), new_id);
    assert_eq!(
        h.shell.access().session().subject.id.as_deref(),
        Some("new")
    );
    Ok(())
}

#[test]
fn routed_authentication_requires_a_current_challenge_and_never_accepts_unsolicited_tokens(
) -> fairing::Result<()> {
    let mut cfg = ShellConfig::default();
    cfg.access.session_tokens = true;
    cfg.access.mode = "routing".into();
    let mut h = Harness::new(cfg, fairing::Services::builder().build())?;
    let calls = Rc::new(Cell::new(0));
    let work = Rc::clone(&calls);
    h.shell
        .add(action("operate", move |_| work.set(work.get() + 1)).gate("measurement.run"));
    h.shell.launch(LaunchAction::run("operate"));
    let request = h
        .shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            fairing::ShellEvent::Access(fairing::access::AccessEvent::SessionRequested {
                request,
                ..
            }) => Some(request),
            _ => None,
        })
        .expect("routing did not issue a correlation challenge");
    let (_controller, token) = issue(
        &h,
        "routed",
        vec![SessionGrant::base("measurement.run")],
        None,
    );
    h.shell
        .accept_auth_response(request.respond(AuthOutcome::Session(token.clone())));
    assert_eq!(calls.get(), 1);
    assert!(h.shell.access().session_token().is_some());
    h.shell.launch(LaunchAction::Logout);
    h.shell
        .accept_auth_response(request.respond(AuthOutcome::Session(token)));
    assert!(
        h.shell.access().session_token().is_none(),
        "consumed challenge reinstalled a detached session"
    );
    Ok(())
}

#[test]
fn routed_lock_invalidates_pending_authentication_at_the_initial_subject() -> fairing::Result<()> {
    for idle in [false, true] {
        let mut cfg = ShellConfig::default();
        cfg.access.session_tokens = true;
        cfg.access.mode = "routing".into();
        cfg.access.idle_lock_secs = u64::from(idle);
        let mut h = Harness::new(cfg, fairing::Services::builder().build())?;
        let calls = Rc::new(Cell::new(0));
        let work = Rc::clone(&calls);
        h.shell
            .add(action("operate", move |_| work.set(work.get() + 1)).gate("measurement.run"));
        h.frame();
        let request_operation = |h: &mut Harness| {
            h.shell.launch(LaunchAction::run("operate"));
            h.shell
                .poll_events()
                .into_iter()
                .find_map(|event| match event {
                    fairing::ShellEvent::Access(
                        fairing::access::AccessEvent::SessionRequested { request, .. },
                    ) => Some(request),
                    _ => None,
                })
                .expect("routing must issue a request for the operation")
        };
        let before_lock = request_operation(&mut h);
        if idle {
            h.sleep(2.0);
            h.frame();
        } else {
            h.shell.launch(LaunchAction::Lock);
        }
        assert!(h
            .shell
            .poll_events()
            .into_iter()
            .any(|event| matches!(event, fairing::ShellEvent::LockRequested)));
        let (_controller, token) = issue(
            &h,
            "routed",
            vec![SessionGrant::base("measurement.run")],
            None,
        );
        h.shell
            .accept_auth_response(before_lock.respond(AuthOutcome::Session(token.clone())));
        assert!(
            h.shell.access().session_token().is_none(),
            "pre-lock response installed a session, idle={idle}"
        );
        assert_eq!(calls.get(), 0, "idle={idle}");

        let after_lock = request_operation(&mut h);
        assert_ne!(before_lock, after_lock);
        h.shell
            .accept_auth_response(after_lock.respond(AuthOutcome::Session(token)));
        assert!(h.shell.access().session_token().is_some(), "idle={idle}");
        assert_eq!(calls.get(), 1, "idle={idle}");
    }
    Ok(())
}

#[test]
fn relocking_after_prompt_methods_disappear_retires_the_old_lock_challenge() -> fairing::Result<()>
{
    let (mut h, state, _) = harness()?;
    h.shell.launch(LaunchAction::Lock);
    let before_lock = state.borrow().request.expect("lock challenge");
    assert!(h.shell.lock_screen_visible());
    h.shell.poll_events();

    state.borrow_mut().methods = false;
    h.shell.launch(LaunchAction::Lock);
    assert!(!h.shell.lock_screen_visible());
    assert!(h.shell.poll_events().into_iter().any(|event| matches!(
        event,
        fairing::ShellEvent::Access(fairing::access::AccessEvent::LockScreenToggled(false))
    )));

    state.borrow_mut().methods = true;
    h.shell.launch(LaunchAction::Lock);
    let after_lock = state.borrow().request.expect("new lock challenge");
    assert_ne!(before_lock, after_lock);
    let (_controller, token) = issue(&h, "lock", vec![], None);
    state.borrow_mut().response = Some(before_lock.respond(AuthOutcome::Session(token.clone())));
    h.frame();
    assert!(h.shell.lock_screen_visible());
    assert!(h.shell.access().session_token().is_none());
    state.borrow_mut().response = Some(after_lock.respond(AuthOutcome::Session(token)));
    h.frame();
    assert!(!h.shell.lock_screen_visible());
    assert!(h.shell.access().session_token().is_some());
    Ok(())
}

#[test]
fn a_logout_behind_the_lock_screen_leaves_it_up() -> fairing::Result<()> {
    for offers in [true, false] {
        let (mut h, state, _) = harness()?;
        h.shell.launch(LaunchAction::Lock);
        let before = state.borrow().request.expect("lock challenge");
        state.borrow_mut().methods = offers;
        h.shell.launch(LaunchAction::Logout);
        assert!(h.shell.lock_screen_visible(), "offers {offers}");
        assert_ne!(state.borrow().request, Some(before), "offers {offers}");
    }
    Ok(())
}

#[test]
fn a_prompt_that_replaces_a_routed_request_cancels_the_routed_wait() -> fairing::Result<()> {
    let (mut h, state, _) = harness()?;
    state.borrow_mut().methods = false;
    h.shell.launch(LaunchAction::run("operate"));
    let routed = h
        .shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            fairing::ShellEvent::Access(fairing::access::AccessEvent::SessionRequested {
                request,
                ..
            }) => Some(request),
            _ => None,
        })
        .expect("routed challenge");
    assert!(!h.shell.unlock_prompt_visible());
    let before = state.borrow().cancels;

    // The prompt opens for a different continuation while the routed wait is still pending.
    state.borrow_mut().methods = true;
    h.shell.launch(LaunchAction::open("report"));
    assert!(h.shell.unlock_prompt_visible());
    assert_ne!(state.borrow().request, Some(routed));
    // The routed request is retired as well: its answer no longer installs a session.
    let (_controller, token) = issue(
        &h,
        "late",
        vec![SessionGrant::base("measurement.run")],
        None,
    );
    h.shell
        .accept_auth_response(routed.respond(AuthOutcome::Session(token)));
    assert!(h.shell.access().session_token().is_none());
    assert_eq!(
        state.borrow().cancels,
        before + 1,
        "the authenticator was not told that the routed wait ended"
    );
    Ok(())
}

#[test]
fn a_new_integrator_subject_retires_a_routed_request() -> fairing::Result<()> {
    for change in [false, true] {
        let (mut h, state, count) = harness()?;
        state.borrow_mut().methods = false;
        h.shell.launch(LaunchAction::run("operate"));
        let routed =
            h.shell
                .poll_events()
                .into_iter()
                .find_map(|event| match event {
                    fairing::ShellEvent::Access(
                        fairing::access::AccessEvent::SessionRequested { request, .. },
                    ) => Some(request),
                    _ => None,
                })
                .expect("routed challenge");
        let before = state.borrow().cancels;
        if change {
            h.shell.handle().set_subject(subject("next"));
        }
        h.frame();
        let (_controller, token) = issue(
            &h,
            "previous",
            vec![SessionGrant::base("measurement.run")],
            None,
        );
        h.shell
            .accept_auth_response(routed.respond(AuthOutcome::Session(token)));
        // Without a change the routed answer completes its request: the positive control.
        assert_eq!(h.shell.access().session_token().is_some(), !change);
        assert_eq!(count.get(), usize::from(!change));
        assert_eq!(state.borrow().cancels, before + usize::from(change));
    }
    Ok(())
}

fn routed_request(h: &mut Harness) -> AuthRequestId {
    h.shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            fairing::ShellEvent::Access(fairing::access::AccessEvent::SessionRequested {
                request,
                ..
            }) => Some(request),
            _ => None,
        })
        .expect("routed challenge")
}

#[test]
fn a_lock_that_replaces_a_routed_request_cancels_the_routed_wait() -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    state.borrow_mut().methods = false;
    h.shell.launch(LaunchAction::run("operate"));
    let routed = routed_request(&mut h);
    let before = state.borrow().cancels;
    state.borrow_mut().methods = true;
    h.shell.launch(LaunchAction::Lock);
    assert!(h.shell.lock_screen_visible());
    assert_eq!(state.borrow().cancels, before + 1);
    let (_controller, token) = issue(
        &h,
        "late",
        vec![SessionGrant::base("measurement.run")],
        None,
    );
    h.shell
        .accept_auth_response(routed.respond(AuthOutcome::Session(token)));
    assert!(h.shell.access().session_token().is_none());
    assert_eq!(count.get(), 0);
    Ok(())
}

#[test]
fn a_new_integrator_subject_keeps_the_lock_screen_up() -> fairing::Result<()> {
    let (mut h, _state, _) = harness()?;
    h.shell.launch(LaunchAction::Lock);
    assert!(h.shell.lock_screen_visible());
    // In token mode the integrator's subject resets to the starting one: it unlocks nothing.
    h.shell.handle().set_subject(subject("next"));
    h.frame();
    assert!(
        h.shell.lock_screen_visible(),
        "a subject at the starting level dismissed the lock screen"
    );
    Ok(())
}

#[test]
fn a_revoked_session_retires_a_routed_request_and_cancels_nothing_else() -> fairing::Result<()> {
    for routed in [false, true] {
        let (mut h, state, count) = harness()?;
        let (mut controller, token) =
            issue(&h, "a", vec![SessionGrant::base("measurement.run")], None);
        login(&mut h, &state, token);
        let ran = count.get();
        let request = if routed {
            state.borrow_mut().methods = false;
            h.shell.launch(LaunchAction::open("report"));
            Some(routed_request(&mut h))
        } else {
            None
        };
        let before = state.borrow().cancels;
        controller.revoke();
        h.frame();
        assert!(h.shell.access().session_token().is_none());
        // A wait is told that it ended; with none under way the authenticator hears nothing.
        assert_eq!(state.borrow().cancels, before + usize::from(routed));
        if let Some(request) = request {
            let (_controller, token) =
                issue(&h, "late", vec![SessionGrant::base("results.view")], None);
            h.shell
                .accept_auth_response(request.respond(AuthOutcome::Session(token)));
            assert!(
                h.shell.access().session_token().is_none(),
                "a routed answer outlived the session it was asked under"
            );
        }
        assert_eq!(count.get(), ran);
    }
    Ok(())
}

#[test]
fn an_answer_whose_continuation_asks_again_issues_one_new_challenge() -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    h.shell.launch(LaunchAction::run("operate"));
    let first = state.borrow().request.expect("authentication challenge");
    assert_eq!(state.borrow().begins, 1);
    // The session installs but does not grant the continuation's gate: the prompt asks again.
    let (_controller, token) = issue(&h, "a", vec![SessionGrant::base("results.view")], None);
    state.borrow_mut().response = Some(first.respond(AuthOutcome::Session(token)));
    h.frame();
    assert!(h.shell.access().session_token().is_some());
    assert!(h.shell.unlock_prompt_visible());
    assert_eq!(count.get(), 0);
    assert_eq!(
        state.borrow().begins,
        2,
        "the continuation's challenge was replaced by another"
    );
    let second = state.borrow().request.expect("second challenge");
    assert_ne!(first, second);
    let (_controller, token) = issue(&h, "b", vec![SessionGrant::base("measurement.run")], None);
    state.borrow_mut().response = Some(second.respond(AuthOutcome::Session(token)));
    h.frame();
    assert_eq!(
        count.get(),
        1,
        "the continuation's own challenge did not complete it"
    );
    Ok(())
}

#[test]
fn one_command_revoking_its_session_prevents_the_next_command_in_the_same_update(
) -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let (controller, token) = issue(
        &h,
        "a",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::base("revoke"),
        ],
        None,
    );
    let controller = Rc::new(RefCell::new(controller));
    let captured = Rc::clone(&controller);
    h.shell
        .add(action("revoke", move |_| captured.borrow_mut().revoke()));
    login(&mut h, &state, token);
    let handle = h.shell.handle();
    assert!(handle
        .try_send(Command::Launch(LaunchAction::run("revoke")))
        .is_ok());
    assert!(handle
        .try_send(Command::Launch(LaunchAction::run("operate")))
        .is_ok());
    h.frame();
    assert_eq!(handle.queue_stats().outstanding, 0);
    assert_eq!(count.get(), 1, "a command following revocation executed");
    assert!(h.shell.access().session_token().is_none());
    Ok(())
}

#[test]
fn legacy_grants_and_off_mode_cannot_authorize_token_mode() -> fairing::Result<()> {
    let mut cfg = ShellConfig::default();
    cfg.access.session_tokens = true;
    cfg.access.mode = "off".into();
    assert!(fairing::access::Access::from_config(&cfg.access).is_err());
    let (mut h, state, count) = harness()?;
    h.shell.launch(LaunchAction::run("operate"));
    let request = state.borrow().request.unwrap();
    state.borrow_mut().response = Some(request.respond(AuthOutcome::Granted(subject("legacy"))));
    h.frame();
    assert!(h.shell.access().session_token().is_none());
    assert_eq!(count.get(), 0);
    Ok(())
}

#[test]
fn shell_expiry_and_temporary_permissions_use_the_current_update_clock() -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let now = h.shell.session_time();
    let (_controller, token) = issue(
        &h,
        "a",
        vec![
            SessionGrant::base("measurement.run"),
            SessionGrant::temporary(
                "results.view",
                now.checked_add(Duration::from_secs(1)).unwrap(),
            ),
        ],
        now.checked_add(Duration::from_secs(2)),
    );
    login(&mut h, &state, token);
    h.shell.launch(LaunchAction::open("report"));
    h.frame();
    h.run_for(1.1);
    assert!(h.shell.access().session_token().is_some());
    assert!(
        !h.shell.access().allows(&Gate::from("results.view")),
        "expired temporary gate remained allowed"
    );
    assert!(!h.texts().iter().any(|(text, _)| text == "PROTECTED REPORT"));
    h.run_for(1.1);
    assert!(
        h.shell.access().session_token().is_none(),
        "expired full session was retained"
    );
    h.shell.launch(LaunchAction::run("operate"));
    assert_eq!(count.get(), 1);
    Ok(())
}

struct CountingPolicy(Rc<Cell<usize>>);
impl AccessPolicy for CountingPolicy {
    fn allows(&self, _: &Subject, _: &Gate) -> bool {
        self.0.set(self.0.get() + 1);
        true
    }
}
#[test]
fn absent_or_faulted_authority_never_dispatches_policy_callbacks() -> fairing::Result<()> {
    let (mut h, _, _) = harness()?;
    let calls = Rc::new(Cell::new(0));
    h.shell
        .set_policy(Box::new(CountingPolicy(Rc::clone(&calls))));
    assert!(!h.shell.access().allows(&Gate::from("measurement.run")));
    assert_eq!(calls.get(), 0, "absent token dispatched a policy callback");
    h.shell.quarantine();
    assert!(!h.shell.access().allows(&Gate::from("measurement.run")));
    assert_eq!(
        calls.get(),
        0,
        "fault quarantine dispatched a policy callback"
    );
    Ok(())
}

#[test]
fn subject_replacement_invalidates_old_requests_even_if_session_notification_panics(
) -> fairing::Result<()> {
    let (mut h, state, _) = harness()?;
    let (_controller, token) = issue(&h, "old", vec![SessionGrant::base("measurement.run")], None);
    login(&mut h, &state, token);
    h.shell.add(action("extra", |_| {}).gate("extra"));
    h.shell.launch(LaunchAction::run("extra"));
    let old = state.borrow().request.unwrap();
    let (_late, token) = issue(
        &h,
        "late",
        vec![SessionGrant::base("measurement.run")],
        None,
    );
    state.borrow_mut().panic_on_end = true;
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        h.shell.set_subject(subject("replacement"))
    }));
    assert!(failed.is_err());
    state.borrow_mut().panic_on_end = false;
    h.shell
        .accept_auth_response(old.respond(AuthOutcome::Session(token)));
    assert!(
        h.shell.access().session_token().is_none(),
        "callback panic preserved an old authentication request"
    );
    Ok(())
}

struct RevokingPolicy(Rc<RefCell<SessionController>>);
impl AccessPolicy for RevokingPolicy {
    fn allows(&self, _: &Subject, _: &Gate) -> bool {
        self.0.borrow_mut().revoke();
        true
    }
}
#[test]
fn policy_callback_revocation_is_rechecked_before_a_protected_effect() -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    let (controller, token) = issue(&h, "a", vec![SessionGrant::base("measurement.run")], None);
    login(&mut h, &state, token);
    h.shell
        .set_policy(Box::new(RevokingPolicy(Rc::new(RefCell::new(controller)))));
    h.shell.launch(LaunchAction::run("operate"));
    assert_eq!(
        count.get(),
        1,
        "policy callback revocation admitted a stale protected effect"
    );
    Ok(())
}

type End = fn(&mut Harness, &mut SessionController);

#[test]
fn the_end_hook_names_why_the_session_was_detached() -> fairing::Result<()> {
    let grants = || vec![SessionGrant::base("measurement.run")];
    let cases: [(&str, End, SessionEnd); 3] = [
        (
            "lock",
            |h, _| h.shell.launch(LaunchAction::Lock),
            SessionEnd::Lock,
        ),
        (
            "logout",
            |h, _| h.shell.launch(LaunchAction::Logout),
            SessionEnd::Logout,
        ),
        ("revoke", |_, c| c.revoke(), SessionEnd::Expired),
    ];
    for (name, end, want) in cases {
        let (mut h, state, _) = harness()?;
        let (mut controller, token) = issue(&h, "operator", grants(), None);
        login(&mut h, &state, token);
        end(&mut h, &mut controller);
        h.frame();
        assert_eq!(state.borrow().reasons.as_slice(), &[want], "{name}");
        assert_eq!(
            state.borrow().ended.as_slice(),
            &[controller.id()],
            "{name}: the old hook still runs"
        );
    }
    // The trait's default reason hook still reaches an authenticator with only the old hook.
    let (mut h, state, _) = harness_with(|state| OldHook(Auth(state)))?;
    let (controller, token) = issue(&h, "operator", grants(), None);
    login(&mut h, &state, token);
    h.shell.launch(LaunchAction::Logout);
    h.frame();
    assert_eq!(
        state.borrow().ended.as_slice(),
        &[controller.id()],
        "the default reason hook did not forward"
    );
    assert_eq!(state.borrow().reasons.as_slice(), &[] as &[SessionEnd]);
    Ok(())
}

#[test]
fn logout_cancels_a_pending_session_request() -> fairing::Result<()> {
    let (mut h, state, count) = harness()?;
    h.frame();
    h.shell.launch(LaunchAction::run("operate"));
    h.frame();
    let request = state.borrow().request.expect("authentication challenge");
    h.shell.handle().logout();
    h.frame();
    let (_owner, token) = issue(
        &h,
        "late",
        vec![SessionGrant::base("measurement.run")],
        None,
    );
    state.borrow_mut().response = Some(request.respond(AuthOutcome::Session(token)));
    h.frames(2);
    assert!(
        h.shell.access().session_token().is_none(),
        "a reply to a request made before logout installed a session"
    );
    assert_eq!(count.get(), 0, "the action deferred before logout ran");
    Ok(())
}

#[test]
fn replacing_the_authenticator_ends_the_session_and_its_requests() -> fairing::Result<()> {
    let grants = || vec![SessionGrant::base("measurement.run")];
    // An installed token session ends with the authenticator that issued it.
    let (mut h, state, count) = harness()?;
    let (controller, token) = issue(&h, "operator", grants(), None);
    login(&mut h, &state, token);
    let ran = count.get();
    let next = Rc::new(RefCell::new(Authority {
        methods: true,
        ..Authority::default()
    }));
    h.shell.set_authenticator(Auth(Rc::clone(&next)));
    h.frame();
    assert!(
        h.shell.access().session_token().is_none(),
        "the session survived"
    );
    assert_eq!(
        state.borrow().reasons.as_slice(),
        &[SessionEnd::AuthenticatorChanged]
    );
    assert_eq!(state.borrow().ended.as_slice(), &[controller.id()]);
    h.shell.launch(LaunchAction::run("operate"));
    h.frames(2);
    assert_eq!(count.get(), ran, "the old session's right ran the action");

    // A request the old authenticator was answering is not completed through the new one, even
    // when the new one offers no prompt and answers from the same backend.
    let (mut h, state, count) = harness()?;
    h.frame();
    h.shell.launch(LaunchAction::run("operate"));
    h.frame();
    let request = state.borrow().request.expect("authentication challenge");
    state.borrow_mut().methods = false;
    h.shell.set_authenticator(Auth(Rc::clone(&state)));
    h.frame();
    let (_owner, token) = issue(&h, "late", grants(), None);
    state.borrow_mut().response = Some(request.respond(AuthOutcome::Session(token)));
    h.frames(2);
    assert!(
        h.shell.access().session_token().is_none(),
        "a request made to the old authenticator installed a session"
    );
    assert_eq!(
        count.get(),
        0,
        "the action deferred behind the old request ran"
    );

    // A routed request is answered by the host; one issued under the old authenticator is void.
    let mut cfg = ShellConfig::default();
    cfg.access.session_tokens = true;
    cfg.access.mode = "routing".into();
    let mut h = Harness::new(cfg, fairing::Services::builder().build())?;
    let calls = Rc::new(Cell::new(0));
    let work = Rc::clone(&calls);
    h.shell
        .add(action("operate", move |_| work.set(work.get() + 1)).gate("measurement.run"));
    h.frame();
    h.shell.launch(LaunchAction::run("operate"));
    let request = h
        .shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            fairing::ShellEvent::Access(fairing::access::AccessEvent::SessionRequested {
                request,
                ..
            }) => Some(request),
            _ => None,
        })
        .expect("routing must issue a request for the operation");
    h.shell
        .set_authenticator(Auth(Rc::new(RefCell::new(Authority::default()))));
    h.frame();
    let (_owner, token) = issue(&h, "late", grants(), None);
    h.shell
        .accept_auth_response(request.respond(AuthOutcome::Session(token)));
    h.frames(2);
    assert!(
        h.shell.access().session_token().is_none(),
        "a request issued before the replacement installed a session"
    );
    assert_eq!(calls.get(), 0, "the action behind the old request ran");
    Ok(())
}

/// The repaint delay egui reports after one idle frame run by hand: how long a host
/// runner would wait before the next update.
fn idle_delay(h: &mut Harness) -> Duration {
    let input = fairing::egui::RawInput {
        screen_rect: Some(h.screen_rect()),
        time: Some(h.time()),
        predicted_dt: fairing::testing::FRAME_DT_F32,
        ..Default::default()
    };
    let ctx = h.ctx.clone();
    let shell = &mut h.shell;
    let out = ctx.run_ui(input, |ui| shell.frame(ui));
    h.sleep(fairing::testing::FRAME_DT);
    let delay = out
        .viewport_output
        .get(&fairing::egui::ViewportId::ROOT)
        .map_or(Duration::MAX, |v| v.repaint_delay);
    out.drop_without_applying_deltas();
    delay
}

/// An idle shell asks its host for an update by the time a session or one of its
/// grants expires, so a screen nobody touches does not stay open past its permission.
#[test]
fn an_idle_shell_wakes_by_the_next_session_or_grant_expiry() -> fairing::Result<()> {
    for (grant, session, expected) in [(20, 60, 20), (60, 30, 30)] {
        let (mut h, state, _) = harness()?;
        let now = h.shell.session_time();
        let (_controller, token) = issue(
            &h,
            "a",
            vec![
                SessionGrant::base("measurement.run"),
                SessionGrant::temporary(
                    "results.view",
                    now.checked_add(Duration::from_secs(grant)).unwrap(),
                ),
            ],
            now.checked_add(Duration::from_secs(session)),
        );
        login(&mut h, &state, token);
        h.shell.launch(LaunchAction::open("report"));
        h.frames(3);
        let mut delay = Duration::MAX;
        for _ in 0..4 {
            delay = idle_delay(&mut h);
        }
        assert!(
            delay <= Duration::from_secs(expected),
            "an idle shell waits {delay:?} past an expiry {expected}s away"
        );
        assert!(
            delay >= Duration::from_secs(expected - 2),
            "precondition: nothing else wakes the shell sooner ({delay:?})"
        );
    }
    Ok(())
}
