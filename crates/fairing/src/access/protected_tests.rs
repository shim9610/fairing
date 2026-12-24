#![allow(
    clippy::panic,
    reason = "Security regressions inject callback unwinds and forbid denied invocation"
)]
use super::*;
use crate::access::{Access, SessionController, SessionGrant, Subject};
use crate::config::AccessConfig;
use crate::screen::cx::fixture::{pane, Fixture};
use crate::screen::{BackAction, Lifecycle, Screen, ScreenValue};
use crate::services::Waker;
use crate::workspace::InstanceId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Debug, PartialEq, Eq)]
struct AppPermissionDomain;
type AppPermission = crate::access::PermissionKey<AppPermissionDomain>;
const VIEW: AppPermission = AppPermission::new("results.view");
const EDIT: AppPermission = AppPermission::new("device.configure");

fn fixture() -> crate::Result<(Fixture, SessionController)> {
    let mut fixture = Fixture::new()?;
    let mut access = Access::from_config(&AccessConfig {
        session_tokens: true,
        ..AccessConfig::default()
    })?;
    let (controller, token) = SessionController::issue(
        Subject::default(),
        vec![
            SessionGrant::base_for(VIEW),
            SessionGrant::inactive_for(EDIT),
        ],
        None,
        crate::access::SessionClock::TEST.sample(fixture.now),
        Waker::new(&egui::Context::default()),
    )
    .map_err(|error| crate::Error::Config(error.to_string()))?;
    assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(fixture.now)));
    fixture.set_access(access);
    Ok((fixture, controller))
}

#[test]
fn protected_scope_uses_current_context_and_never_caches_admission() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let calls = Cell::new(0);
    let mut view = Protected::new(VIEW, |_: &mut Cx<'_>| {
        calls.set(calls.get() + 1);
        41
    });
    let mut edit = Protected::new(EDIT, |_: &mut Cx<'_>| {
        calls.set(calls.get() + 100);
        42
    });
    {
        let mut parts = fixture.parts();
        let mut cx = parts.cx(pane(InstanceId::NONE), None);
        assert_eq!(view.run(&mut cx), Some(41));
        assert_eq!(edit.run(&mut cx), None);
        owner
            .replace_grants(
                vec![SessionGrant::base_for(EDIT)],
                None,
                crate::access::SessionClock::TEST.sample(cx.now),
            )
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        assert_eq!(
            view.run(&mut cx),
            None,
            "typed scope retained an obsolete permission"
        );
        assert_eq!(edit.run(&mut cx), Some(42));
        owner.revoke();
        assert_eq!(
            edit.run(&mut cx),
            None,
            "revoked typed scope invoked its callback"
        );
    }
    assert_eq!(calls.get(), 101);
    // Even a legacy context that allows every gate cannot admit a typed callback.
    let mut legacy = Fixture::new()?;
    let mut parts = legacy.parts();
    assert_eq!(view.run(&mut parts.cx(pane(InstanceId::NONE), None)), None);
    assert_eq!(calls.get(), 101);
    Ok(())
}

struct Recorder(Rc<Cell<usize>>);
impl Screen for Recorder {
    fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
        self.0.set(self.0.get() + 1);
    }
    fn on_back(&mut self, _: &mut Cx<'_>) -> BackAction {
        self.0.set(self.0.get() + 10);
        BackAction::Consumed
    }
    fn on_lifecycle(&mut self, _: Lifecycle, _: &mut Cx<'_>) {
        self.0.set(self.0.get() + 100);
    }
    fn on_result(&mut self, _: &str, _: ScreenValue, _: &mut Cx<'_>) {
        self.0.set(self.0.get() + 1000);
    }
}

