//! External implementations use their enum values; Fairing dispatches their UI.
#![allow(
    clippy::unwrap_used,
    reason = "Integration failures retain the violated public contract"
)]
use fairing::access::{
    AccessEvent, AuthOutcome, PermissionBound, Protected, SessionController, SessionGrant, Subject,
};
use fairing::elements::{Element, ElementTree};
use fairing::{egui, Cx, LaunchAction, ProtectedShell, Shell, ShellConfig, ShellEvent};
use std::{cell::Cell, rc::Rc};

#[derive(Debug, PartialEq, Eq)]
struct AppPermissionDomain;
type AppPermission = fairing::access::PermissionKey<AppPermissionDomain>;
const VIEW: AppPermission = AppPermission::new("customer.results");
const EDIT: AppPermission = AppPermission::new("customer.calibrate");

fn config() -> ShellConfig {
    let mut config = ShellConfig::default();
    config.access.session_tokens = true;
    config.motion.reduce = true;
    config
}
fn authenticate(shell: &mut ProtectedShell, ctx: &egui::Context) -> SessionController {
    shell.add(Protected::new(
        VIEW,
        fairing::action("login-primer", |_| {}),
    ));
    shell.launch(LaunchAction::run("login-primer"));
    let request = shell
        .poll_events()
        .into_iter()
        .find_map(|event| match event {
            ShellEvent::Access(AccessEvent::SessionRequested { request, .. }) => Some(request),
            _ => None,
        })
        .unwrap();
    let (owner, token) = SessionController::issue(
        Subject::default(),
        vec![
            SessionGrant::base_for(VIEW),
            SessionGrant::inactive_for(EDIT),
        ],
        None,
        shell.session_time(),
        fairing::services::Waker::new(ctx),
    )
    .unwrap();
    shell.accept_auth_response(request.respond(AuthOutcome::Session(token)));
    owner
}
fn frame(shell: &mut ProtectedShell, ctx: &egui::Context) {
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 600.0),
            )),
            ..Default::default()
        },
        |ui| shell.frame(ui),
    )
    .drop_without_applying_deltas();
}

struct CustomerLeaf {
    permission: AppPermission,
    calls: Rc<Cell<usize>>,
    measurements: Rc<Cell<usize>>,
    rect: Rc<Cell<Option<egui::Rect>>>,
}
impl PermissionBound for CustomerLeaf {
    type Required = AppPermission;
    fn required_permission(&self) -> AppPermission {
        self.permission
    }
}
impl Element for CustomerLeaf {
    fn measure(&mut self, _: egui::Vec2, _: &mut Cx<'_>) -> egui::Vec2 {
        self.measurements.set(self.measurements.get() + 1);
        egui::vec2(40.0, 25.0)
    }
    fn paint(&mut self, ui: &mut egui::Ui, _: &mut Cx<'_>) {
        self.calls.set(self.calls.get() + 1);
        self.rect.set(Some(ui.max_rect()));
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, egui::Color32::RED);
    }
}

#[test]
fn customer_enum_and_trait_elements_are_dispatched_without_manual_child_guards(
) -> fairing::Result<()> {
    let ctx = egui::Context::default();
    let mut shell = Shell::builder(config()).build_protected(&ctx)?;
    let mut owner = authenticate(&mut shell, &ctx);
    let calls = [Rc::new(Cell::new(0usize)), Rc::new(Cell::new(0usize))];
    let measures = [Rc::new(Cell::new(0usize)), Rc::new(Cell::new(0usize))];
    let rects = [Rc::new(Cell::new(None)), Rc::new(Cell::new(None))];
    let children = [EDIT, VIEW]
        .into_iter()
        .enumerate()
        .map(|(index, permission)| {
            ElementTree::leaf(
                permission,
                CustomerLeaf {
                    permission,
                    calls: Rc::clone(calls.get(index).unwrap()),
                    measurements: Rc::clone(measures.get(index).unwrap()),
                    rect: Rc::clone(rects.get(index).unwrap()),
                },
            )
        })
        .collect();
    shell.add_elements("results", ElementTree::row(VIEW, 7.0, children)?);
    shell.launch(LaunchAction::open("results"));
    for _ in 0..4 {
        frame(&mut shell, &ctx);
    }
    assert!(
        calls[1].get() > 0,
        "library never dispatched the permitted external element"
    );
    assert_eq!((calls[0].get(), measures[0].get()), (0, 0));
    assert!(rects[0].get().is_none());
    let compact = rects[1].get().unwrap();
    let token = shell.observe().session_token().unwrap();
    let snapshot = token.snapshot(shell.session_time()).unwrap();
    assert!(snapshot.allows_permission(VIEW));
    assert!(
        !snapshot.allows_permission(EDIT),
        "enum variants collapsed to one type-wide permission"
    );
    owner
        .replace_grants(
            vec![SessionGrant::base_for(VIEW), SessionGrant::base_for(EDIT)],
            None,
            shell.session_time(),
        )
        .unwrap();
    frame(&mut shell, &ctx);
    assert!(calls[0].get() > 0);
    assert!(rects[1].get().unwrap().min.x > compact.min.x);
    owner.revoke();
    let before = (calls[0].get(), calls[1].get());
    frame(&mut shell, &ctx);
    assert_eq!((calls[0].get(), calls[1].get()), before);
    Ok(())
}

