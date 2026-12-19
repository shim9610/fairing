//! Public protected-host histories observe actual callback entries and painted output.
use fairing::access::{
    AccessEvent, AuthOutcome, PermissionBound, SessionController, SessionGrant, Subject,
};
use fairing::elements::{Element, ElementTree};
use fairing::testing::Harness;
use fairing::{egui, Cx, LaunchAction, ProtectedShell, Shell, ShellConfig, ShellEvent};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
struct RightDomain;
type Right = fairing::access::PermissionKey<RightDomain>;
const READ: Right = Right::new("render.read");
const WRITE: Right = Right::new("render.write");

fn host() -> Harness<ProtectedShell> {
    Harness::from_builder(fairing::once(|ctx: &fairing::egui::Context| {
        let config = {
            let mut c = ShellConfig::default();
            c.access.session_tokens = true;
            c.motion.reduce = true;
            c
        };
        Shell::builder(config).build_protected(ctx)
    }))
    .unwrap()
}
fn login(h: &mut Harness<ProtectedShell>, id: &str, expires: bool) -> SessionController {
    h.shell.cancel_authentication();
    let _ = h.shell.poll_events();
    h.shell.launch(LaunchAction::open(id));
    let request = h
        .shell
        .poll_events()
        .into_iter()
        .find_map(|e| match e {
            ShellEvent::Access(AccessEvent::SessionRequested { request, .. }) => Some(request),
            _ => None,
        })
        .unwrap();
    let now = h.shell.session_time();
    let (owner, token) = SessionController::issue(
        Subject::default(),
        vec![
            SessionGrant::base_for(READ),
            SessionGrant::inactive_for(WRITE),
        ],
        expires.then(|| now.checked_add(Duration::from_secs(1)).unwrap()),
        now,
        fairing::services::Waker::new(&h.ctx),
    )
    .unwrap();
    h.shell
        .accept_auth_response(request.respond(AuthOutcome::Session(token)));
    owner
}
fn has_text(h: &mut Harness<ProtectedShell>, marker: &str) -> bool {
    h.frame_shapes().iter().any(|shape| {
        matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.text().contains(marker))
    })
}
struct Leaf {
    right: Right,
    marker: &'static str,
    entries: Rc<Cell<usize>>,
    revoke_on_measure: Option<Rc<RefCell<Option<SessionController>>>>,
}
impl PermissionBound for Leaf {
    type Required = Right;
    fn required_permission(&self) -> Right {
        self.right
    }
}
impl Element for Leaf {
    fn measure(&mut self, _: egui::Vec2, _: &mut Cx<'_>) -> egui::Vec2 {
        self.entries.set(self.entries.get() + 1);
        if let Some(owner) = &self.revoke_on_measure {
            if let Some(owner) = owner.borrow_mut().as_mut() {
                owner.revoke();
            }
        }
        egui::vec2(120.0, 32.0)
    }
    fn paint(&mut self, ui: &mut egui::Ui, _: &mut Cx<'_>) {
        self.entries.set(self.entries.get() + 1);
        ui.label(self.marker);
    }
}
fn leaf(right: Right, marker: &'static str, entries: &Rc<Cell<usize>>) -> ElementTree<Right> {
    ElementTree::leaf(
        right,
        Leaf {
            right,
            marker,
            entries: Rc::clone(entries),
            revoke_on_measure: None,
        },
    )
}