#[test]
fn every_screen_hook_is_guarded_even_when_called_without_shell_navigation() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let calls = Rc::new(Cell::new(0));
    let element = Protected::new(
        VIEW,
        crate::screen::screen_of("report", Recorder(Rc::clone(&calls)))
            .gate("wrong")
            .visibility(Visibility::Locked),
    );
    let Decl::Screen(decl) = element.into_decl() else {
        return Err(crate::Error::Config("not a screen".into()));
    };
    assert_eq!(decl.gate_name().as_str(), VIEW.gate().as_str());
    assert_eq!(decl.visibility, Visibility::Hidden);
    let mut screen = decl
        .into_resident()
        .ok_or_else(|| crate::Error::Config("not resident".into()))?;
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    assert_eq!(screen.on_back(&mut cx), BackAction::Consumed);
    screen.on_lifecycle(Lifecycle::Created, &mut cx);
    screen.on_result("child", ScreenValue::None, &mut cx);
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        screen.ui(ui, &mut cx);
        assert_eq!(calls.get(), 1111);
        owner.revoke();
        screen.ui(ui, &mut cx);
        assert_eq!(screen.on_back(&mut cx), BackAction::Pop);
        screen.on_lifecycle(Lifecycle::Destroyed, &mut cx);
        screen.on_result("child", ScreenValue::None, &mut cx);
        assert_eq!(calls.get(), 1111, "revoked screen hook invoked user code");
    })
    .drop_without_applying_deltas();
    Ok(())
}

#[test]
fn denied_render_scope_emits_no_user_shapes_or_backend_effects() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let ctx = egui::Context::default();
    let calls = Cell::new(0);
    let marker = egui::Color32::from_rgb(21, 43, 65);
    let mut element = Protected::new(VIEW, |ui: &mut egui::Ui, _: &mut Cx<'_>| {
        calls.set(calls.get() + 1);
        ui.painter().rect_filled(ui.max_rect(), 0.0, marker);
    });
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let mut observed = 0;
    ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(element.render(ui, &mut cx).is_some());
        observed = calls.get();
        owner.revoke();
    })
    .drop_without_applying_deltas();
    assert!(observed > 0);
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(element.render(ui, &mut cx).is_none());
    });
    assert_eq!(calls.get(), observed, "denied renderer executed user code");
    assert!(
        !output.shapes.iter().any(
            |shape| matches!(&shape.shape, egui::epaint::Shape::Rect(rect) if rect.fill == marker)
        ),
        "denied renderer exposed a protected shape"
    );
    output.drop_without_applying_deltas();
    Ok(())
}

#[test]
fn factory_is_guarded_and_revocation_during_construction_blocks_all_hooks() -> crate::Result<()> {
    let (mut fixture, owner) = fixture()?;
    let owner = Rc::new(RefCell::new(owner));
    let constructors = Rc::new(Cell::new(0));
    let calls = Rc::new(Cell::new(0));
    let (issuer, built, hooks) = (
        Rc::clone(&owner),
        Rc::clone(&constructors),
        Rc::clone(&calls),
    );
    let decl = crate::screen::screen_with(
        "factory",
        crate::once(move |()| {
            built.set(built.get() + 1);
            issuer.borrow_mut().revoke();
            Recorder(Rc::clone(&hooks))
        }),
    );
    let Decl::Screen(mut decl) = Protected::new(VIEW, decl).into_decl() else {
        return Err(crate::Error::Config("not screen".into()));
    };
    let crate::workspace::InstanceScreen::Owned(mut screen) = decl.spawn() else {
        return Err(crate::Error::Config("not factory".into()));
    };
    assert_eq!(constructors.get(), 0);
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    screen.on_lifecycle(Lifecycle::Created, &mut cx);
    assert_eq!(constructors.get(), 1);
    assert_eq!(
        calls.get(),
        0,
        "factory revocation admitted a screen callback"
    );
    screen.on_lifecycle(Lifecycle::Destroyed, &mut cx);
    assert_eq!(constructors.get(), 1);
    assert_eq!(calls.get(), 0);
    Ok(())
}

#[test]
fn erased_action_and_chrome_callbacks_keep_their_typed_binding() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let calls = Rc::new(Cell::new(0));
    let c = Rc::clone(&calls);
    let Decl::Action(mut action) =
        Protected::new(VIEW, crate::action("op", move |_| c.set(c.get() + 1))).into_decl()
    else {
        return Err(crate::Error::Config("not action".into()));
    };
    let c = Rc::clone(&calls);
    let Decl::StatusItem(mut status) = Protected::new(
        VIEW,
        crate::status_item("status", crate::chrome::Slot::Right, move |_, _| {
            c.set(c.get() + 10);
        }),
    )
    .into_decl() else {
        return Err(crate::Error::Config("not status".into()));
    };
    let c = Rc::clone(&calls);
    let Decl::NavItem(mut nav) = Protected::new(
        VIEW,
        crate::nav_item("nav", move |_, _| c.set(c.get() + 100)),
    )
    .into_decl() else {
        return Err(crate::Error::Config("not nav".into()));
    };
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        action.run(&mut cx);
        status.ui.paint(ui, &mut cx);
        nav.ui.paint(ui, &mut cx);
    })
    .drop_without_applying_deltas();
    let before = calls.get();
    assert!(before >= 111);
    owner.revoke();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        action.run(&mut cx);
        status.ui.paint(ui, &mut cx);
        nav.ui.paint(ui, &mut cx);
    })
    .drop_without_applying_deltas();
    assert_eq!(calls.get(), before, "erased callback lost its typed guard");
    Ok(())
}

