//! Per-call authorization for the built-in controls.
//! A standalone control has public access. Protected shell callbacks install
//! their live authority chain for the synchronous duration of the callback.
//! This also covers controls built with a hand-made `WidgetCx` on that thread.

use crate::widgets::{
    BigButton, Checkbox, Chip, ChipRow, CountBadge, Dropdown, FeatureCard, IconButton, Keys,
    ListRow, MediaCard, Meter, NumberField, PatternPad, PinPad, ProgressBar, ProgressRing, Radio,
    RadioGroup, SegmentedControl, StatusLamp, Stepper, Switch, TextField, TouchSlider, Unroll,
    WheelPicker,
};
use std::cell::Cell;

/// A live authorization predicate. A protected context borrows this exact
/// object and cannot outlive it. Only its active scope grants execution.
pub struct Policy<'a> {
    check: &'a dyn Fn() -> bool,
}

impl<'a> Policy<'a> {
    /// Bind the live decision for this callback.
    pub fn new(check: &'a dyn Fn() -> bool) -> Self {
        Self { check }
    }

    /// Borrow this policy for widget and primitive calls.
    #[must_use]
    pub fn context(&self) -> ProtectedContext<'_> {
        ProtectedContext { policy: self }
    }
}

/// Proof of binding to a particular live policy. This is not an approval.
/// Every dispatch checks the active scope and its ancestors again.
#[derive(Clone, Copy)]
pub struct ProtectedContext<'a> {
    policy: &'a Policy<'a>,
}

impl<'a> ProtectedContext<'a> {
    /// Pass the binding to the common per-operation gate.
    #[must_use]
    pub fn security(self) -> SecurityContext<'a> {
        SecurityContext {
            policy: Some(self.policy),
        }
    }
}

/// Required authority for a single UI operation. No default or implicit grant.
///
/// ```compile_fail
/// let _: fairing_widgets::kernel::SecurityContext<'_> = Default::default();
/// ```
/// ```compile_fail
/// fn raw(ctx: &egui::Context) {
///     fairing_widgets::drag::claim(ctx);
/// }
/// ```
#[derive(Clone, Copy)]
pub struct SecurityContext<'a> {
    policy: Option<&'a Policy<'a>>,
}

impl SecurityContext<'static> {
    /// Explicit public access for standalone widgets and shell-owned UI.
    /// All active restrictions still apply, including to a prebuilt context.
    #[must_use]
    pub const fn public() -> Self {
        Self { policy: None }
    }
}

struct Scope<'a> {
    policy: &'a Policy<'a>,
    parent: Option<&'a Scope<'a>>,
}

scoped_tls_hkt::scoped_thread_local!(static POLICY: for<'a> &'a Scope<'a>);
std::thread_local! { static CHECKING: Cell<bool> = const { Cell::new(false) }; }

/// Narrow access for this synchronous invocation, including nested callbacks.
#[doc(hidden)]
pub fn restrict<T, R>(
    policy: &Policy<'_>,
    context: T,
    run: Callback<impl FnOnce(T) -> R>,
) -> Option<R> {
    if POLICY.is_set() {
        POLICY.with(|parent| {
            POLICY.set(
                &Scope {
                    policy,
                    parent: Some(parent),
                },
                || run.call1(policy.context().security(), context),
            )
        })
    } else {
        POLICY.set(
            &Scope {
                policy,
                parent: None,
            },
            || run.call1(policy.context().security(), context),
        )
    }
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        CHECKING.set(false);
    }
}

fn admits(security: SecurityContext<'_>, scope: Option<&Scope<'_>>) -> bool {
    if let Some(required) = security.policy {
        if !scope.is_some_and(|current| std::ptr::eq(current.policy, required)) {
            return false;
        }
    }
    let mut cursor = scope;
    while let Some(current) = cursor {
        if !(current.policy.check)() {
            return false;
        }
        cursor = current.parent;
    }
    true
}

fn allowed(security: SecurityContext<'_>) -> bool {
    if CHECKING.replace(true) {
        return false;
    }
    let _reset = Reset;
    if POLICY.is_set() {
        POLICY.with(|current| admits(security, Some(current)))
    } else {
        admits(security, None)
    }
}

mod sealed {
    pub trait Sealed {}
}

/// One exact receiver and operation. Only the kernel constructs this pair.
/// It cannot be cloned, retargeted, or supplied by a downstream caller.
///
/// ```compile_fail
/// use fairing_widgets::kernel::Approved;
/// let _ = Approved { target: (), operation: |()| () };
/// ```
pub struct Approved<T, F> {
    target: T,
    operation: F,
}