#[test]
fn nested_public_tree_reflows_grants_and_removes_revoked_output() {
    let mut h = host();
    let read = Rc::new(Cell::new(0));
    let write = Rc::new(Cell::new(0));
    h.shell.add_elements(
        "tree",
        ElementTree::column(
            READ,
            8.0,
            vec![ElementTree::row(
                READ,
                12.0,
                vec![
                    leaf(READ, "READ_MARKER", &read),
                    leaf(WRITE, "WRITE_MARKER", &write),
                ],
            )
            .unwrap()],
        )
        .unwrap(),
    );
    h.frame();
    assert_eq!((read.get(), write.get()), (0, 0));
    let mut owner = login(&mut h, "tree", false);
    h.frames(3);
    assert!(has_text(&mut h, "READ_MARKER"));
    assert!(!has_text(&mut h, "WRITE_MARKER"));
    assert!(read.get() > 0);
    assert_eq!(write.get(), 0, "denied leaf entered measure or paint");
    owner
        .replace_grants(
            vec![SessionGrant::base_for(READ), SessionGrant::base_for(WRITE)],
            None,
            h.shell.session_time(),
        )
        .unwrap();
    h.frames(2);
    assert!(has_text(&mut h, "WRITE_MARKER"));
    assert!(write.get() > 0);
    owner
        .replace_grants(
            vec![SessionGrant::base_for(READ)],
            None,
            h.shell.session_time(),
        )
        .unwrap();
    let before = write.get();
    h.frames(2);
    assert!(!has_text(&mut h, "WRITE_MARKER"));
    assert_eq!(write.get(), before);
    owner.revoke();
    let before = read.get();
    h.frames(2);
    assert!(!has_text(&mut h, "READ_MARKER"));
    assert_eq!(read.get(), before);
    assert!(h.shell.observe().session_token().is_none());
}

struct DeclaredScreen {
    right: Rc<Cell<Right>>,
    entries: Rc<Cell<usize>>,
    hooks: Rc<Cell<u8>>,
}
impl PermissionBound for DeclaredScreen {
    type Required = Right;
    fn required_permission(&self) -> Right {
        self.right.get()
    }
}
impl fairing::Screen for DeclaredScreen {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut Cx<'_>) {
        self.entries.set(self.entries.get() + 1);
        ui.label("DECLARED_MARKER");
    }
    fn on_back(&mut self, _: &mut Cx<'_>) -> fairing::screen::BackAction {
        self.hooks.set(self.hooks.get() | 1);
        fairing::screen::BackAction::Consumed
    }
    fn on_lifecycle(&mut self, _: fairing::screen::Lifecycle, _: &mut Cx<'_>) {
        self.hooks.set(self.hooks.get() | 2);
    }
    fn on_result(&mut self, _: &str, value: fairing::screen::ScreenValue, _: &mut Cx<'_>) {
        assert_eq!(value, fairing::screen::ScreenValue::Int(42));
        self.hooks.set(self.hooks.get() | 4);
    }
}
#[test]
fn declared_public_screen_rejects_metadata_drift_and_session_expiry() {
    let mut h = host();
    let right = Rc::new(Cell::new(READ));
    let entries = Rc::new(Cell::new(0));
    let hooks = Rc::new(Cell::new(0));
    h.shell.add_tracked_screen(
        "declared",
        Rc::clone(&right),
        DeclaredScreen {
            right: Rc::clone(&right),
            entries: Rc::clone(&entries),
            hooks: Rc::clone(&hooks),
        },
    );
    let _owner = login(&mut h, "declared", true);
    h.frames(2);
    assert!(has_text(&mut h, "DECLARED_MARKER"));
    h.shell.handle().back();
    h.frame();
    h.shell.add(fairing::access::Protected::new(
        READ,
        fairing::screen("child", |_: &mut egui::Ui, cx: &mut Cx<'_>| {
            cx.finish_with(fairing::screen::ScreenValue::Int(42));
        }),
    ));
    h.shell.launch(LaunchAction::open("child"));
    h.frames(3);
    assert_eq!(
        hooks.get(),
        7,
        "declared UI lifecycle, Back and result paths were not exercised"
    );
    right.set(WRITE);
    let before = entries.get();
    h.frames(2);
    assert!(!has_text(&mut h, "DECLARED_MARKER"));
    assert_eq!(entries.get(), before);
    right.set(READ);
    assert!(has_text(&mut h, "DECLARED_MARKER"));
    h.sleep(2.0);
    let before = entries.get();
    h.frames(2);
    assert!(!has_text(&mut h, "DECLARED_MARKER"));
    assert_eq!(entries.get(), before);
    assert!(h.shell.observe().session_token().is_none());
}