#[test]
fn protected_shell_requires_token_mode_and_dispatches_only_current_grants() -> crate::Result<()> {
    let ctx = egui::Context::default();
    assert!(crate::Shell::builder(crate::ShellConfig::default())
        .build_protected(&ctx)
        .is_err());
    let mut config = crate::ShellConfig::default();
    config.access.session_tokens = true;
    let mut shell = crate::Shell::builder(config).build_protected(&ctx)?;
    let calls = Rc::new(Cell::new(0));
    let c = Rc::clone(&calls);
    shell.add(Protected::new(
        VIEW,
        crate::action("run", move |_| c.set(c.get() + 1)).gate("wrong"),
    ));
    shell.launch(crate::LaunchAction::run("run"));
    assert_eq!(calls.get(), 0);
    let request = shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            crate::ShellEvent::Access(crate::access::AccessEvent::SessionRequested {
                request,
                ..
            }) => Some(request),
            _ => None,
        })
        .ok_or_else(|| crate::Error::Config("no session challenge".into()))?;
    let now = shell.session_time();
    let (mut owner, token) = SessionController::issue(
        Subject::default(),
        vec![SessionGrant::base_for(VIEW)],
        None,
        now,
        Waker::new(&ctx),
    )
    .map_err(|error| crate::Error::Config(error.to_string()))?;
    shell.accept_auth_response(request.respond(crate::access::AuthOutcome::Session(token)));
    assert_eq!(calls.get(), 1);
    owner.revoke();
    shell.launch(crate::LaunchAction::run("run"));
    assert_eq!(calls.get(), 1);
    Ok(())
}

#[cfg(feature = "overlay")]
#[test]
fn tile_panel_keeps_its_guard_after_declaration_erasure() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let calls = Rc::new(Cell::new(0));
    let c = Rc::clone(&calls);
    let panel = crate::tile_panel("panel", 100.0, move |_, _| c.set(c.get() + 1)).gate("wrong");
    let Decl::Tile(panel) = Protected::new(VIEW, panel).into_decl() else {
        return Err(crate::Error::Config("not a tile".into()));
    };
    assert_eq!(panel.gate_name().as_str(), VIEW.gate().as_str());
    let ctx = egui::Context::default();
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        panel.draw_panel(ui, &mut cx);
    })
    .drop_without_applying_deltas();
    let before = calls.get();
    assert!(before > 0);
    owner.revoke();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        panel.draw_panel(ui, &mut cx);
    })
    .drop_without_applying_deltas();
    assert_eq!(calls.get(), before, "revoked panel invoked user code");
    Ok(())
}

#[test]
fn admitted_callbacks_cannot_install_persistent_icon_or_widget_callbacks() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let calls = Rc::new(Cell::new(0usize));
    let widget_calls = Rc::clone(&calls);
    let icon_calls = Rc::clone(&calls);
    let ctx = egui::Context::default();
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let binding = PermissionBinding::new(VIEW);
    let id = binding
        .bind_once(|cx| {
            if let Some(painters) = cx.widgets().painters {
                *painters = crate::widgets::WidgetPainters::new().button(move |_, _| {
                    widget_calls.set(widget_calls.get() + 100);
                });
            }
            cx.icons
                .register_painter(crate::once(Box::new(move |_, _, (_, _)| {
                    icon_calls.set(icon_calls.get() + 1);
                })))
        })
        .execute(&mut cx)
        .ok_or_else(|| crate::Error::Config("not admitted".into()))?;
    owner.revoke();
    assert!(binding
        .bind_once(|_| panic!("revoked callback"))
        .execute(&mut cx)
        .is_none());
    ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(
            !cx.icons.paint(
                ui.painter(),
                ui.max_rect(),
                &crate::icons::IconRef::Custom(id),
                &crate::icons::IconStyle::sized(20.0),
                cx.theme,
                crate::SHELL_UI
            ),
            "callback escaped its admission scope"
        );
        crate::widgets::show(
            crate::widgets::BigButton::new("probe"),
            ui,
            &mut cx.widgets(),
        );
    })
    .drop_without_applying_deltas();
    assert_eq!(calls.get(), 0);
    Ok(())
}

