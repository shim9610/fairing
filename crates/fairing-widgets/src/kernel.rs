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

scoped_tls_hkt::scoped_thread_local!(static POLICY: for<'a> &'a dyn Fn() -> bool);
std::thread_local! { static CHECKING: Cell<bool> = const { Cell::new(false) }; }

/// Add a restriction for this synchronous invocation. Nesting can only
/// narrow access. No policy reference escapes, including during unwinding.
#[doc(hidden)]
pub fn restrict<T, R>(policy: &dyn Fn() -> bool, context: T, run: impl FnOnce(T) -> R) -> R {
    if POLICY.is_set() {
        POLICY.with(|parent| POLICY.set(&|| policy() && parent(), || run(context)))
    } else {
        POLICY.set(policy, || run(context))
    }
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        CHECKING.set(false);
    }
}

fn allowed() -> bool {
    if CHECKING.replace(true) {
        return false;
    }
    let _reset = Reset;
    !POLICY.is_set() || POLICY.with(|check| check())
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
fn approve<T: FairingElement, A>(target: T, operation: A) -> Result<Approved<T, A>, A> {
    if !allowed() {
        return Err(operation);
    }
    Ok(Approved { target, operation })
}

pub(crate) fn dispatch<T: FairingElement, R, F: FnOnce(T) -> R>(
    target: T,
    operation: F,
) -> Option<R> {
    let approval = approve(target, operation).ok()?;
    Some(T::execute(approval))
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
    match approve(widget, Frame { ui, cx }) {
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
    fn nesting_cannot_replace_the_parent_or_reuse_a_previous_decision() {
        let live = Cell::new(true);
        let invoke = || dispatch(Primitive, |_| true);
        restrict(&|| live.get(), (), |()| {
            assert_eq!(invoke(), Some(true));
            restrict(
                &|| {
                    live.set(false);
                    true
                },
                (),
                |()| assert_eq!(invoke(), None),
            );
            assert_eq!(invoke(), None);
        });
        assert_eq!(invoke(), Some(true));
    }

    #[test]
    #[expect(clippy::panic, reason = "exercise unwinding through both scope guards")]
    fn policy_reentry_is_denied_and_unwind_restores_the_previous_scope() {
        let invoke = || dispatch(Primitive, |_| 42);
        restrict(&|| false, (), |()| {
            let panic = std::panic::catch_unwind(|| {
                restrict(
                    &|| {
                        assert_eq!(invoke(), None);
                        panic!("unexpected observer failure")
                    },
                    (),
                    |()| invoke(),
                )
            });
            assert!(panic.is_err());
            assert_eq!(invoke(), None);
        });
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
        restrict(&|| calls.get() == 0, (), |()| {
            fade.paint(
                now + Duration::from_millis(60),
                &ParamStyle {
                    color: egui::Color32::WHITE,
                    muted: egui::Color32::GRAY,
                    danger: egui::Color32::RED,
                    stroke_px: 1.0,
                },
                |_, _| calls.set(calls.get() + 1),
            );
        });
        assert_eq!(calls.get(), 1);
    }
}