#[test]
fn revocation_during_public_tree_measurement_blocks_sibling_and_paint() {
    let mut h = host();
    let owner = Rc::new(RefCell::new(None));
    let first = Rc::new(Cell::new(0));
    let sibling = Rc::new(Cell::new(0));
    h.shell.add_elements(
        "tree",
        ElementTree::row(
            READ,
            8.0,
            vec![
                ElementTree::leaf(
                    READ,
                    Leaf {
                        right: READ,
                        marker: "REVOKING_MARKER",
                        entries: Rc::clone(&first),
                        revoke_on_measure: Some(Rc::clone(&owner)),
                    },
                ),
                leaf(READ, "SIBLING_MARKER", &sibling),
            ],
        )
        .unwrap(),
    );
    *owner.borrow_mut() = Some(login(&mut h, "tree", false));
    h.frames(2);
    assert!(first.get() > 0);
    assert_eq!(
        sibling.get(),
        0,
        "sibling entered after measurement revoked authority"
    );
    assert!(!has_text(&mut h, "REVOKING_MARKER"));
    assert!(!has_text(&mut h, "SIBLING_MARKER"));
}

#[test]
fn public_factory_is_lazy_and_rechecks_authority_before_screen_hooks() {
    for revoke_in_factory in [false, true] {
        let mut h = host();
        let owner = Rc::new(RefCell::new(None::<SessionController>));
        let constructors = Rc::new(Cell::new(0));
        let entries = Rc::new(Cell::new(0));
        let hooks = Rc::new(Cell::new(0));
        h.shell.add(fairing::access::Protected::new(
            READ,
            fairing::screen("landing", |_: &mut egui::Ui, _: &mut Cx<'_>| {}),
        ));
        let (issuer, built, painted, called) = (
            Rc::clone(&owner),
            Rc::clone(&constructors),
            Rc::clone(&entries),
            Rc::clone(&hooks),
        );
        h.shell.add(fairing::access::Protected::new(
            READ,
            fairing::screen_with(
                "factory",
                fairing::once(move |()| {
                    built.set(built.get() + 1);
                    if revoke_in_factory {
                        issuer.borrow_mut().as_mut().unwrap().revoke();
                    }
                    DeclaredScreen {
                        right: Rc::new(Cell::new(READ)),
                        entries: Rc::clone(&painted),
                        hooks: Rc::clone(&called),
                    }
                }),
            ),
        ));
        h.frame();
        assert_eq!(constructors.get(), 0, "registration eagerly ran a factory");
        *owner.borrow_mut() = Some(login(&mut h, "landing", false));
        assert_eq!(constructors.get(), 0, "another launch ran a factory");
        h.shell.launch(LaunchAction::open("factory"));
        h.frames(2);
        assert_eq!(constructors.get(), 1);
        if revoke_in_factory {
            assert_eq!(
                hooks.get(),
                0,
                "factory revocation admitted lifecycle hooks"
            );
            assert_eq!(entries.get(), 0, "factory revocation admitted drawing");
            assert!(!has_text(&mut h, "DECLARED_MARKER"));
        } else {
            assert_eq!(hooks.get(), 2);
            assert!(entries.get() > 0);
            assert!(has_text(&mut h, "DECLARED_MARKER"));
            owner.borrow_mut().as_mut().unwrap().revoke();
            let before = entries.get();
            h.frames(2);
            assert_eq!(entries.get(), before);
            assert!(!has_text(&mut h, "DECLARED_MARKER"));
        }
        assert_eq!(
            constructors.get(),
            1,
            "cached screen repeated its constructor"
        );
    }
}

#[test]
fn tracked_leaf_changes_key_without_reusing_the_last_frame_admission() {
    let mut h = host();
    let key = Rc::new(Cell::new(READ));
    let entries = Rc::new(Cell::new(0));
    h.shell.add_elements(
        "changing",
        ElementTree::tracked_leaf(
            Rc::clone(&key),
            Leaf {
                right: READ,
                marker: "TRACKED_MARKER",
                entries: Rc::clone(&entries),
                revoke_on_measure: None,
            },
        ),
    );
    let _owner = login(&mut h, "changing", false);
    h.frames(3);
    assert!(has_text(&mut h, "TRACKED_MARKER"));
    let before = entries.get();
    assert!(before > 0);
    key.set(WRITE);
    assert!(!has_text(&mut h, "TRACKED_MARKER"));
    assert_eq!(
        entries.get(),
        before,
        "changed key retained measure or paint authority"
    );
    key.set(READ);
    assert!(has_text(&mut h, "TRACKED_MARKER"));
    assert!(entries.get() > before);
}

#[test]
fn protected_widget_rechecks_after_revocation_even_with_independent_resources() {
    use fairing::fairing_widgets::{
        icons::IconSet, motion::AnimationStore, theme::Theme, WidgetCx,
    };
    use fairing::widgets::{BigButton, IconButton, Switch};
    let mut h = host();
    let owner = Rc::new(RefCell::new(None::<SessionController>));
    let issuer = owner.clone();
    let observed = Rc::new(Cell::new(false));
    let seen = observed.clone();
    h.shell.add(fairing::access::Protected::new(
        READ,
        fairing::screen("widgets", move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let mut guard = issuer.borrow_mut();
            let Some(controller) = guard.as_mut() else {
                return;
            };
            let mut widgets = cx.widgets();
            assert!(IconButton::measure(&widgets) > 0.);
            assert!(
                fairing::widgets::show(BigButton::new("ALLOWED"), ui, &mut widgets)
                    .response
                    .rect
                    .is_positive()
            );
            controller.revoke();
            let cursor = ui.cursor();
            assert_eq!(IconButton::measure(&widgets), 0.);
            let response =
                fairing::widgets::show(BigButton::new("FORBIDDEN"), ui, &mut widgets).response;
            assert_eq!(response.rect, egui::Rect::NOTHING);
            assert!(!response.clicked() && !response.enabled());
            let theme = Theme::light();
            let mut icons = IconSet::new();
            let mut anims = AnimationStore::new();
            let mut local = WidgetCx::standalone(fairing::fairing_widgets::WidgetResources {
                theme: &theme,
                icons: &mut icons,
                anims: &mut anims,
                anim_scope: egui::Id::unique("local"),
                frame: 0,
                inset_bottom: 0.,
                painters: None,
            });
            let mut value = false;
            let denied = fairing::widgets::show(Switch::new(&mut value), ui, &mut local);
            assert!(!value && !denied.changed());
            assert_eq!(denied.rect, egui::Rect::NOTHING);
            assert_eq!(cursor, ui.cursor());
            seen.set(true);
        }),
    ));
    h.frame();
    *owner.borrow_mut() = Some(login(&mut h, "widgets", false));
    assert!(!has_text(&mut h, "FORBIDDEN"));
    assert!(observed.get());
}