#[test]
fn panicking_admitted_callback_cannot_leave_painters_in_the_shell() -> crate::Result<()> {
    let binding = PermissionBinding::new(VIEW);
    let (mut fixture, owner) = fixture()?;
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let id = Rc::new(Cell::new(None));
    let written = Rc::clone(&id);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        binding
            .bind_once(|cx| {
                written.set(Some(cx.icons.register_painter(crate::once(Box::new(
                    |_, _, (_, _)| panic!("escaped"),
                )))));
                panic!("user callback failed");
            })
            .execute(&mut cx);
    }));
    assert!(panic.is_err());
    let ctx = egui::Context::default();
    let id = id
        .get()
        .ok_or_else(|| crate::Error::Config("callback not admitted".into()))?;
    ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(!cx.icons.paint(
            ui.painter(),
            ui.max_rect(),
            &crate::icons::IconRef::Custom(id),
            &crate::icons::IconStyle::sized(20.0),
            cx.theme,
            crate::SHELL_UI
        ));
    })
    .drop_without_applying_deltas();
    drop(owner);
    Ok(())
}

#[test]
fn authorized_once_binds_the_exact_action_and_checks_at_execution() -> crate::Result<()> {
    use crate::access::{AdmittedOnce, OnceAction};
    struct Probe<'a>(&'a Cell<u8>, u8);
    impl OnceAction for Probe<'_> {
        type Output = u8;
        fn perform(call: AdmittedOnce<'_, '_, Self>) -> u8 {
            let (probe, cx) = call.into_parts();
            assert!(cx.authority_path().is_some());
            probe.0.set(probe.0.get() + 1);
            probe.1
        }
    }
    let (mut fixture, mut owner) = fixture()?;
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let calls = Cell::new(0);
    let view = PermissionBinding::new(VIEW);
    let edit = PermissionBinding::new(EDIT);
    let old = view.bind_action(Probe(&calls, 17));
    let future = edit.bind_action(Probe(&calls, 42));
    assert_eq!(edit.bind_action(Probe(&calls, 5)).execute(&mut cx), None);
    assert_eq!(view.bind_action(Probe(&calls, 3)).execute(&mut cx), Some(3));
    owner
        .replace_grants(
            vec![SessionGrant::base_for(EDIT)],
            None,
            crate::access::SessionClock::TEST.sample(cx.now),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
    assert_eq!(old.execute(&mut cx), None);
    assert_eq!(future.execute(&mut cx), Some(42));
    let pending = edit.bind_action(Probe(&calls, 9));
    owner.revoke();
    assert_eq!(pending.execute(&mut cx), None);
    assert_eq!(calls.get(), 2);
    Ok(())
}

#[test]
fn once_revocation_blocks_configuration_and_scoped_calls() -> crate::Result<()> {
    let (mut fixture, mut owner) = fixture()?;
    let mut parts = fixture.parts();
    let mut cx = parts.cx(pane(InstanceId::NONE), None);
    let entered = Cell::new(false);
    let live = PermissionBinding::new(VIEW);
    let result = live
        .bind_once(|cx| {
            let security = cx.security();
            let pending = crate::once(|_: &mut AccessConfig| entered.set(true));
            owner.revoke();
            assert!(AccessConfig::default()
                .configure(security, pending)
                .is_none());
            assert!(
                fairing_widgets::kernel::scoped(crate::once(|()| entered.set(true)), ()).is_none()
            );
        })
        .execute(&mut cx);
    assert_eq!(result, Some(()));
    assert!(!entered.get());
    Ok(())
}

#[test]
fn denied_dispatch_does_not_mint_an_execution_token() {
    assert_eq!(
        crate::access::protected_dispatch::invoke(false, || 42),
        None
    );
}

