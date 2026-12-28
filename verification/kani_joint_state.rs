//! Joint shell state against an independent specification, on verbatim production bodies.
//!
//! `joint_state.py` replaces each marker comment (file, enclosing scope, item) with that item's exact
//! source. Everything else here is a declaration the bodies need, or the specification.
//! Geometry is havoced: every distance, product and spring coefficient is an arbitrary value,
//! so no result below depends on where a widget is or how far an animation has moved. The one
//! exception is `split::geometry`, which is about where the panes are.
#![allow(dead_code, unused_variables, unused_mut, unused_imports, clippy::all)]

pub use std::time::Duration;

pub const SHELL_UI: u8 = 0;
pub fn once<F>(f: F) -> F {
    f
}
pub fn any_duration() -> Duration {
    let secs: u64 = kani::any();
    let nanos: u32 = kani::any();
    kani::assume(secs < 1 << 40 && nanos < 1_000_000_000);
    Duration::new(secs, nanos)
}
/// A length on a screen: finite, and far beyond any display.
pub fn any_length() -> f32 {
    let length = kani::any();
    kani::assume((-1e9..=1e9).contains(&length));
    length
}
/// The shell's clock, in nanoseconds: `std`'s has no arbitrary value.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, kani::Arbitrary)]
pub struct Instant(u64);
impl Instant {
    pub fn saturating_duration_since(&self, other: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(other.0))
    }
}