struct Drift {
    key: Rc<Cell<Right>>,
    calls: Rc<Cell<u8>>,
}

impl Drift {
    fn check(&self, cx: &mut Cx<'_>, stage: u8) {
        let widgets = cx.widgets();
        assert!(fairing::widgets::IconButton::measure(&widgets) > 0.0);
        self.key.set(WRITE);
        let size = fairing::widgets::IconButton::measure(&widgets);
        self.key.set(READ);
        assert_eq!(size, 0.0, "stale key at stage {stage}");
        self.calls.set(self.calls.get() | stage);
    }
}
impl PermissionBound for Drift {
    type Required = Right;
    fn required_permission(&self) -> Right {
        self.key.get()
    }
}
impl fairing::Screen for Drift {
    fn ui(&mut self, _: &mut egui::Ui, cx: &mut Cx<'_>) {
        self.check(cx, 1);
    }
}
impl Element for Drift {
    fn measure(&mut self, _: egui::Vec2, cx: &mut Cx<'_>) -> egui::Vec2 {
        self.check(cx, 2);
        egui::vec2(120.0, 32.0)
    }
    fn paint(&mut self, _: &mut egui::Ui, cx: &mut Cx<'_>) {
        self.check(cx, 4);
    }
}
#[test]
fn widget_rejects_key_drift_in_screen_measure_and_paint() {
    let calls = Rc::new(Cell::new(0));
    for screen in [true, false] {
        let mut h = host();
        let key = Rc::new(Cell::new(READ));
        let body = Drift {
            key: key.clone(),
            calls: calls.clone(),
        };
        if screen {
            h.shell.add_tracked_screen("drift", key, body);
        } else {
            h.shell
                .add_elements("drift", ElementTree::tracked_leaf(key, body));
        }
        let _owner = login(&mut h, "drift", false);
        h.frames(3);
    }
    assert_eq!(calls.get(), 7);
}