/// Built-in controls consume approval exactly once. No public unchecked
/// implementation hook is available.
///
/// ```compile_fail
/// use fairing_widgets::kernel::FairingElement;
/// struct Foreign;
/// impl FairingElement for Foreign {}
/// ```
pub trait FairingElement: sealed::Sealed + Sized {
    /// Execute the operation already bound by the kernel.
    fn execute<R, F: FnOnce(Self) -> R>(approval: Approved<Self, F>) -> R {
        (approval.operation)(approval.target)
    }
}
impl<T: sealed::Sealed> FairingElement for T {}
impl<T: FairingElement> sealed::Sealed for &T {}
impl<T: FairingElement> sealed::Sealed for &mut T {}
impl<T: Copy + PartialEq> sealed::Sealed for crate::icons::ParamFade<T> {}
impl<F> sealed::Sealed for crate::widgets::PainterSlot<F> {}
pub(crate) struct Primitive;
macro_rules! controls { ($($ty:ty),*) => { $(impl sealed::Sealed for $ty {})* } }
controls!(
    Primitive,
    Keys,
    crate::icons::IconSet,
    crate::fonts::FontSet,
    crate::theme::Theme,
    crate::WidgetCx<'_>,
    BigButton,
    IconButton,
    ListRow,
    Radio,
    Unroll,
    Checkbox<'_>,
    Chip<'_>,
    ChipRow<'_>,
    CountBadge<'_>,
    Dropdown<'_>,
    FeatureCard<'_>,
    MediaCard<'_>,
    Meter<'_>,
    NumberField<'_>,
    PatternPad<'_>,
    PinPad<'_>,
    ProgressBar<'_>,
    ProgressRing<'_>,
    RadioGroup<'_>,
    SegmentedControl<'_>,
    StatusLamp<'_>,
    Stepper<'_>,
    Switch<'_>,
    TextField<'_>,
    TouchSlider<'_>,
    WheelPicker<'_>
);

// Private issuance is the only constructor, including for the generic helpers.
fn approve<T: FairingElement, A>(
    security: SecurityContext<'_>,
    target: T,
    operation: A,
) -> Result<Approved<T, A>, A> {
    if !allowed(security) {
        return Err(operation);
    }
    Ok(Approved { target, operation })
}

pub(crate) fn dispatch<T: FairingElement, R, F: FnOnce(T) -> R>(
    security: SecurityContext<'_>,
    target: T,
    operation: F,
) -> Option<R> {
    let approval = approve(security, target, operation).ok()?;
    Some(T::execute(approval))
}

/// Opaque callback. Binding an operation does not grant permission to run it.
///
/// ```compile_fail,E0618
/// let callback = fairing_widgets::kernel::Callback::new(|x: u8| x);
/// callback(1);
/// ```
pub struct Callback<F>(F);
impl<F> sealed::Sealed for Callback<F> {}

/// Type-erased checked callback over a value.
pub type ValueCallback<'a, A, R> = Callback<Box<dyn Fn(A) -> R + 'a>>;
/// Type-erased checked callback over a short-lived borrow.
pub type BorrowCallback<'a, A, R> = Callback<Box<dyn Fn(&A) -> R + 'a>>;

impl<F> Callback<F> {
    /// Keep the operation private until the kernel approves a call.
    #[must_use]
    pub const fn new(operation: F) -> Self {
        Self(operation)
    }

    /// Borrow a reusable callback. Each borrow still needs its own approval.
    #[must_use]
    pub fn by_mut(&mut self) -> Callback<&mut F> {
        Callback(&mut self.0)
    }

    /// Borrow a shared callback for a single checked operation.
    #[must_use]
    pub fn by_ref(&self) -> Callback<&F> {
        Callback(&self.0)
    }

    /// Erase the concrete type of a stored value callback without releasing it.
    #[must_use]
    pub fn boxed<'a, A, R>(self) -> ValueCallback<'a, A, R>
    where
        F: Fn(A) -> R + 'a,
    {
        Callback(Box::new(self.0))
    }

    /// Erase a callback accepting short-lived borrows.
    #[must_use]
    pub fn boxed_ref<'a, A, R>(self) -> BorrowCallback<'a, A, R>
    where
        F: Fn(&A) -> R + 'a,
    {
        Callback(Box::new(self.0))
    }