#[test]
fn denied_custom_nav_values_do_not_reserve_cells_before_layout() -> fairing::Result<()> {
    let ctx = egui::Context::default();
    let mut config = config();
    config.nav_bar.items = vec!["home".into(), "private".into()];
    let mut shell = Shell::builder(config.clone()).build_protected(&ctx)?;
    let calls = Rc::new(Cell::new(0));
    let painted = Rc::clone(&calls);
    shell.add(Protected::new(
        EDIT,
        fairing::nav_item("private", move |_, _| painted.set(painted.get() + 1)),
    ));
    let mut owner = authenticate(&mut shell, &ctx);
    frame(&mut shell, &ctx);
    let compact = shell
        .observe()
        .nav_item_rect(&fairing::chrome::NavItem::Home)
        .unwrap();
    assert_eq!(calls.get(), 0);
    config.nav_bar.items = vec!["home".into()];
    let baseline_ctx = egui::Context::default();
    let mut baseline = Shell::builder(config).build_protected(&baseline_ctx)?;
    frame(&mut baseline, &baseline_ctx);
    assert_eq!(
        Some(compact),
        baseline
            .observe()
            .nav_item_rect(&fairing::chrome::NavItem::Home),
        "denied custom navigation reserved a cell"
    );
    owner
        .replace_grants(
            vec![SessionGrant::base_for(VIEW), SessionGrant::base_for(EDIT)],
            None,
            shell.session_time(),
        )
        .unwrap();
    frame(&mut shell, &ctx);
    assert!(calls.get() > 0);
    assert_ne!(
        Some(compact),
        shell
            .observe()
            .nav_item_rect(&fairing::chrome::NavItem::Home)
    );
    owner
        .replace_grants(
            vec![SessionGrant::base_for(VIEW)],
            None,
            shell.session_time(),
        )
        .unwrap();
    let count = calls.get();
    frame(&mut shell, &ctx);
    assert_eq!(calls.get(), count);
    assert_eq!(
        Some(compact),
        shell
            .observe()
            .nav_item_rect(&fairing::chrome::NavItem::Home)
    );
    assert!(shell
        .observe()
        .nav_item_rect(&fairing::chrome::NavItem::Custom("private".into()))
        .is_none());
    Ok(())
}

struct CustomerScreen {
    requirement: Rc<Cell<AppPermission>>,
    calls: Rc<Cell<usize>>,
}
impl PermissionBound for CustomerScreen {
    type Required = AppPermission;
    fn required_permission(&self) -> AppPermission {
        self.requirement.get()
    }
}
impl fairing::Screen for CustomerScreen {
    fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
        self.calls.set(self.calls.get() + 1);
    }
}

#[test]
fn external_screens_need_no_manual_guard_and_requirement_drift_fails_closed() -> fairing::Result<()>
{
    let ctx = egui::Context::default();
    let mut shell = Shell::builder(config()).build_protected(&ctx)?;
    let _owner = authenticate(&mut shell, &ctx);
    let requirement = Rc::new(Cell::new(VIEW));
    let calls = Rc::new(Cell::new(0));
    shell.add_tracked_screen(
        "customer",
        Rc::clone(&requirement),
        CustomerScreen {
            requirement: Rc::clone(&requirement),
            calls: Rc::clone(&calls),
        },
    );
    shell.launch(LaunchAction::open("customer"));
    for _ in 0..4 {
        frame(&mut shell, &ctx);
    }
    assert!(calls.get() > 0);
    requirement.set(EDIT);
    let before = calls.get();
    frame(&mut shell, &ctx);
    assert_eq!(
        calls.get(),
        before,
        "changed screen declaration retained an earlier permission"
    );
    Ok(())
}