#[test]
fn layout_callbacks_recheck_between_cells_and_after_revocation() {
    use fairing::layout;
    let mut h = host();
    let owner = Rc::new(RefCell::new(None::<SessionController>));
    let issuer = owner.clone();
    let observed = Rc::new(Cell::new(false));
    let seen = observed.clone();
    h.shell.add(fairing::access::Protected::new(
        READ,
        fairing::screen("layout", move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let mut guard = issuer.borrow_mut();
            let Some(controller) = guard.take() else {
                return;
            };
            let mut controller = controller;
            let ok = layout::header(ui, cx, "live", None, layout::content(|_, _| 7));
            assert_eq!(ok, Some(7));
            let calls = Cell::new(0);
            let pending = layout::banner(|_, _, _| calls.set(99));
            layout::grid(
                ui,
                cx,
                2.0,
                1.0,
                &[1, 2, 3],
                layout::tile(|_, _, _| {
                    calls.set(calls.get() + 1);
                    controller.revoke();
                }),
            );
            assert_eq!(calls.get(), 1);
            assert_eq!(layout::hero(ui, cx, 2., (0, 1), pending), None);
            assert_eq!(
                layout::header(ui, cx, "dead", None, layout::content(|_, _| calls.set(98))),
                None
            );
            let mut open = None;
            assert_eq!(
                layout::accordion(
                    &mut open,
                    0,
                    cx.security(),
                    layout::Callback::new(|v: &mut bool| *v = true)
                ),
                None
            );
            assert_eq!(open, None);
            assert_eq!(calls.get(), 1);
            seen.set(true);
        }),
    ));
    h.frame();
    *owner.borrow_mut() = Some(login(&mut h, "layout", false));
    h.frame();
    assert!(observed.get());
}

#[test]
fn revoked_page_cannot_select_transition_motion() {
    use fairing::layout::{self, Motion, Transit};

    #[derive(Clone, PartialEq)]
    struct Page(bool);
    impl Transit for Page {
        fn exit(&self, _: &Self) -> Motion {
            panic!("exit policy ran after revocation")
        }
        fn enter(&self, _: &Self) -> Motion {
            panic!("entry policy ran after revocation")
        }
    }

    let mut h = host();
    let owner = Rc::new(RefCell::new(None::<SessionController>));
    let issuer = owner.clone();
    let frames = Rc::new(Cell::new(0));
    let count = frames.clone();
    let calls = Rc::new(Cell::new(0));
    let drawn = calls.clone();
    h.shell.add(fairing::access::Protected::new(
        READ,
        fairing::screen("motion", move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let next = count.get() > 0;
            if next {
                if let Some(mut controller) = issuer.borrow_mut().take() {
                    controller.revoke();
                }
            }
            layout::transit(
                ui,
                cx,
                Page(next),
                layout::transition(|_, _, _| drawn.set(drawn.get() + 1)),
            );
            count.set(count.get() + 1);
        }),
    ));
    h.frame();
    *owner.borrow_mut() = Some(login(&mut h, "motion", false));
    h.frame();
    h.frame();
    assert!(frames.get() >= 2);
    assert_eq!(calls.get(), 1);
}