/// Each kernel scope checks only its own path node; the kernel asks every live
/// scope on each call. A policy that withdraws an outer gate, or the inner gate,
/// on the same session revision must still deny protected calls made inside the
/// innermost callback.
#[test]
fn a_withdrawn_gate_at_any_depth_denies_calls_inside_the_nested_callback() -> crate::Result<()> {
    struct Withdrawn(Rc<Cell<Option<&'static str>>>);
    impl crate::access::AccessPolicy for Withdrawn {
        fn allows(&self, _: &Subject, gate: &crate::access::Gate) -> bool {
            self.0.get() != Some(gate.as_str())
        }
    }
    const OUTER: AppPermission = AppPermission::new("results.outer");
    const INNER: AppPermission = AppPermission::new("results.inner");
    for (withdrawn, label) in [
        (None, "nothing"),
        (Some("results.outer"), "the outer gate"),
        (Some("results.inner"), "the inner gate"),
    ] {
        let mut fixture = Fixture::new()?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..AccessConfig::default()
        })?;
        let now = crate::access::SessionClock::TEST.sample(fixture.now);
        let (_owner, token) = SessionController::issue(
            Subject::default(),
            vec![SessionGrant::base_for(OUTER), SessionGrant::base_for(INNER)],
            None,
            now,
            Waker::new(&egui::Context::default()),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
        assert!(access.install_session(token, now));
        let policy = Rc::new(Cell::new(None));
        access.set_policy(Box::new(Withdrawn(Rc::clone(&policy))));
        fixture.set_access(access);
        let mut parts = fixture.parts();
        let mut cx = parts.cx(pane(InstanceId::NONE), None);
        let (before, after) = (Cell::new(false), Cell::new(false));
        let stamp = Cell::new(None);
        let entered = PermissionBinding::new(OUTER)
            .bind_once(|cx| {
                PermissionBinding::new(INNER)
                    .bind_once(|cx| {
                        let probe = |seen: &Cell<bool>| {
                            fairing_widgets::kernel::scoped(crate::once(|()| seen.set(true)), ())
                        };
                        assert!(probe(&before).is_some(), "both gates were granted");
                        stamp.set(cx.authority_stamp());
                        policy.set(withdrawn);
                        assert_eq!(cx.authority_stamp(), stamp.get(), "the revision moved");
                        assert_eq!(probe(&after).is_some(), withdrawn.is_none());
                    })
                    .execute(cx)
            })
            .execute(&mut cx);
        assert_eq!(entered, Some(Some(())));
        assert!(before.get());
        assert_eq!(
            after.get(),
            withdrawn.is_none(),
            "a call ran after withdrawing {label}"
        );
    }
    Ok(())
}

/// A power request is queued only when the power gate and the operation's own
/// authority both hold when it is asked; the shell checks again when it drains.
#[test]
fn a_power_request_needs_its_gate_and_live_authority_when_asked() -> crate::Result<()> {
    use crate::screen::cx::CxRequest;
    use crate::services::PowerRequest;
    let power = crate::settings::keys::POWER_REQUEST;
    for (grant_power, mediated, queued) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut fixture = Fixture::new()?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..AccessConfig::default()
        })?;
        if mediated {
            access.require_mediation();
        }
        let now = crate::access::SessionClock::TEST.sample(fixture.now);
        let grants = if grant_power {
            vec![SessionGrant::base(power)]
        } else {
            vec![SessionGrant::inactive(power)]
        };
        let (_owner, token) = SessionController::issue(
            Subject::default(),
            grants,
            None,
            now,
            Waker::new(&egui::Context::default()),
        )
        .map_err(|error| crate::Error::Config(error.to_string()))?;
        assert!(access.install_session(token, now));
        fixture.set_access(access);
        {
            let mut parts = fixture.parts();
            parts
                .cx(pane(InstanceId::NONE), None)
                .request_power(PowerRequest::Reboot);
        }
        let asked = fixture
            .requests
            .iter()
            .any(|request| matches!(request, CxRequest::Power(_)));
        assert_eq!(
            asked, queued,
            "power granted: {grant_power}, mediation required: {mediated}"
        );
        // A request asked with authority carries it to the drain and is released there.
        for request in std::mem::take(&mut fixture.requests) {
            if let CxRequest::Power(request) = request {
                let released = request
                    .redeem(fixture.access())
                    .map(|admitted| admitted.into_parts().0);
                assert_eq!(
                    released,
                    Some(PowerRequest::Reboot),
                    "an authorized request was dropped"
                );
            }
        }
    }
    Ok(())
}