    /// Consume the bound callback. Denial returns `None` without calling it.
    pub fn call1<A, R>(self, security: SecurityContext<'_>, a: A) -> Option<R>
    where
        F: FnOnce(A) -> R,
    {
        dispatch(security, self, |op| (op.0)(a))
    }

    /// Check the live policy for this pair of arguments.
    pub fn call2<A, B, R>(self, security: SecurityContext<'_>, a: A, b: B) -> Option<R>
    where
        F: FnOnce(A, B) -> R,
    {
        dispatch(security, self, |op| (op.0)(a, b))
    }

    /// Check the live policy for this triple of arguments.
    pub fn call3<A, B, C, R>(self, security: SecurityContext<'_>, a: A, b: B, c: C) -> Option<R>
    where
        F: FnOnce(A, B, C) -> R,
    {
        dispatch(security, self, |op| (op.0)(a, b, c))
    }
}

/// Run a synchronous host operation in the current policy chain. Outside
/// protected code only the standalone policy applies. A reentrant check denies.
pub fn scoped<A, R>(callback: Callback<impl FnOnce(A) -> R>, arg: A) -> Option<R> {
    if POLICY.is_set() {
        POLICY.with(|scope| callback.call1(scope.policy.context().security(), arg))
    } else {
        callback.call1(SecurityContext::public(), arg)
    }
}

/// Run a synchronous host operation in the current policy chain. Outside
/// protected code only the standalone policy applies. A reentrant check denies.
pub fn scoped2<A, B, R>(callback: Callback<impl FnOnce(A, B) -> R>, arg: A, b: B) -> Option<R> {
    if POLICY.is_set() {
        POLICY.with(|scope| callback.call2(scope.policy.context().security(), arg, b))
    } else {
        callback.call2(SecurityContext::public(), arg, b)
    }
}

/// Run a synchronous host operation in the current policy chain. Outside
/// protected code only the standalone policy applies. A reentrant check denies.
pub fn scoped3<A, B, C, R>(
    callback: Callback<impl FnOnce(A, B, C) -> R>,
    arg: A,
    b: B,
    c: C,
) -> Option<R> {
    if POLICY.is_set() {
        POLICY.with(|scope| callback.call3(scope.policy.context().security(), arg, b, c))
    } else {
        callback.call3(SecurityContext::public(), arg, b, c)
    }
}

/// Arguments of one render call. Only the kernel binds them to the receiver.
pub struct Frame<'ui, 'cx, 'resources> {
    ui: &'ui mut egui::Ui,
    cx: &'cx mut crate::WidgetCx<'resources>,
}

impl<'ui, 'cx, 'resources, W: Control> Approved<W, Frame<'ui, 'cx, 'resources>> {
    pub(crate) fn into_frame(self) -> (W, &'ui mut egui::Ui, &'cx mut crate::WidgetCx<'resources>) {
        (self.target, self.operation.ui, self.operation.cx)
    }
}

/// An inert result for a denied request. Receives only a disabled response.
#[doc(hidden)]
pub trait ControlOutput: Sized {
    /// Construct an empty result without running the control.
    fn denied(response: egui::Response) -> Self;
}

/// A built-in control can only render its own approved receiver and arguments.
///
/// ```compile_fail
/// use fairing_widgets::{kernel::Control, widgets::BigButton};
/// BigButton::render(BigButton::new("unapproved"));
/// ```
pub trait Control: FairingElement {
    /// Result returned to the UI.
    type Output: ControlOutput;

    /// Consume a single invocation. The caller cannot substitute a receiver or UI.
    fn render(approval: Approved<Self, Frame<'_, '_, '_>>) -> Self::Output;
}

/// Request one control invocation. The kernel binds the exact control, UI and resources.
///
/// ```compile_fail
/// use fairing_widgets::{WidgetCx, widgets::show};
/// fn raw(ui: &mut egui::Ui, cx: &mut WidgetCx<'_>) {
///     show(egui::Button::new("raw"), ui, cx);
/// }
/// ```
pub fn show<W: Control>(widget: W, ui: &mut egui::Ui, cx: &mut crate::WidgetCx<'_>) -> W::Output {
    match approve(cx.security, widget, Frame { ui, cx }) {
        Ok(approval) => W::render(approval),
        Err(frame) => W::Output::denied(denied(frame.ui)),
    }
}

// No UI registration, input read, layout allocation or paint on rejection.
pub(crate) fn denied(ui: &egui::Ui) -> egui::Response {
    egui::Response {
        ctx: ui.ctx().clone(),
        layer_id: ui.layer_id(),
        id: ui.next_auto_id().with("fairing.denied"),
        rect: egui::Rect::NOTHING,
        interact_rect: egui::Rect::NOTHING,
        sense: egui::Sense::empty(),
        flags: egui::response::Flags::empty(),
        interact_pointer_pos_or_nan: egui::Pos2::NAN,
        intrinsic_size_or_nan: egui::Vec2::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_calls_require_the_exact_live_scope() {
        let live = Cell::new(true);
        let check = || live.get();
        let policy = Policy::new(&check);
        let other = Policy::new(&check);
        let invoke = || dispatch(policy.context().security(), Primitive, |_| 1);
        assert_eq!(invoke(), None);
        restrict(&other, (), Callback::new(|()| assert_eq!(invoke(), None)));
        restrict(
            &policy,
            (),
            Callback::new(|()| {
                assert_eq!(invoke(), Some(1));
                live.set(false);
                assert_eq!(invoke(), None);
                let public = SecurityContext::public();
                assert_eq!(dispatch(public, Primitive, |_| 1), None);
            }),
        );
        live.set(true);
        assert_eq!(invoke(), None);
    }

    #[test]
    fn nesting_cannot_replace_the_parent_or_reuse_a_previous_decision() {
        let live = Cell::new(true);
        let invoke = || dispatch(SecurityContext::public(), Primitive, |_| true);
        restrict(
            &Policy::new(&|| live.get()),
            (),
            Callback::new(|()| {
                assert_eq!(invoke(), Some(true));
                restrict(
                    &Policy::new(&|| {
                        live.set(false);
                        true
                    }),
                    (),
                    Callback::new(|()| assert_eq!(invoke(), None)),
                );
                assert_eq!(invoke(), None);
            }),
        );
        assert_eq!(invoke(), Some(true));
    }

    #[test]
    #[expect(clippy::panic, reason = "exercise unwinding through both scope guards")]
    fn policy_reentry_is_denied_and_unwind_restores_the_previous_scope() {
        let invoke = || dispatch(SecurityContext::public(), Primitive, |_| 42);
        let live = Cell::new(true);
        restrict(
            &Policy::new(&|| live.get()),
            (),
            Callback::new(|()| {
                live.set(false);
                let panic = std::panic::catch_unwind(|| {
                    restrict(
                        &Policy::new(&|| {
                            assert_eq!(invoke(), None);
                            panic!("unexpected observer failure")
                        }),
                        (),
                        Callback::new(|()| invoke()),
                    )
                });
                assert!(panic.is_err());
                assert_eq!(invoke(), None);
            }),
        );
        assert_eq!(invoke(), Some(42));
    }

    #[test]
    fn a_crossfade_rechecks_between_draws() {
        use crate::icons::{parametric::ParamStyle, ParamFade};
        use std::time::{Duration, Instant};
        let mut fade = ParamFade::new(0u8, Duration::from_millis(120));
        let now = Instant::now();
        fade.set(1, now);
        let calls = Cell::new(0);
        restrict(
            &Policy::new(&|| calls.get() == 0),
            (),
            Callback::new(|()| {
                fade.paint(
                    now + Duration::from_millis(60),
                    &ParamStyle {
                        color: egui::Color32::WHITE,
                        muted: egui::Color32::GRAY,
                        danger: egui::Color32::RED,
                        stroke_px: 1.0,
                    },
                    Callback::new(|_, _: &ParamStyle| calls.set(calls.get() + 1)),
                    crate::kernel::SecurityContext::public(),
                );
            }),
        );
        assert_eq!(calls.get(), 1);
    }
    #[test]
    fn scoped_callbacks_check_each_call_and_reject_revoked_ancestors() {
        let live = Cell::new(true);
        let calls = Cell::new(0);
        let mut pair = Callback::new(|a: usize, b: usize| {
            calls.set(calls.get() + 1);
            a + b
        });
        let triple = Callback::new(|a: usize, b: usize, c: usize| {
            calls.set(calls.get() + 1);
            a + b + c
        });
        let result = restrict(
            &Policy::new(&|| live.get()),
            (),
            Callback::new(|()| {
                restrict(
                    &Policy::new(&|| true),
                    (),
                    Callback::new(|()| {
                        assert_eq!(super::scoped2(pair.by_mut(), 1, 2), Some(3));
                        assert_eq!(super::scoped3(triple.by_ref(), 1, 2, 3), Some(6));
                        live.set(false);
                        assert_eq!(super::scoped2(pair.by_mut(), 1, 2), None);
                        assert_eq!(super::scoped3(triple.by_ref(), 1, 2, 3), None);
                    }),
                )
            }),
        );
        assert_eq!(result, Some(Some(())));
        assert_eq!(calls.get(), 2);
    }
}