pub mod egui {
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Pos2 {
        pub x: f32,
        pub y: f32,
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Vec2 {
        pub x: f32,
        pub y: f32,
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Rect {
        pub min: Pos2,
        pub max: Pos2,
    }
    impl Rect {
        pub const NOTHING: Self = Self {
            min: Pos2 { x: 0.0, y: 0.0 },
            max: Pos2 { x: 0.0, y: 0.0 },
        };
        pub fn contains(&self, _: Pos2) -> bool {
            kani::any()
        }
    }
    impl Vec2 {
        pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
        pub fn new(x: f32, y: f32) -> Self {
            Self { x, y }
        }
        pub fn dot(self, _: Self) -> f32 {
            kani::any()
        }
        pub fn length(self) -> f32 {
            kani::any()
        }
    }
    impl std::ops::Sub for Pos2 {
        type Output = Vec2;
        fn sub(self, _: Self) -> Vec2 {
            kani::any()
        }
    }
    impl std::ops::Sub for Vec2 {
        type Output = Vec2;
        fn sub(self, _: Self) -> Vec2 {
            kani::any()
        }
    }
    impl std::ops::Mul<f32> for Vec2 {
        type Output = Vec2;
        fn mul(self, _: f32) -> Vec2 {
            kani::any()
        }
    }
    pub enum Event {
        PointerButton { pos: Pos2, pressed: bool },
        Other,
    }
    /// The frame's pointer, and what an on-screen keyboard capturing it reports instead.
    #[derive(Clone, Copy, kani::Arbitrary)]
    pub struct Pointer {
        pub down: bool,
        pub pressed: bool,
        pub released: bool,
        pub pos: Option<Pos2>,
        pub velocity: Vec2,
    }
    impl Pointer {
        pub fn primary_down(&self) -> bool {
            self.down
        }
        pub fn primary_pressed(&self) -> bool {
            self.pressed
        }
        pub fn primary_released(&self) -> bool {
            self.released
        }
        pub fn interact_pos(&self) -> Option<Pos2> {
            self.pos
        }
        pub fn velocity(&self) -> Vec2 {
            self.velocity
        }
    }
    #[derive(Clone, Copy, kani::Arbitrary)]
    pub struct InputState {
        pub pointer: Pointer,
        pub stable_dt: f32,
    }
    #[derive(Clone, Copy, kani::Arbitrary)]
    pub struct Context {
        pub input: InputState,
        pub keyboard: Option<Option<Pos2>>,
    }
    impl Context {
        pub fn input<R>(&self, read: impl FnOnce(&InputState) -> R) -> R {
            read(&self.input)
        }
    }
}
pub mod drag {
    pub fn press_point(_: &crate::egui::InputState, _: u8) -> Option<crate::egui::Pos2> {
        kani::any()
    }
}

pub mod motion {
    use super::Duration;
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Easing;
    impl Easing {
        pub fn apply(self, _: f32) -> f32 {
            kani::any()
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub struct Tween { */
    impl Tween {
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl Tween { :: pub fn secs( */
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct Spring;
    #[derive(kani::Arbitrary)]
    pub struct SpringCoefficients {
        pub x_from_x0: f32,
        pub x_from_v0: f32,
        pub v_from_x0: f32,
        pub v_from_v0: f32,
    }
    impl Spring {
        pub fn coefficients(&self, _: f32) -> SpringCoefficients {
            kani::any()
        }
    }
    pub trait Lerp: Copy + PartialEq + std::fmt::Debug {
        const ZERO: Self;
        fn lerp(a: Self, b: Self, t: f32) -> Self;
        fn add(self, other: Self) -> Self;
        fn sub(self, other: Self) -> Self;
        fn scale(self, k: f32) -> Self;
        fn magnitude(self) -> f32;
    }
    impl Lerp for f32 {
        const ZERO: Self = 0.0;
        fn lerp(_: Self, _: Self, _: f32) -> Self {
            kani::any()
        }
        fn add(self, _: Self) -> Self {
            kani::any()
        }
        fn sub(self, _: Self) -> Self {
            kani::any()
        }
        fn scale(self, _: f32) -> Self {
            kani::any()
        }
        fn magnitude(self) -> f32 {
            kani::any()
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub enum Mode<T: Lerp> { */
    #[derive(Clone, Copy, PartialEq, Debug)]
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub struct Animated<T: Lerp = f32> { */
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub const MAX_DT: */
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub const SETTLE_DISTANCE: */
    /*@ crates/fairing-widgets/src/motion/mod.rs :: :: pub const SETTLE_VELOCITY: */
    impl<T: Lerp> Animated<T> {
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn new( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn to( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn drag( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn release( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn release_scaled( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn snap( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn tick( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn value( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn target( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn mode( */
        /*@ crates/fairing-widgets/src/motion/mod.rs :: impl<T: Lerp> Animated<T> { :: pub fn is_animating( */
    }
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub struct RubberBand;
    impl RubberBand {
        pub fn apply(&self, _: f32, _: f32, _: f32) -> f32 {
            kani::any()
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    /*@ crates/fairing-widgets/src/motion/drag.rs :: :: pub struct DragSpring { */
    impl DragSpring {
        /*@ crates/fairing-widgets/src/motion/drag.rs :: impl DragSpring { :: pub fn release( */
        /*@ crates/fairing-widgets/src/motion/drag.rs :: impl DragSpring { :: pub fn to( */
        /*@ crates/fairing-widgets/src/motion/drag.rs :: impl DragSpring { :: pub fn snap( */
        /*@ crates/fairing-widgets/src/motion/drag.rs :: impl DragSpring { :: pub fn tick( */
        /*@ crates/fairing-widgets/src/motion/drag.rs :: impl DragSpring { :: pub fn is_animating( */
    }

    #[derive(Clone, Copy)]
    pub struct ShadeTokens {
        pub spring: Spring,
    }
    #[derive(Clone, Copy)]
    pub struct MotionTokens {
        pub reduce: bool,
        pub spring: Spring,
        pub shade: ShadeTokens,
        pub toast_in: Tween,
        pub toast_out: Tween,
        pub overview_in: Tween,
        pub overview_throw: Tween,
        pub panes_enter: Tween,
        pub panes_leave: Tween,
        pub panes_even: Tween,
        pub osk_show: Tween,
        pub osk_hide: Tween,
        pub osk_hide_debounce: Duration,
    }
    pub fn any_tween() -> Tween {
        Tween {
            duration: super::any_duration(),
            easing: Easing,
        }
    }
    pub fn any_tokens() -> MotionTokens {
        MotionTokens {
            reduce: kani::any(),
            spring: Spring,
            shade: ShadeTokens { spring: Spring },
            toast_in: any_tween(),
            toast_out: any_tween(),
            overview_in: any_tween(),
            overview_throw: any_tween(),
            panes_enter: any_tween(),
            panes_leave: any_tween(),
            panes_even: any_tween(),
            osk_show: any_tween(),
            osk_hide: any_tween(),
            osk_hide_debounce: super::any_duration(),
        }
    }
    pub fn any_animated() -> Animated<f32> {
        let mode = match kani::any::<u8>() % 4 {
            0 => Mode::Idle,
            1 => Mode::Dragging,
            2 => Mode::Tween {
                from: kani::any(),
                elapsed: kani::any(),
                tween: any_tween(),
            },
            _ => Mode::Spring {
                x0: kani::any(),
                v0: kani::any(),
                elapsed: kani::any(),
                spring: Spring,
            },
        };
        Animated {
            current: super::any_length(),
            target: super::any_length(),
            velocity: kani::any(),
            mode,
            settle_scale: kani::any(),
        }
    }
    pub fn any_drag_spring() -> DragSpring {
        DragSpring {
            anim: any_animated(),
            start: kani::any(),
            min: kani::any(),
            max: kani::any(),
            band: RubberBand,
        }
    }

    /// Every way of starting a tween either leaves it running or has already landed.
    #[kani::proof]
    fn a_started_tween_runs_or_has_landed() {
        let mut a = any_animated();
        let (target, tween): (f32, _) = (kani::any(), any_tween());
        a.to(target, tween);
        assert_eq!(a.is_animating(), !tween.duration.is_zero());
        assert_eq!(a.target.to_bits(), target.to_bits());
        if !a.is_animating() {
            assert!(matches!(a.mode, Mode::Idle));
            assert_eq!(a.current.to_bits(), target.to_bits());
        }
    }

    /// A tween starts with no time spent.
    #[kani::proof]
    fn a_started_tween_has_spent_no_time() {
        let mut a = any_animated();
        let (target, tween): (f32, _) = (kani::any(), any_tween());
        a.to(target, tween);
        if let Mode::Tween { elapsed, .. } = a.mode {
            assert!(elapsed == 0.0);
        }
    }

    /// A tween that goes on has spent no less time than before, whatever the step: not a
    /// number, negative and infinite ones included. With the harness above, the time a tween
    /// has spent is never below zero and never not a number; no other statement makes a tween.
    #[kani::proof]
    fn a_running_tween_loses_no_time() {
        let mut a = any_animated();
        let (Mode::Tween { elapsed, tween, .. }, dt) = (a.mode, kani::any::<f32>()) else {
            return;
        };
        kani::assume(tween.duration <= Duration::from_secs(3600));
        kani::assume(elapsed >= 0.0);
        if a.tick(dt) {
            let Mode::Tween { elapsed: next, .. } = a.mode else {
                panic!("a tween changed kind");
            };
            assert!(next >= elapsed);
        }
    }

    /// `tick` reports motion exactly as `is_animating` does, and motion ends only on the target.
    #[kani::proof]
    fn motion_ends_only_on_its_target() {
        let mut a = any_animated();
        let was = a.is_animating();
        let moving = a.tick(kani::any());
        assert_eq!(moving, a.is_animating());
        assert!(was || !moving);
        if was && !moving {
            assert_eq!(a.current.to_bits(), a.target.to_bits());
        }
    }

    /// A tween of up to an hour that has spent no time below zero advances by at least half of
    /// each step of a millisecond or more, as the motion system clamps it, or ends. A tween goes
    /// on only while the time spent is below its duration, so it ends within
    /// `2 * duration / min(dt, MAX_DT)` ticks.
    #[kani::proof]
    fn a_running_tween_makes_bounded_progress() {
        let mut a = any_animated();
        let (Mode::Tween { elapsed, tween, .. }, dt) = (a.mode, kani::any::<f32>()) else {
            return;
        };
        kani::assume(tween.duration <= Duration::from_secs(3600));
        kani::assume(elapsed >= 0.0);
        kani::assume((0.001..=1.0).contains(&dt));
        if a.tick(dt) {
            let Mode::Tween { elapsed: next, .. } = a.mode else {
                panic!("a tween changed kind");
            };
            assert!(f64::from(next) - f64::from(elapsed) >= f64::from(dt.min(MAX_DT)) * 0.5);
        }
    }
}

pub mod shade {
    use super::motion::*;
    use super::Instant;
    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    /*@ crates/fairing/src/overlay/shade.rs :: :: pub enum OverlayState { */
    /*@ crates/fairing/src/overlay/shade.rs :: :: pub struct Shade { */
    impl Shade {
        /*@ crates/fairing/src/overlay/shade.rs :: impl Shade { :: pub fn is_closed( */
        /*@ crates/fairing/src/overlay/shade.rs :: impl Shade { :: pub fn close( */
        /*@ crates/fairing/src/overlay/shade.rs :: impl Shade { :: fn settle( */
        /*@ crates/fairing/src/overlay/shade.rs :: impl Shade { :: pub(crate) fn settle_to( */
        /*@ crates/fairing/src/overlay/shade.rs :: impl Shade { :: pub fn tick( */
        pub fn state(&self) -> OverlayState {
            self.state
        }
    }
    pub struct Overlay {
        pub shade: Shade,
    }
    impl Overlay {
        /*@ crates/fairing/src/overlay/transitions.rs :: impl Overlay { :: pub fn is_closed( */
        /*@ crates/fairing/src/overlay/transitions.rs :: impl Overlay { :: pub(crate) fn close( */
    }
    pub struct OverlaySlot(pub Overlay);
    impl OverlaySlot {
        /*@ crates/fairing/src/shell/slots.rs :: mod with_overlay { >> impl OverlaySlot { :: pub(crate) fn is_closed( */
        /*@ crates/fairing/src/shell/slots.rs :: mod with_overlay { >> impl OverlaySlot { :: pub(crate) fn close( */
    }
    pub fn any_slot() -> OverlaySlot {
        OverlaySlot(Overlay {
            shade: Shade {
                y: any_drag_spring(),
                state: kani::any(),
                height: kani::any(),
                peek_until: kani::any(),
                detent: kani::any(),
                open_at: kani::any(),
                close: kani::any::<bool>().then(any_tween),
                spring: Spring,
            },
        })
    }

    /// A closing shade is closed on the first tick its value stops moving, and never reopens.
    #[kani::proof]
    fn a_closing_shade_closes_when_it_stops() {
        let mut slot = any_slot();
        slot.close(&any_tokens());
        let shade = &mut slot.0.shade;
        let moving = shade.tick(kani::any());
        match shade.state {
            OverlayState::Closed => {}
            OverlayState::Settling { opening: false } => assert!(moving),
            _ => panic!("closing led elsewhere"),
        }
    }
}

pub mod info {
    use super::egui::Rect;
    use super::motion::*;
    /*@ crates/fairing/src/desktop/info.rs :: :: pub(crate) struct IconInfo { */
    impl IconInfo {
        /*@ crates/fairing/src/desktop/info.rs :: impl IconInfo { :: pub(crate) fn close( */
        /*@ crates/fairing/src/desktop/info.rs :: impl IconInfo { :: pub(crate) fn drop_now( */
        /*@ crates/fairing/src/desktop/info.rs :: impl IconInfo { :: pub(crate) fn is_open( */
        /*@ crates/fairing/src/desktop/info.rs :: impl IconInfo { :: pub(crate) fn tick( */
        pub fn up(&self) -> bool {
            self.id.is_some() && !self.closing
        }
    }
    pub struct Desktop {
        pub info: IconInfo,
    }
    impl Desktop {
        /*@ crates/fairing/src/desktop/render.rs :: :: pub(crate) fn close_info( */
        /*@ crates/fairing/src/desktop/render.rs :: :: pub(crate) fn info_open( */
    }
    pub fn any_desktop() -> Desktop {
        Desktop {
            info: IconInfo {
                id: kani::any::<bool>().then(String::new),
                anchor: kani::any(),
                seen: kani::any(),
                t: any_animated(),
                closing: kani::any(),
                card: kani::any(),
            },
        }
    }

    /// A popover on its way out is gone on the first tick it stops moving.
    #[kani::proof]
    fn a_closing_popover_goes_when_it_stops() {
        let mut desktop = any_desktop();
        desktop.close_info(&any_tokens());
        assert!(!desktop.info_open());
        desktop.info.tick(kani::any());
        assert!(!desktop.info_open());
        assert!(desktop.info.id.is_none() || desktop.info.t.is_animating());
    }
}

pub mod prompt {
    use super::Instant;
    #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
    pub struct Gate(u8);
    #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
    pub struct LaunchAction(u8);
    #[derive(Clone, PartialEq, Debug, kani::Arbitrary)]
    /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) enum Purpose { */
    pub struct Open {
        pub purpose: Purpose,
        pub typed: bool,
    }
    impl Open {
        fn clear(&mut self) {
            self.typed = false;
        }
    }
    /*@ crates/fairing/src/access/prompt.rs :: :: struct Closing { */
    pub struct Prompt {
        pub open: Option<Open>,
        closing: Option<Closing>,
        pub request: Option<u64>,
    }
    impl Prompt {
        /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn is_open( */
        /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn is_lock_screen( */
        /*@ crates/fairing/src/access/prompt.rs :: :: pub(crate) fn close( */
        pub fn leaves_nothing_typed(&self) -> bool {
            self.request.is_none() && self.closing.as_ref().is_some_and(|c| !c.open.typed)
        }
    }
    pub fn any_prompt() -> Prompt {
        Prompt {
            open: kani::any::<bool>().then(|| Open {
                purpose: kani::any(),
                typed: kani::any(),
            }),
            closing: kani::any::<bool>().then(|| Closing {
                open: Open {
                    purpose: kani::any(),
                    typed: kani::any(),
                },
                at: kani::any(),
            }),
            request: kani::any(),
        }
    }
}

pub mod osk {
    use super::egui::{Context, Event, Pos2, Rect};
    use super::motion::*;
    use super::Instant;
    /// The keyboard owning the pointer: the gesture engine sees what it passes on instead.
    pub fn captured<R>(
        ctx: &Context,
        read: impl FnOnce((&[Event], Option<Pos2>, Rect)) -> R,
    ) -> Option<R> {
        let event = if kani::any() {
            Event::PointerButton {
                pos: kani::any(),
                pressed: kani::any(),
            }
        } else {
            Event::Other
        };
        ctx.keyboard.map(|down| read((&[event], down, kani::any())))
    }
    #[derive(Clone, Copy, PartialEq, kani::Arbitrary)]
    pub enum OskMode {
        Auto,
        Manual,
        Off,
    }
    /// The visibility fields; the called helpers write none of them (`stubs` in compiled_bindings.py).
    pub struct Osk {
        pub shown: bool,
        pub manual: bool,
        pub dismissed: Option<bool>,
        lost_focus_at: Option<Instant>,
        press_held_while_dismissed: bool,
        press_while_dismissed: bool,
        height: f32,
        y: Animated<f32>,
        press: Animated<f32>,
    }
    impl Osk {
        fn height_for(&self, _: f32) -> f32 {
            super::any_length()
        }
        fn invalidate_labels(&mut self) {}
        fn release_press(&mut self) {
            self.press.snap(0.0);
        }
        fn flush_composer(&mut self) {}
        fn pointer_edges(&self) -> (bool, bool) {
            kani::any()
        }
        pub fn revoke_edits(&mut self) {
            self.release_press();
        }
        /*@ crates/fairing/src/osk/mod.rs :: :: pub fn hide( */
        /*@ crates/fairing/src/osk/mod.rs :: :: pub fn update( */
        /*@ crates/fairing/src/osk/mod.rs :: :: pub fn is_shown( */
    }
    pub struct OskSlot(pub Osk);
    impl OskSlot {
        /*@ crates/fairing/src/shell/slots.rs :: mod with_osk { >> impl OskSlot { :: pub(crate) fn is_shown( */
        /*@ crates/fairing/src/shell/slots.rs :: mod with_osk { >> impl OskSlot { :: pub(crate) fn hide( */
    }
    pub fn any_slot() -> OskSlot {
        OskSlot(Osk {
            shown: kani::any(),
            manual: kani::any(),
            dismissed: kani::any(),
            lost_focus_at: kani::any(),
            press_held_while_dismissed: kani::any(),
            press_while_dismissed: kani::any(),
            height: super::any_length(),
            y: any_animated(),
            press: any_animated(),
        })
    }

    /// A keyboard put away is down on its next update, in every mode, focused or not.
    #[kani::proof]
    fn a_hidden_keyboard_is_down_on_the_next_update() {
        let mut slot = any_slot();
        slot.hide();
        slot.0.update(
            kani::any(),
            kani::any(),
            kani::any(),
            kani::any(),
            kani::any(),
            &any_tokens(),
        );
        assert!(!slot.is_shown());
    }
}

pub mod overview {
    use super::egui::{Pos2, Rect, Vec2};
    use super::motion::{Mode as Motion, *};
    pub type InstanceId = u8;
    pub struct DrawnCard;
    #[derive(Clone, Copy, PartialEq, kani::Arbitrary)]
    /*@ crates/fairing/src/workspace/overview.rs :: :: pub(crate) enum Mode { */
    #[derive(PartialEq)]
    /*@ crates/fairing/src/workspace/overview.rs :: :: pub(crate) enum Picked { */
    #[derive(kani::Arbitrary)]
    /*@ crates/fairing/src/workspace/overview.rs :: :: enum Drag { */
    /*@ crates/fairing/src/workspace/overview.rs :: :: struct DragEnd { */
    #[derive(Clone, Copy)]
    /*@ crates/fairing/src/workspace/overview.rs :: :: struct Throw { */
    #[derive(Default)]
    /*@ crates/fairing/src/workspace/overview.rs :: :: pub(crate) struct Ticked { */
    /*@ crates/fairing/src/workspace/overview.rs :: :: const THROW_DISTANCE: */
    /*@ crates/fairing/src/workspace/overview.rs :: :: pub(crate) struct Overview { */
    impl Overview {
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: pub(crate) fn open( */
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: pub(crate) fn go_back( */
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: pub(crate) fn is_returning( */
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: pub(crate) fn take_thrown( */
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: pub(crate) fn tick( */
        /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: fn end_drag( */
        /// What every writer keeps: a way out, or a card on its way out, is still moving, and a
        /// card under a finger is not on its way out.
        pub fn valid(&self) -> bool {
            (!self.returning || self.presence.is_animating())
                && self.throw.is_none_or(|t| !t.going || t.dy.is_animating())
                && !(matches!(self.drag, Some(Drag::Throw { .. }))
                    && self.throw.is_some_and(|t| t.going))
        }
        fn take_hold(&mut self, start: Pos2, key: Option<InstanceId>) {
            /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: if let Some(earlier) = */
            /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: self.drag = Some(Drag::Throw */
            /*@ crates/fairing/src/workspace/overview.rs :: impl Overview { :: self.throw = key.map( */
        }
        fn follow(&mut self, at: Pos2, start_y: f32, velocity: Vec2) {
            /*@ crates/fairing/src/workspace/overview.rs :: Some(Drag::Throw { start_y }) => { :: if let Some(throw) = self.throw.as_mut() { */
        }
    }
    pub fn any_overview() -> Overview {
        let throw = kani::any::<bool>().then(|| Throw {
            key: kani::any(),
            dy: any_animated(),
            going: kani::any(),
        });
        let overview = Overview {
            presence: any_animated(),
            returning: kani::any(),
            scroll: any_animated(),
            drag: kani::any(),
            throw,
            gone: kani::any(),
            mode: kani::any(),
            current: kani::any(),
            over_desktop: kani::any(),
            drawn: Vec::new(),
            close_all: kani::any(),
            carry: kani::any(),
        };
        kani::assume(overview.valid());
        overview
    }

    #[derive(Clone, Copy, PartialEq, Debug, kani::Arbitrary)]
    pub enum WorkspaceView {
        Home,
        Tasks,
    }
    /// The overview's share of the workspace; the called helpers never replace it (`stubs` in compiled_bindings.py).
    pub struct Workspace {
        pub view: WorkspaceView,
        pub overview: Option<Overview>,
        pub overview_closed: Vec<InstanceId>,
        pub layers_dirty: bool,
        pub ended: Option<InstanceId>,
        pub resumed: bool,
    }
    impl Workspace {
        fn close_card(&mut self, key: InstanceId) -> Option<InstanceId> {
            self.ended = Some(key);
            None
        }
        fn resume_focused(&mut self) {
            self.resumed = true;
        }
        fn tick(&mut self, dt: f32) {
            /*@ crates/fairing/src/workspace/lifecycle.rs :: pub fn tick( :: if let Some(ticked) = self.overview.as_mut() */
        }
        /*@ crates/fairing/src/workspace/mod.rs :: :: pub fn is_home( */
        /*@ crates/fairing/src/workspace/overview_flow.rs :: :: pub fn is_overview_open( */
        /*@ crates/fairing/src/workspace/overview_flow.rs :: :: pub(crate) fn close_overview( */
        /*@ crates/fairing/src/workspace/overview_flow.rs :: :: pub(super) fn finish_overview_return( */
        /*@ crates/fairing/src/workspace/overview_flow.rs :: :: pub(super) fn drop_overview( */
        /*@ crates/fairing/src/workspace/overview_flow.rs :: :: fn end_thrown( */
    }
    pub fn any_workspace() -> Workspace {
        Workspace {
            view: kani::any(),
            overview: kani::any::<bool>().then(any_overview),
            overview_closed: Vec::new(),
            layers_dirty: kani::any(),
            ended: None,
            resumed: false,
        }
    }

    #[kani::proof]
    fn an_opened_overview_is_valid() {
        let overview = Overview::open(kani::any(), kani::any(), kani::any(), &any_tokens());
        assert!(overview.valid() && !overview.returning);
    }

    /// The way back stays in motion until the overview is gone, and then the screen under it is
    /// told so. A card on its way out ends its task by then at the latest.
    #[kani::proof]
    fn a_returning_overview_goes_when_it_stops() {
        let mut ws = any_workspace();
        kani::assume(ws.overview.is_some());
        ws.close_overview(&any_tokens());
        if let Some(overview) = &ws.overview {
            assert!(overview.returning && overview.valid());
        }
        ws.tick(kani::any());
        match &ws.overview {
            Some(overview) => assert!(overview.returning && overview.valid()),
            None => assert!(ws.resumed || ws.view == WorkspaceView::Home),
        }
    }

    /// A finger on a card keeps the overview valid, and a card already flying still ends its task.
    #[kani::proof]
    fn taking_hold_of_a_card_loses_no_earlier_throw() {
        let mut overview = any_overview();
        let flying = overview.throw.filter(|t| t.going).map(|t| t.key);
        overview.take_hold(kani::any(), kani::any());
        assert!(overview.valid());
        assert!(flying.is_none() || overview.gone == flying);
        let at = Pos2 {
            x: super::any_length(),
            y: super::any_length(),
        };
        overview.follow(at, super::any_length(), kani::any());
        assert!(overview.valid());
    }

    /// From any valid overview, the bodies that write a field of the invariant and are not
    /// proved from every valid state above leave it valid: handing over a thrown card, a tick
    /// (one that reports the return leaves an overview that the workspace drops), letting go of
    /// either drag at a finite speed, and a finger moving while it holds a card.
    #[kani::proof]
    fn every_other_writer_keeps_a_valid_overview_valid() {
        let mut overview = any_overview();
        match kani::any::<u8>() % 4 {
            0 => {
                let _ = overview.take_thrown();
            }
            1 => {
                if overview.tick(kani::any()).returned {
                    return;
                }
            }
            2 => {
                let (velocity, pitch): (Vec2, f32) = (kani::any(), kani::any());
                kani::assume(velocity.x.is_finite() && velocity.y.is_finite() && pitch.is_finite());
                let _ = overview.end_drag(DragEnd {
                    velocity,
                    last: f32::from(kani::any::<u8>()),
                    pitch,
                    out: kani::any(),
                    spring: Spring,
                    reduce: kani::any(),
                    fling: kani::any(),
                    thrown: any_tween(),
                });
                assert!(overview.drag.is_none());
            }
            _ => {
                kani::assume(matches!(overview.drag, Some(Drag::Throw { .. })));
                let at = Pos2 {
                    x: super::any_length(),
                    y: super::any_length(),
                };
                overview.follow(at, super::any_length(), kani::any());
            }
        }
        assert!(overview.valid());
    }

    /// Letting go of a card either puts it back or ends its task: at once, or by a tick that sees
    /// the flight stop.
    #[kani::proof]
    fn a_thrown_card_always_ends_its_task() {
        let mut overview = any_overview();
        kani::assume(matches!(overview.drag, Some(Drag::Throw { .. })));
        kani::assume(overview.throw.is_some_and(|t| !t.going) && overview.gone.is_none());
        let key = overview.throw.map(|t| t.key);
        let picked = overview.end_drag(DragEnd {
            velocity: kani::any(),
            last: 0.0,
            pitch: kani::any(),
            out: kani::any(),
            spring: Spring,
            reduce: kani::any(),
            fling: kani::any(),
            thrown: any_tween(),
        });
        assert!(overview.valid() && overview.drag.is_none());
        let flying = overview.throw.is_some_and(|t| t.going);
        assert!(!(flying && picked.is_some()));
        if flying {
            let ticked = overview.tick(kani::any());
            assert!(overview.valid() || ticked.returned);
            assert!(ticked.thrown == key || overview.throw.is_some_and(|t| t.going));
        }
    }
}

pub mod split {
    use super::motion::*;
    #[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
    /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) enum Phase { */
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) enum Released { */
    /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) const DISMISS_SHARE: */
    /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) struct Split { */
    impl Split {
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn enter( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn leave( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn tick( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn ratio( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn is_dragging( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn drag( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn release( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn even( */
        /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn keep_within( */
        fn valid(&self) -> bool {
            self.phase == Phase::Split || self.presence.is_animating()
        }
    }
    fn any_split() -> Split {
        let split = Split {
            phase: kani::any(),
            presence: any_animated(),
            ratio: any_animated(),
            resize_owed: kani::any(),
        };
        kani::assume(split.valid());
        split
    }

    /// Every phase change is still moving or already over, so no split waits on a stopped value.
    #[kani::proof]
    fn a_split_never_waits_on_a_stopped_animation() {
        assert!(Split::enter(kani::any(), kani::any(), &any_tokens()).valid());
        let mut leaving = any_split();
        let pane = kani::any();
        assert!(leaving.leave(pane, &any_tokens()) != leaving.valid());
        assert!(leaving.phase == Phase::Leaving(pane));
        let mut split = any_split();
        let was = split.phase;
        match split.tick(kani::any()) {
            Some(gone) => assert!(was == Phase::Leaving(gone)),
            None => assert!(split.valid()),
        }
    }

    /// Where the panes and the divider lie. Rects are computed here, not arbitrary.
    pub mod geometry {
        use self::egui::{Pos2, Rect, Vec2};
        use super::*;
        use crate::any_length;

        /// `egui`'s own arithmetic, restated: what the bodies below use of it. Its `lerp` is any
        /// value between the two ends, and each end at its own `t`.
        pub mod egui {
            #[derive(Clone, Copy, PartialEq, Debug)]
            pub struct Pos2 {
                pub x: f32,
                pub y: f32,
            }
            #[derive(Clone, Copy, PartialEq, Debug)]
            pub struct Vec2 {
                pub x: f32,
                pub y: f32,
            }
            #[derive(Clone, Copy, PartialEq, Debug)]
            pub struct Rect {
                pub min: Pos2,
                pub max: Pos2,
            }
            pub const fn pos2(x: f32, y: f32) -> Pos2 {
                Pos2 { x, y }
            }
            impl Pos2 {
                pub fn lerp(&self, other: Self, t: f32) -> Self {
                    assert!((0.0..=1.0).contains(&t));
                    let lerp = |a: f32, b: f32| {
                        let at: f32 = kani::any();
                        kani::assume(a <= at && at <= b || b <= at && at <= a);
                        kani::assume((t != 0.0 || at == a) && (t != 1.0 || at == b));
                        at
                    };
                    pos2(lerp(self.x, other.x), lerp(self.y, other.y))
                }
            }
            impl Rect {
                pub fn from_min_max(min: Pos2, max: Pos2) -> Self {
                    Self { min, max }
                }
                pub fn size(&self) -> Vec2 {
                    Vec2 {
                        x: self.max.x - self.min.x,
                        y: self.max.y - self.min.y,
                    }
                }
                pub fn width(&self) -> f32 {
                    self.max.x - self.min.x
                }
                pub fn height(&self) -> f32 {
                    self.max.y - self.min.y
                }
            }
        }

        #[derive(Clone, Copy, Default)]
        /*@ crates/fairing/src/screen/mod.rs :: :: pub enum SplitSupport { */
        /*@ crates/fairing/src/workspace/split.rs :: :: const DEFAULT_MIN_SHARE: */
        /*@ crates/fairing/src/workspace/split.rs :: :: const DEFAULT_MIN_TARGETS: */
        #[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
        /*@ crates/fairing/src/workspace/split.rs :: :: pub enum SplitAxis { */
        /*@ crates/fairing/src/workspace/split.rs :: :: impl SplitAxis { */
        /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) struct Geometry { */
        /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) fn rest( */
        /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) fn bounds( */
        /*@ crates/fairing/src/workspace/split.rs :: :: pub(crate) fn min_len( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn spanning( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn beside( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn grow_to( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn squeeze( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn lerp_rect( */
        /*@ crates/fairing/src/workspace/mod.rs :: :: fn pane_of<T: Copy>( */
        /*@ crates/fairing/src/workspace/split.rs :: :: fn set( */

        fn rect(axis: SplitAxis, along: (f32, f32), across: (f32, f32)) -> Rect {
            let at = |a, b| match axis {
                SplitAxis::SideBySide => egui::pos2(a, b),
                SplitAxis::Stacked => egui::pos2(b, a),
            };
            Rect::from_min_max(at(along.0, across.0), at(along.1, across.1))
        }
        const AXES: [SplitAxis; 2] = [SplitAxis::SideBySide, SplitAxis::Stacked];
        fn split_at(phase: Phase, presence: f32, ratio: f32) -> Split {
            Split {
                phase,
                presence: Animated::new(presence),
                ratio: Animated::new(ratio),
                resize_owed: false,
            }
        }

        /// The panes and the band tile the content for any length, ratio and thickness.
        #[kani::proof]
        fn the_panes_and_the_band_tile_the_content() {
            let axis = kani::any();
            let (along, across) = ((any_length(), any_length()), (any_length(), any_length()));
            kani::assume(along.0 <= along.1 && across.0 <= across.1);
            let content = rect(axis, along, across);
            let [first, second, band] = rest(content, axis, any_length(), any_length());
            let (from, to) = (axis.coord(band.min), axis.coord(band.max));
            assert!(along.0 <= from && from <= to && to <= along.1);
            assert!(first == rect(axis, (along.0, from), across));
            assert!(band == rect(axis, (from, to), across));
            assert!(second == rect(axis, (to, along.1), across));
        }

        /// A length of up to 16,384 pixels, to 1/64 of one.
        fn pixels() -> f32 {
            let n: u32 = kani::any();
            kani::assume(n <= 1 << 20);
            n as f32 / 64.0
        }

        /// Wherever the divider is, a screen is laid out at its minimum or more, from its pane's
        /// outer edge.
        #[kani::proof]
        #[kani::unwind(5)]
        fn a_screen_is_never_laid_out_below_its_minimum() {
            for (axis, from_end) in [
                (AXES[0], false),
                (AXES[0], true),
                (AXES[1], false),
                (AXES[1], true),
            ] {
                let (start, end, min) = (any_length(), any_length(), any_length());
                kani::assume(start <= end);
                let pane = rect(axis, (start, end), (0.0, 1.0));
                let laid = grow_to(pane, min, axis, from_end);
                if min <= axis.along(pane.size()) {
                    assert!(laid == pane);
                } else if from_end {
                    assert!(laid == rect(axis, (end - min, end), (0.0, 1.0)));
                } else {
                    assert!(laid == rect(axis, (start, start + min), (0.0, 1.0)));
                }
            }
        }

        /// On a screen's own grid a laid-out screen is as long as its minimum. Past it `f32`
        /// rounds the subtraction, so this is not true of every length.
        #[kani::proof]
        #[kani::unwind(5)]
        fn a_laid_out_screen_has_its_minimum_length() {
            for (axis, from_end) in [
                (AXES[0], false),
                (AXES[0], true),
                (AXES[1], false),
                (AXES[1], true),
            ] {
                let (start, length, min) = (pixels(), pixels(), pixels());
                let pane = rect(axis, (start, start + length), (0.0, 1.0));
                let laid = grow_to(pane, min, axis, from_end);
                assert!(axis.along(laid.size()) >= min);
            }
        }

        /// The dim is a share of one, and there only while the pane is smaller than its minimum.
        #[kani::proof]
        fn a_pane_is_dimmed_only_below_its_minimum() {
            let (len, min) = (pixels(), pixels());
            for axis in AXES {
                let dim = squeeze(rect(axis, (0.0, len), (0.0, 1.0)), min, axis);
                assert!((0.0..=1.0).contains(&dim) && (dim == 0.0) == (len >= min));
            }
        }

        /// Letting go, evening out and holding the divider aim inside the bounds; only a finger
        /// lifted at an end closes a pane, and it is the one pushed into.
        #[kani::proof]
        fn the_divider_comes_to_rest_inside_the_bounds() {
            let axis = kani::any();
            let (start, end) = (any_length(), any_length());
            kani::assume(start <= end);
            let content = rect(axis, (start, end), (0.0, 1.0));
            // As `min_len` has them.
            let mins = [any_length(), any_length()];
            kani::assume(mins[0] >= 0.0 && mins[1] >= 0.0);
            let within = bounds(content, axis, any_length(), mins);
            let aims_inside = |split: &Split| {
                let (lo, hi) = within.unwrap_or((0.5, 0.5));
                let at = if split.ratio.is_animating() {
                    split.ratio.target()
                } else {
                    split.ratio()
                };
                lo <= at && at <= hi
            };
            let mut split = any_split();
            match kani::any::<u8>() % 3 {
                0 => {
                    let (was, dismiss) = (split.ratio(), kani::any());
                    match split.release(within, Spring, kani::any(), any_length(), dismiss) {
                        Released::Close(pane) => {
                            assert!(dismiss);
                            assert!(if pane == 0 {
                                was < DISMISS_SHARE
                            } else {
                                was > 1.0 - DISMISS_SHARE
                            });
                            assert!(pane < 2);
                        }
                        Released::Rest => {
                            assert!(
                                aims_inside(&split) && !split.is_dragging() && split.resize_owed
                            );
                        }
                    }
                }
                1 => {
                    split.even(within, &any_tokens());
                    assert!(aims_inside(&split) && !split.is_dragging() && split.resize_owed);
                }
                _ => {
                    split.keep_within(within);
                    let left_alone =
                        within.is_none() || split.is_dragging() || split.ratio.is_animating();
                    assert!(
                        left_alone
                            || (within.is_some_and(|(lo, hi)| {
                                let at = split.ratio();
                                at >= lo - 2.0 * f32::EPSILON && at <= hi + 2.0 * f32::EPSILON
                            }))
                    );
                }
            }
            split.drag(any_length(), any_length());
            assert!((0.0..=1.0).contains(&split.ratio()) && split.is_dragging());
        }

        /// [`Split::geometry`] over what is proved of the functions it calls, above.
        mod frame {
            use super::*;

            impl Split {
                /*@ crates/fairing/src/workspace/split.rs :: impl Split { :: pub(crate) fn geometry( */
            }
            /// Any tiling: here the ratio and the thickness are where the band begins and ends.
            fn rest(content: Rect, axis: SplitAxis, from: f32, to: f32) -> [Rect; 3] {
                let (start, end) = (axis.coord(content.min), axis.coord(content.max));
                kani::assume(start <= from && from <= to && to <= end);
                let share = |from, to| spanning(content, axis, from, to);
                [share(start, from), share(to, end), share(from, to)]
            }
            /// Keeps the outer edge. The inner one says which minimum was asked for.
            fn grow_to(rect: Rect, min: f32, axis: SplitAxis, from_end: bool) -> Rect {
                if from_end {
                    spanning(rect, axis, min, axis.coord(rect.max))
                } else {
                    spanning(rect, axis, axis.coord(rect.min), min)
                }
            }
            /// Tells apart what it is asked of.
            fn squeeze(rect: Rect, min: f32, axis: SplitAxis) -> f32 {
                f32::from(u8::from(axis.coord(rect.min) == min))
            }

            /// At rest each pane is its share of the content, grown and dimmed by its own minimum.
            /// Coming in or going out, the pane that stays is inside the content and the other is
            /// past the band at its edge: they never overlap, whatever the curve and the lengths.
            #[kani::proof]
            #[kani::unwind(4)]
            fn panes_never_overlap() {
                let axis = kani::any();
                let (along, across) = ((any_length(), any_length()), (any_length(), any_length()));
                let content = rect(axis, along, across);
                let phase = kani::any();
                let p: f32 = kani::any();
                kani::assume((0.0..=1.0).contains(&p));
                let (from, to, mins) = (any_length(), any_length(), [any_length(), any_length()]);
                let g = split_at(phase, p, from).geometry(content, axis, to, mins);
                let tiles = rest(content, axis, from, to);
                let span = |r: Rect| (axis.coord(r.min), axis.coord(r.max));
                let (first, band, second) =
                    (span(g.visible[0]), span(g.divider), span(g.visible[1]));
                assert!(first.0 <= first.1 && first.1 == band.0 && band.0 <= band.1);
                assert!(band.1 == second.0 && second.0 <= second.1);
                assert!((0.0..=1.0).contains(&g.divider_alpha));
                let laid = [
                    grow_to(g.visible[0], mins[0], axis, false),
                    grow_to(g.visible[1], mins[1], axis, true),
                ];
                let (Phase::Entering(moving) | Phase::Leaving(moving)) = phase else {
                    assert!([g.visible[0], g.visible[1], g.divider] == tiles && g.laid == laid);
                    assert!(
                        g.squeeze
                            == [
                                squeeze(tiles[0], mins[0], axis),
                                squeeze(tiles[1], mins[1], axis)
                            ]
                    );
                    return;
                };
                let (stays, slides) = if moving == 0 { (1, 0) } else { (0, 1) };
                let kept = span(g.visible[stays]);
                assert!(along.0 <= kept.0 && kept.1 <= along.1);
                assert!(p != 0.0 || kept == along);
                assert!(p != 1.0 || g.visible[stays] == tiles[stays]);
                assert!(g.laid[stays] == g.visible[stays] && g.laid[slides] == laid[slides]);
            }
        }

        /// A pane that may be split keeps a touch target or more; one that has no room across, or
        /// never shares, is refused.
        #[kani::proof]
        fn a_minimum_is_a_touch_target_or_a_refusal() {
            let (axis, target) = (kani::any(), any_length());
            let (along, across) = ((any_length(), any_length()), (any_length(), any_length()));
            kani::assume(along.0 <= along.1 && across.0 <= across.1 && target >= 0.0);
            let content = rect(axis, along, across);
            let size = egui::Vec2 {
                x: kani::any(),
                y: kani::any(),
            };
            let least = min_len(SplitSupport::MinSize(size), content, axis, target);
            let (wants, needs) = (axis.along(size), axis.across(size));
            assert!(least.is_some() == (needs <= axis.across(content.size())));
            assert!(least.is_none_or(|least| least >= target && !(least < wants)));
            assert!(min_len(SplitSupport::Yes, content, axis, target).is_some_and(|l| l >= target));
            assert!(min_len(SplitSupport::No, content, axis, target).is_none());
        }
    }
}

pub mod gesture {
    use super::egui::{self, Pos2, Rect, Vec2};
    use super::Instant;
    use std::time::Duration;
    #[derive(Clone, Copy, PartialEq, Eq, kani::Arbitrary)]
    /*@ crates/fairing/src/gesture/edge.rs :: :: pub enum Edge { */
    impl Edge {
        /*@ crates/fairing/src/gesture/edge.rs :: impl Edge { :: const fn bit( */
        /*@ crates/fairing/src/gesture/edge.rs :: impl Edge { :: pub fn index( */
        /*@ crates/fairing/src/gesture/edge.rs :: impl Edge { :: pub fn inward( */
        /*@ crates/fairing/src/gesture/edge.rs :: impl Edge { :: pub fn along( */
    }
    #[derive(Clone, Copy, kani::Arbitrary)]
    pub struct EdgeMask(u8);
    impl EdgeMask {
        /*@ crates/fairing/src/gesture/edge.rs :: impl EdgeMask { :: pub const ALL: */
        /*@ crates/fairing/src/gesture/edge.rs :: impl EdgeMask { :: pub fn contains( */
    }
    fn edge_at(_: &[Rect; 4], _: Pos2) -> Option<Edge> {
        kani::any()
    }
    #[derive(Clone, Copy, kani::Arbitrary)]
    pub struct RegionZones(bool);
    impl RegionZones {
        const NONE: Self = Self(false);
        fn at(&self, _: Pos2) -> Option<u8> {
            if self.0 {
                kani::any()
            } else {
                None
            }
        }
    }
    #[derive(Clone, Copy, PartialEq, kani::Arbitrary)]
    /*@ crates/fairing/src/gesture/recognizers.rs :: :: pub enum Dir { */
    impl Dir {
        /*@ crates/fairing/src/gesture/recognizers.rs :: impl Dir { :: pub fn of( */
    }
    #[derive(Clone, Copy, PartialEq, kani::Arbitrary)]
    /*@ crates/fairing/src/gesture/recognizers.rs :: :: pub enum Phase { */
    #[derive(Clone, Copy, PartialEq)]
    /*@ crates/fairing/src/gesture/recognizers.rs :: :: pub enum Gesture { */
    #[derive(Clone, Copy)]
    /*@ crates/fairing/src/gesture/recognizers.rs :: :: pub struct DragSample { */
    #[derive(Clone, Copy, PartialEq, Default, kani::Arbitrary)]
    /*@ crates/fairing/src/gesture/recognizers.rs :: :: pub enum Recognizer { */
    #[derive(Clone, Copy)]
    /*@ crates/fairing/src/gesture/mod.rs :: :: pub(crate) struct GestureTuning { */
    #[derive(Clone, Copy)]
    /*@ crates/fairing/src/gesture/mod.rs :: :: pub(crate) struct GestureFrame { */
    #[derive(Clone, Copy)]
    /*@ crates/fairing/src/gesture/mod.rs :: :: struct PointerFrame { */
    /*@ crates/fairing/src/gesture/mod.rs :: :: fn sample( */
    /*@ crates/fairing/src/gesture/mod.rs :: :: fn is_inward( */
    /*@ crates/fairing/src/gesture/mod.rs :: :: fn is_along( */
    /*@ crates/fairing/src/gesture/mod.rs :: :: pub struct GestureEngine { */
    impl GestureEngine {
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: pub(crate) fn update( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_idle( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn region_pressed( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_pressed( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_region( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_swipe( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_slide( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: fn on_passed( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: pub fn is_active( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: pub fn cancel( */
        /*@ crates/fairing/src/gesture/mod.rs :: impl GestureEngine { :: pub(crate) fn cancel_held_over( */
    }
    fn any_gesture() -> Gesture {
        match kani::any::<u8>() % 6 {
            0 => Gesture::EdgeSwipe {
                edge: kani::any(),
                progress: kani::any(),
                velocity: kani::any(),
                phase: kani::any(),
            },
            1 => Gesture::Swipe {
                dir: kani::any(),
                velocity: kani::any(),
            },
            2 => Gesture::LongPress { pos: kani::any() },
            3 => Gesture::SwipeHold { edge: kani::any() },
            4 => Gesture::EdgeSlide {
                edge: kani::any(),
                offset: kani::any(),
                velocity: kani::any(),
                phase: kani::any(),
            },
            _ => Gesture::Region {
                region: kani::any(),
                origin: kani::any(),
                pos: kani::any(),
                delta: kani::any(),
                velocity: kani::any(),
                held: super::any_duration(),
                moved: kani::any(),
                phase: kani::any(),
            },
        }
    }
    /// What a gesture is, its numbers aside: they may be not a number, which equals nothing.
    fn kind(gesture: Gesture) -> (u8, Option<Phase>) {
        match gesture {
            Gesture::EdgeSwipe { phase, .. } => (0, Some(phase)),
            Gesture::Swipe { .. } => (1, None),
            Gesture::LongPress { .. } => (2, None),
            Gesture::SwipeHold { .. } => (3, None),
            Gesture::EdgeSlide { phase, .. } => (4, Some(phase)),
            Gesture::Region { phase, .. } => (5, Some(phase)),
        }
    }
    fn any_engine() -> GestureEngine {
        GestureEngine {
            tuning: GestureTuning {
                slop_px: kani::any(),
                tap: super::any_duration(),
                long_press: super::any_duration(),
                hold: super::any_duration(),
                fling_px_s: kani::any(),
                enabled: kani::any(),
            },
            rec: kani::any(),
            current: kani::any::<bool>().then(any_gesture),
            sample: kani::any::<bool>().then(|| DragSample {
                origin: kani::any(),
                pos: kani::any(),
                delta: kani::any(),
                velocity: kani::any(),
                elapsed: super::any_duration(),
            }),
            screen: kani::any(),
            still: kani::any::<bool>().then(|| (kani::any(), super::any_duration())),
            hold_reported: kani::any(),
            held_over: kani::any::<bool>().then(any_gesture),
            repress: kani::any(),
            keyboard_press: kani::any(),
        }
    }
    fn any_frame() -> GestureFrame {
        GestureFrame {
            screen: kani::any(),
            edge_zones: [kani::any(), kani::any(), kani::any(), kani::any()],
            keyboard: kani::any(),
            blocked: kani::any(),
            slide_edges: kani::any(),
            regions: kani::any(),
            now: kani::any(),
        }
    }
    fn any_context() -> egui::Context {
        let ctx: egui::Context = kani::any();
        kani::assume(ctx.input.stable_dt.is_finite());
        ctx
    }
    /// The pointer the engine works from: the keyboard's report while it owns the pointer.
    fn lifted(ctx: &egui::Context) -> bool {
        match ctx.keyboard {
            Some(down) => down.is_none(),
            None => ctx.input.pointer.released || !ctx.input.pointer.down,
        }
    }

    /// Whatever the history, a press that ends leaves no owner behind.
    #[kani::proof]
    fn every_lifted_press_returns_the_recognizer_to_idle() {
        let mut engine = any_engine();
        kani::assume(!matches!(engine.rec, Recognizer::Idle));
        let ctx = any_context();
        kani::assume(lifted(&ctx));
        engine.update(&ctx, &any_frame());
        assert!(matches!(engine.rec, Recognizer::Idle) && !engine.is_active());
    }

    /// From idle, a press that is still down is always taken up: as a region's or as a press.
    #[kani::proof]
    fn an_idle_recognizer_takes_every_fresh_press() {
        let mut engine = any_engine();
        engine.rec = Recognizer::Idle;
        let ctx = any_context();
        kani::assume(!lifted(&ctx) && ctx.keyboard.is_none());
        kani::assume(ctx.input.pointer.pressed && ctx.input.pointer.pos.is_some());
        engine.update(&ctx, &any_frame());
        assert!(matches!(
            engine.rec,
            Recognizer::Pressed { .. } | Recognizer::Region { .. }
        ));
    }

    /// An end held over from a cancel is what the next update says, where gestures are on,
    /// and is held no longer: it is reported once.
    #[kani::proof]
    fn an_end_held_over_is_said_by_the_next_update_and_held_no_longer() {
        let mut engine = any_engine();
        let end = any_gesture();
        engine.held_over = Some(end);
        let said = engine.update(&any_context(), &any_frame());
        assert!(engine.held_over.is_none());
        if engine.tuning.enabled {
            assert!(said.map(kind) == Some(kind(end)));
        } else {
            assert!(said.is_none());
        }
    }

    /// Cancelling ends the owner's gesture, says so once, and leaves nothing active.
    #[kani::proof]
    fn a_cancelled_gesture_is_reported_and_owns_nothing() {
        let mut engine = any_engine();
        let followed = matches!(
            engine.rec,
            Recognizer::EdgeSwipe { .. } | Recognizer::EdgeSlide { .. } | Recognizer::Region { .. }
        );
        let held = engine.held_over.is_some();
        engine.cancel_held_over();
        assert!(!engine.is_active());
        assert_eq!(engine.held_over.is_some(), followed || held);
        if followed {
            assert!(matches!(engine.rec, Recognizer::Passed { .. }));
            assert!(matches!(
                engine.held_over,
                Some(
                    Gesture::EdgeSwipe {
                        phase: Phase::Cancelled,
                        ..
                    } | Gesture::EdgeSlide {
                        phase: Phase::Cancelled,
                        ..
                    } | Gesture::Region {
                        phase: Phase::Cancelled,
                        ..
                    }
                )
            ));
        }
    }
}

pub mod back_route {
    /*@ crates/fairing/src/shell/back_route.rs */
}
pub mod input_route {
    /*@ crates/fairing/src/shell/input_route.rs */
}

pub mod shell {
    use super::motion::{any_tokens, MotionTokens};
    use super::prompt::Purpose;
    use super::shade::OverlayState;
    use super::*;
    pub struct Authenticator;
    impl Authenticator {
        fn cancel(&mut self) {}
    }
    pub struct Access(Option<Authenticator>);
    impl Access {
        fn authenticator_mut(&mut self) -> Option<&mut Authenticator> {
            self.0.as_mut()
        }
    }
    pub struct Theme {
        motion: MotionTokens,
    }
    pub struct Shell {
        faulted: bool,
        prompt: prompt::Prompt,
        pending_auth: Option<u64>,
        access: Access,
        desktop: info::Desktop,
        overlay: shade::OverlaySlot,
        osk: osk::OskSlot,
        workspace: overview::Workspace,
        theme: Theme,
        mono: Instant,
    }
    impl Shell {
        /*@ crates/fairing/src/shell/authentication.rs :: :: pub(super) fn cancel_prompt( */
        /*@ crates/fairing/src/shell/gesture_regions.rs :: :: fn regions_free( */
        /// The dispatcher, up to the screen's own callback.
        fn back(&mut self, reached_screen: &mut bool) {
            /*@ crates/fairing/src/shell/navigation.rs :: pub(super) fn back_in( :: let group = back_route::classify( */
            /*@ crates/fairing/src/shell/navigation.rs :: pub(super) fn back_in( :: match back_route::dispatch(group) { */
            *reached_screen = true;
        }
        fn seen(&self) -> Seen {
            Seen {
                prompt: self
                    .prompt
                    .open
                    .as_ref()
                    .map(|o| o.purpose == Purpose::Lock),
                pending: self.pending_auth,
                info: self.desktop.info.up(),
                overlay: match self.overlay.0.shade.state() {
                    OverlayState::Closed => 0,
                    OverlayState::Settling { opening: false } => 1,
                    OverlayState::Settling { opening: true } => 2,
                    OverlayState::Dragging { .. } => 3,
                    OverlayState::Open => 4,
                },
                keyboard: (self.osk.0.shown, self.osk.0.manual, self.osk.0.dismissed),
                overview: self.workspace.overview.as_ref().map(|o| o.is_returning()),
                view: self.workspace.view,
            }
        }
    }
    /// Every control field Back may decide on or change.
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Seen {
        prompt: Option<bool>,
        pending: Option<u64>,
        info: bool,
        overlay: u8,
        keyboard: (bool, bool, Option<bool>),
        overview: Option<bool>,
        view: overview::WorkspaceView,
    }
    fn any_shell() -> Shell {
        Shell {
            faulted: kani::any(),
            prompt: prompt::any_prompt(),
            pending_auth: kani::any(),
            access: Access(kani::any::<bool>().then_some(Authenticator)),
            desktop: info::any_desktop(),
            overlay: shade::any_slot(),
            osk: osk::any_slot(),
            workspace: overview::any_workspace(),
            theme: Theme {
                motion: any_tokens(),
            },
            mono: kani::any(),
        }
    }

    /// In every joint state Back acts on the one top owner, starts putting it away, and changes
    /// no other owner. The expected owner is read from the raw fields, not from an observer.
    #[kani::proof]
    fn back_puts_away_exactly_the_top_owner() {
        let mut shell = any_shell();
        let before = shell.seen();
        let mut reached_screen = false;
        shell.back(&mut reached_screen);
        let after = shell.seen();
        let mut want = before;
        if shell.faulted || before.prompt == Some(true) {
        } else if before.prompt == Some(false) {
            want.prompt = None;
            want.pending = None;
            assert!(shell.prompt.leaves_nothing_typed());
        } else if before.info {
            want.info = false;
        } else if before.overlay != 0 {
            assert!(after.overlay <= 1);
            want.overlay = after.overlay;
        } else if before.keyboard.0 {
            want.keyboard = (true, false, Some(true));
        } else if before.overview.is_some() {
            assert!(after.overview != Some(false));
            want.overview = after.overview;
        } else {
            assert_eq!(
                reached_screen,
                before.view == overview::WorkspaceView::Tasks
            );
            assert_eq!(after, before);
            return;
        }
        assert!(!reached_screen);
        assert_eq!(after, want);
    }

    /// Gesture regions are in play only where no overlay, prompt or overview is up.
    #[kani::proof]
    fn regions_and_modal_owners_are_disjoint() {
        let shell = any_shell();
        let seen = shell.seen();
        assert_eq!(
            shell.regions_free(),
            seen.prompt.is_none() && seen.overlay == 0 && seen.overview.is_none()
        );
    }
}

/// The retained-state adapter over the documented contract of egui's typed map: one entry per
/// (type, id), written and removed whole. egui's own implementation is upstream.
pub mod interaction {
    pub mod rules {
        /*@ crates/fairing-widgets/src/interaction/rules.rs */
    }
    pub mod concrete {
        /*@ crates/fairing-widgets/src/interaction/concrete.rs */
    }
    use self::concrete::{Lifetime, Pass, Session};
    pub mod egui {
        use std::any::{Any, TypeId};
        use std::cell::RefCell;
        pub type Id = u64;
        pub mod util {
            pub mod id_type_map {
                pub use super::super::RawKey;
            }
        }
        #[derive(Clone, Copy, PartialEq)]
        pub struct RawKey(TypeId, Id);
        impl RawKey {
            pub fn new<T: 'static>(id: Id) -> Self {
                Self(TypeId::of::<T>(), id)
            }
        }
        /// Two entries: the one under test, and any other.
        #[derive(Default)]
        pub struct Data([Option<(RawKey, Box<dyn Any>)>; 2]);
        impl Data {
            fn slot(&self, key: RawKey) -> usize {
                usize::from(self.0[0].as_ref().is_none_or(|(k, _)| *k != key))
            }
            pub fn get_temp_raw(&self, key: RawKey) -> Option<&Box<dyn Any>> {
                self.0[self.slot(key)]
                    .as_ref()
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| v)
            }
            pub fn remove_temp_raw(&mut self, key: RawKey) -> Option<Box<dyn Any>> {
                let slot = self.slot(key);
                self.0[slot].take_if(|(k, _)| *k == key).map(|(_, v)| v)
            }
            pub fn remove<T: 'static>(&mut self, id: Id) {
                self.remove_temp_raw(RawKey::new::<T>(id));
            }
            pub fn insert_temp<T: 'static>(&mut self, id: Id, value: T) {
                let key = RawKey::new::<T>(id);
                let free = usize::from(self.0[0].as_ref().is_some_and(|(k, _)| *k != key));
                self.0[free] = Some((key, Box::new(value)));
            }
        }
        pub struct Input {
            pub pointer: super::super::egui::Pointer,
        }
        pub struct Context {
            pub pass: u64,
            pub input: Input,
            pub data: RefCell<Data>,
        }
        impl Context {
            pub fn cumulative_pass_nr(&self) -> u64 {
                self.pass
            }
            pub fn input<R>(&self, read: impl FnOnce(&Input) -> R) -> R {
                read(&self.input)
            }
            pub fn data_mut<R>(&self, write: impl FnOnce(&mut Data) -> R) -> R {
                write(&mut self.data.borrow_mut())
            }
        }
    }
    /*@ crates/fairing-widgets/src/interaction/mod.rs :: :: macro_rules! loader { */
    /*@ crates/fairing-widgets/src/interaction/mod.rs :: :: loader!(load -> */
    /*@ crates/fairing-widgets/src/interaction/mod.rs :: :: pub(crate) fn store< */
    /*@ crates/fairing-widgets/src/interaction/mod.rs :: :: pub(crate) fn take< */

    /// What was stored for one id comes back only for that id, only while the lease rule keeps
    /// it, and is forgotten for good once refused or taken. Another id's entry never changes.
    #[kani::proof]
    fn the_adapter_returns_exactly_the_live_owner() {
        let (id, other): (u64, u64) = (kani::any(), kani::any());
        kani::assume(id != other);
        let mut ctx = egui::Context {
            pass: kani::any(),
            input: egui::Input {
                pointer: kani::any(),
            },
            data: Default::default(),
        };
        let (payload, witness): (u32, u32) = (kani::any(), kani::any());
        store(&ctx, other, witness);
        store(&ctx, id, payload);
        let stored = ctx.pass;
        ctx.pass = kani::any();
        ctx.input.pointer = kani::any();
        let enabled = kani::any();
        let press = kani::any();
        let lifetime = if press {
            Lifetime::Press
        } else {
            Lifetime::Mounted
        };
        let live = enabled
            && (ctx.pass == stored || stored.checked_add(1) == Some(ctx.pass))
            && !(press && ctx.input.pointer.pressed && ctx.pass != stored);
        let loaded = load::<u32>(&ctx, id, enabled, lifetime);
        assert_eq!(loaded, live.then_some(payload));
        assert_eq!(take::<u32>(&ctx, id), live.then_some(payload));
        assert_eq!(take::<u32>(&ctx, id), None);
        assert_eq!(take::<u32>(&ctx, other), Some(witness));
    }
}
