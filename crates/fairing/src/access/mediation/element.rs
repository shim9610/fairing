//! Opaque element storage; inherited requirements come from the calling context.
use super::invoke_requirement;
use crate::access::{PermissionBinding, PermissionValue as Permission, SessionId};
use crate::elements::Element;
use crate::screen::Cx;
use egui::{Rect, Vec2};

type Stamp = (SessionId, u64);
protected_contract! { carrier
pub(crate) struct ElementHandle<P: Permission> : (P, dyn Element) {
    binding: PermissionBinding<P>,
    source: Option<std::rc::Rc<std::cell::Cell<P>>>,
    body: Box<dyn Element>,
}
}

impl<P: Permission> ElementHandle<P> {
    pub(crate) fn new(
        required: P,
        source: Option<std::rc::Rc<std::cell::Cell<P>>>,
        body: impl Element + 'static,
    ) -> Self {
        Self {
            binding: PermissionBinding::new(required),
            source,
            body: Box::new(body),
        }
    }
    pub(crate) fn requirement(&self) -> P {
        self.source
            .as_ref()
            .map_or(self.binding.required_permission(), |key| key.get())
    }
    pub(crate) fn measure(
        &mut self,
        available: Vec2,
        cx: &mut Cx<'_>,
        stamp: Stamp,
    ) -> Option<(PermissionBinding<P>, Vec2)> {
        let binding = PermissionBinding::new(self.requirement());
        let size = invoke_requirement(binding.gate(), stamp, cx, |cx| {
            // A host narrowing policy can change the shared key while checking it.
            if self.requirement().grant() != *binding.gate() {
                return None;
            }
            let _watch = crate::access::tracked::watch(self.source.as_ref(), binding.gate());
            Some(self.body.measure(available, cx))
        })??;
        Some((binding, size))
    }
    pub(crate) fn matches(&self, gate: &crate::Gate, cx: &Cx<'_>, stamp: Stamp) -> bool {
        cx.authority_stamp() == Some(stamp)
            && self.requirement().grant() == *gate
            && cx.token_mode()
            && cx.allows_gate(gate)
            && cx.authority_stamp() == Some(stamp)
    }
    pub(crate) fn paint(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx<'_>,
        rect: Rect,
        identity: egui::Id,
        gate: &crate::Gate,
        stamp: Stamp,
    ) -> bool {
        // Read only the library-owned key before the final entry check.
        if self.requirement().grant() != *gate {
            return false;
        }
        invoke_requirement(gate, stamp, cx, |cx| {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(identity.with(gate.as_str()).value())
                    .max_rect(rect),
            );
            child.set_clip_rect(ui.clip_rect().intersect(rect));
            if self.requirement().grant() != *gate {
                return false;
            }
            let _watch = crate::access::tracked::watch(self.source.as_ref(), gate);
            self.body.paint(&mut child, cx);
            cx.authority_stamp() == Some(stamp)
        })
        .unwrap_or(false)
    }
}
