//! Permission-aware UI elements laid out and invoked by Fairing.
//!
//! ```
//! use fairing::{egui, access::PermissionKey, elements::{ElementTree, element}};
//! struct App;
//! const READ: PermissionKey<App> = PermissionKey::new("results.read");
//! const EDIT: PermissionKey<App> = PermissionKey::new("results.edit");
//! let tree = ElementTree::row(READ, 0.0, vec![
//!     element(EDIT, egui::vec2(20.0, 20.0), fairing::once(|_: &mut fairing::egui::Ui, _: &mut fairing::Cx<'_>| {}))
//! ]).unwrap();
//! ```
//! Leaf registration requires a key.
//! ```compile_fail
//! fn missing(e: impl fairing::elements::Element + 'static) {
//!     fairing::elements::ElementTree::<fairing::access::PermissionKey<()>>::leaf(e);
//! }
//! ```
//! External metadata does not authorize registration.
//! ```compile_fail
//! fn register<P: fairing::access::Permission>(p: P) {
//!     let _ = fairing::access::Protected::new(p, ());
//! }
//! ```
//! One tree uses one application domain.
//! ```compile_fail
//! use fairing::{egui, access::PermissionKey, elements::{element, ElementTree}};
//! struct A;
//! struct B;
//! let other = element(PermissionKey::<B>::new("b"), egui::vec2(20.0,20.0), fairing::once(|_: &mut fairing::egui::Ui, _: &mut fairing::Cx<'_>| {}));
//! let _ = ElementTree::row(PermissionKey::<A>::new("a"), 0.0, vec![other]);
//! ```
//! Executable tree storage cannot be extracted.
//! ```compile_fail
//! fn extract<P: fairing::access::PermissionValue>(tree: fairing::elements::ElementTree<P>) {
//!     let _ = tree.node;
//! }
//! ```

mod dispatch;
mod layout_token;
use layout_token::LayoutToken;
#[cfg(test)]
mod tests;

use crate::access::mediation::ElementHandle;
use crate::access::{PermissionBound, PermissionValue as Permission};
use crate::screen::{Cx, Screen};
use egui::Vec2;

/// A custom widget/painter with a mandatory application-owned requirement.
///
/// Requirement metadata must be deterministic and side-effect-free. When invoked
/// through a registered [`ElementTree`], Fairing checks admission before calling
/// measurement or paint. Applications can also call these trait methods directly;
/// those calls are controlled by the application. Paint may use ordinary egui
/// widgets and retains the original app/backend context.
pub trait Element {
    /// Measure admitted content. Non-finite or non-positive results omit the leaf.
    fn measure(&mut self, available: Vec2, cx: &mut Cx<'_>) -> Vec2;
    /// Paint admitted content in the rectangle assigned by the library.
    fn paint(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>);
}

#[derive(Clone, Copy)]
enum Axis {
    Row,
    Column,
}

enum Node<P: Permission> {
    Leaf(ElementHandle<P>),
    Group {
        axis: Axis,
        gap: f32,
        children: Vec<ElementTree<P>>,
    },
}

/// An owned tree whose child execution and geometry are managed by Fairing.
///
/// The root has a fixed registration requirement. Child requirements are read for
/// each plan and revalidated before paint. Plans are private and never reused as
/// authorization. A changed authority revision discards the remaining frame work.
pub struct ElementTree<P: Permission> {
    required: P,
    node: Node<P>,
}

impl<P: Permission> ElementTree<P> {
    pub(crate) fn root_key(&self) -> P {
        self.required
    }
    /// Own a custom leaf. No measurement or painting occurs during construction.
    pub fn leaf(required: P, element: impl Element + 'static) -> Self {
        Self {
            required,
            node: Node::Leaf(ElementHandle::new(required, None, element)),
        }
    }

    /// Read a changeable key directly, without calling the element for metadata.
    pub fn tracked_leaf(
        key: std::rc::Rc<std::cell::Cell<P>>,
        element: impl Element + 'static,
    ) -> Self {
        let required = key.get();
        Self {
            required,
            node: Node::Leaf(ElementHandle::new(required, Some(key), element)),
        }
    }

    /// Place admitted children from left to right, with gaps only between them.
    ///
    /// # Errors
    /// Rejects a non-finite or negative gap.
    pub fn row(required: P, gap: f32, children: Vec<Self>) -> crate::Result<Self> {
        Self::group(required, Axis::Row, gap, children)
    }

    /// Place admitted children from top to bottom, with gaps only between them.
    ///
    /// # Errors
    /// Rejects a non-finite or negative gap.
    pub fn column(required: P, gap: f32, children: Vec<Self>) -> crate::Result<Self> {
        Self::group(required, Axis::Column, gap, children)
    }

    fn group(required: P, axis: Axis, gap: f32, children: Vec<Self>) -> crate::Result<Self> {
        if !gap.is_finite() || gap < 0.0 {
            return Err(crate::Error::Config(
                "element gap must be finite and nonnegative".into(),
            ));
        }
        Ok(Self {
            required,
            node: Node::Group {
                axis,
                gap,
                children,
            },
        })
    }
}

impl<P: Permission> PermissionBound for ElementTree<P> {
    type Required = P;
    fn required_permission(&self) -> P {
        self.required
    }
}

impl<P: Permission> Screen for ElementTree<P> {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
        let Some(stamp) = cx.authority_stamp() else {
            return;
        };
        let available = ui.available_size();
        let Some(mut plan) = self.prepare(available, cx, stamp) else {
            return;
        };
        if !plan.validate(cx, stamp) {
            ui.ctx().request_repaint();
            return;
        }
        let (rect, _) = ui.allocate_exact_size(plan.size, egui::Sense::hover());
        if !plan.paint(ui, cx, rect, stamp, ui.scope_id().with("fairing.elements")) {
            ui.ctx().request_repaint();
        }
    }
}

struct Plan<'tree, P: Permission> {
    layout: LayoutToken<P>,
    size: Vec2,
    node: PlanNode<'tree, P>,
}
enum PlanNode<'tree, P: Permission> {
    Leaf(&'tree mut ElementHandle<P>),
    Group(Vec<ChildPlan<'tree, P>>),
}
struct ChildPlan<'tree, P: Permission> {
    index: usize,
    offset: Vec2,
    plan: Plan<'tree, P>,
}

struct PainterElement<F> {
    size: Vec2,
    paint: fairing_widgets::kernel::Callback<F>,
}
impl<F: FnMut(&mut egui::Ui, &mut Cx<'_>)> Element for PainterElement<F> {
    fn measure(&mut self, available: Vec2, _: &mut Cx<'_>) -> Vec2 {
        if valid_size(self.size) {
            self.size.min(available)
        } else {
            Vec2::ZERO
        }
    }
    fn paint(&mut self, ui: &mut egui::Ui, cx: &mut Cx<'_>) {
        self.paint
            .by_mut()
            .call2(cx.security(), ui, cx)
            .unwrap_or_default();
    }
}

/// Adapt a closure to the mandatory element contract using an explicit key.
/// The library owns when measurement/painting occur after registration.
pub fn element<P: Permission, F: FnMut(&mut egui::Ui, &mut Cx<'_>) + 'static>(
    required: P,
    size: Vec2,
    paint: fairing_widgets::kernel::Callback<F>,
) -> ElementTree<P> {
    ElementTree::leaf(required, PainterElement { size, paint })
}

fn valid_size(size: Vec2) -> bool {
    size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0
}