struct DriftingScreen {
    requirement: Rc<Cell<AppPermission>>,
    /// What an operation in the screen's policy scope returned before and after the
    /// requirement changed during the same call.
    seen: Rc<Cell<Option<(bool, bool)>>>,
}
impl PermissionBound for DriftingScreen {
    type Required = AppPermission;
    fn required_permission(&self) -> AppPermission {
        self.requirement.get()
    }
}
impl fairing::Screen for DriftingScreen {
    fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
        if self.seen.get().is_some() {
            return;
        }
        let probe =
            || fairing::fairing_widgets::kernel::scoped(fairing::once(|()| ()), ()).is_some();
        let before = probe();
        self.requirement.set(EDIT);
        let after = probe();
        self.requirement.set(VIEW);
        self.seen.set(Some((before, after)));
    }
}

/// The entry check reads the declared requirement once. A requirement changed
/// inside the call is caught by every later policy observation in that call.
#[test]
fn a_requirement_changed_inside_a_screen_call_denies_its_later_operations() -> fairing::Result<()> {
    let ctx = egui::Context::default();
    let mut shell = Shell::builder(config()).build_protected(&ctx)?;
    let _owner = authenticate(&mut shell, &ctx);
    let requirement = Rc::new(Cell::new(VIEW));
    let seen = Rc::new(Cell::new(None));
    shell.add_tracked_screen(
        "drifting",
        Rc::clone(&requirement),
        DriftingScreen {
            requirement: Rc::clone(&requirement),
            seen: Rc::clone(&seen),
        },
    );
    shell.launch(LaunchAction::open("drifting"));
    for _ in 0..4 {
        frame(&mut shell, &ctx);
    }
    assert_eq!(
        seen.get(),
        Some((true, false)),
        "an operation after the requirement changed ran under the earlier one"
    );

    // A finished call leaves nothing behind: once the first key has changed for good,
    // another screen's operations still answer to their own requirement alone.
    requirement.set(EDIT);
    let next = Rc::new(Cell::new(None));
    shell.add_tracked_screen(
        "next",
        Rc::new(Cell::new(VIEW)),
        DriftingScreen {
            requirement: Rc::new(Cell::new(VIEW)),
            seen: Rc::clone(&next),
        },
    );
    shell.launch(LaunchAction::open("next"));
    for _ in 0..4 {
        frame(&mut shell, &ctx);
    }
    assert_eq!(
        next.get().map(|(before, _)| before),
        Some(true),
        "a finished call's requirement still governed a later screen"
    );
    Ok(())
}

/// A tracked screen that writes down the lifecycle events and results it is handed.
struct Listening {
    requirement: Rc<Cell<AppPermission>>,
    events: Rc<std::cell::RefCell<Vec<String>>>,
    opened: bool,
}
impl PermissionBound for Listening {
    type Required = AppPermission;
    fn required_permission(&self) -> AppPermission {
        self.requirement.get()
    }
}
impl fairing::Screen for Listening {
    fn ui(&mut self, _: &mut egui::Ui, cx: &mut Cx<'_>) {
        if !std::mem::replace(&mut self.opened, true) {
            cx.open("pick");
        }
    }
    fn on_lifecycle(&mut self, event: fairing::screen::Lifecycle, _: &mut Cx<'_>) {
        self.events.borrow_mut().push(format!("{event:?}"));
    }
    fn on_result(&mut self, from: &str, value: fairing::screen::ScreenValue, _: &mut Cx<'_>) {
        self.events
            .borrow_mut()
            .push(format!("result {from} {value:?}"));
    }
}

/// A tracked declaration forwards lifecycle events and results to its screen
/// under the same entry check as its `ui`.
#[test]
fn a_tracked_screen_receives_its_lifecycle_and_results() -> fairing::Result<()> {
    let ctx = egui::Context::default();
    let mut shell = Shell::builder(config()).build_protected(&ctx)?;
    let _owner = authenticate(&mut shell, &ctx);
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let requirement = Rc::new(Cell::new(VIEW));
    shell.add_tracked_screen(
        "listening",
        Rc::clone(&requirement),
        Listening {
            requirement: Rc::clone(&requirement),
            events: Rc::clone(&events),
            opened: false,
        },
    );
    shell.add(Protected::new(
        VIEW,
        fairing::screen("pick", |_: &mut egui::Ui, cx: &mut Cx<'_>| {
            cx.finish_with(fairing::screen::ScreenValue::Int(7));
        }),
    ));
    shell.launch(LaunchAction::open("listening"));
    for _ in 0..8 {
        frame(&mut shell, &ctx);
    }
    let events = events.borrow();
    assert!(
        events.iter().any(|event| event == "Created"),
        "no lifecycle event reached the screen: {events:?}"
    );
    assert!(
        events.iter().any(|event| event == "result pick Int(7)"),
        "the result did not reach the screen: {events:?}"
    );
    Ok(())
}
