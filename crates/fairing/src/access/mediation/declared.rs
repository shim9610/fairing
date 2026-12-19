//! Guard externally declared screens without exposing their executable payload.
use super::{BackAction, Cx, Lifecycle, Screen, ScreenDecl, ScreenValue};
use crate::access::{PermissionBinding, PermissionValue};
use std::{cell::Cell, rc::Rc};

pub(crate) fn declared<P: PermissionValue, S: Screen + 'static>(
    id: &str,
    body: S,
    required: P,
    source: Option<Rc<Cell<P>>>,
) -> ScreenDecl {
    crate::screen::screen_of(
        id,
        Declared {
            binding: PermissionBinding::new(required),
            source,
            body,
        },
    )
}

protected_contract! { carrier
struct Declared<P: PermissionValue, S> : (P,S) {
    binding: PermissionBinding<P>,
    source: Option<Rc<Cell<P>>>,
    body: S,
}
}

impl<P: PermissionValue, S: Screen> Declared<P, S> {
    fn with_body<R>(
        &mut self,
        cx: &mut Cx<'_>,
        callback: fairing_widgets::kernel::Callback<impl FnOnce(&mut S, &mut Cx<'_>) -> R>,
    ) -> Option<R> {
        let Self {
            binding,
            source,
            body,
        } = self;
        binding
            .bind_once(|cx| {
                // Registration requirements are immutable. Metadata drift must not
                // silently retain the registration's earlier, weaker requirement.
                if let Some(key) = source {
                    if key.get().grant() != *binding.gate() {
                        return None;
                    }
                }
                let _watch = crate::access::tracked::watch(source.as_ref(), binding.gate());
                callback.call2(cx.security(), body, cx)
            })
            .execute(cx)
            .flatten()
    }
}
impl<P: PermissionValue, S: Screen> Screen for Declared<P, S> {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
        self.with_body(
            cx,
            fairing_widgets::kernel::Callback::new(|body: &mut S, cx: &mut Cx<'_>| body.ui(ui, cx)),
        );
    }
    fn on_back(&mut self, cx: &mut Cx<'_>) -> BackAction {
        self.with_body(cx, fairing_widgets::kernel::Callback::new(Screen::on_back))
            .unwrap_or(BackAction::Pop)
    }
    fn on_lifecycle(&mut self, event: Lifecycle, cx: &mut Cx<'_>) {
        self.with_body(
            cx,
            fairing_widgets::kernel::Callback::new(|body: &mut S, cx: &mut Cx<'_>| {
                body.on_lifecycle(event, cx);
            }),
        );
    }
    fn on_result(&mut self, from: &str, value: ScreenValue, cx: &mut Cx<'_>) {
        self.with_body(
            cx,
            fairing_widgets::kernel::Callback::new(|body: &mut S, cx: &mut Cx<'_>| {
                body.on_result(from, value, cx);
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{Access, SessionController, SessionGrant, Subject};
    use crate::config::AccessConfig;
    use crate::screen::cx::fixture::{pane, Fixture};
    use crate::services::Waker;
    use crate::workspace::InstanceId;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    type Key = crate::access::PermissionKey<()>;
    const VIEW: Key = Key::new("view");
    struct RevokingMetadata {
        owner: Rc<RefCell<SessionController>>,
        calls: Rc<Cell<usize>>,
        asked: Rc<Cell<usize>>,
    }
    impl crate::access::PermissionBound for RevokingMetadata {
        type Required = Key;
        fn required_permission(&self) -> Key {
            self.asked.set(self.asked.get() + 1);
            self.owner.borrow_mut().revoke();
            VIEW
        }
    }
    impl Screen for RevokingMetadata {
        fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
            self.calls.set(self.calls.get() + 1);
        }
    }
    #[test]
    fn screen_dispatch_never_runs_application_metadata() -> crate::Result<()> {
        let mut fixture = Fixture::new()?;
        let mut access = Access::from_config(&AccessConfig {
            session_tokens: true,
            ..AccessConfig::default()
        })?;
        let (owner, token) = SessionController::issue(
            Subject::default(),
            vec![SessionGrant::base_for(VIEW)],
            None,
            crate::access::SessionClock::TEST.sample(fixture.now),
            Waker::new(&egui::Context::default()),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        assert!(
            access.install_session(token, crate::access::SessionClock::TEST.sample(fixture.now))
        );
        fixture.set_access(access);
        let calls = Rc::new(Cell::new(0));
        let asked = Rc::new(Cell::new(0));
        let mut body = Declared {
            binding: PermissionBinding::new(VIEW),
            source: None,
            body: RevokingMetadata {
                owner: Rc::new(RefCell::new(owner)),
                calls: Rc::clone(&calls),
                asked: Rc::clone(&asked),
            },
        };
        let mut parts = fixture.parts();
        let mut cx = parts.cx(pane(InstanceId::NONE), None);
        egui::Context::default()
            .run_ui(egui::RawInput::default(), |ui| body.ui(ui, &mut cx))
            .drop_without_applying_deltas();
        assert_eq!(
            calls.get(),
            1,
            "unexpected metadata callback revoked the session"
        );
        body.body.owner.borrow_mut().revoke();
        egui::Context::default()
            .run_ui(egui::RawInput::default(), |ui| body.ui(ui, &mut cx))
            .drop_without_applying_deltas();
        assert_eq!(calls.get(), 1, "revoked registration entered the screen");
        // The screen ran once either way if dispatch asked the metadata and then admitted the
        // screen, which is the defect this test exists for. Count the questions themselves.
        assert_eq!(asked.get(), 0, "screen dispatch asked application metadata");
        Ok(())
    }
}
