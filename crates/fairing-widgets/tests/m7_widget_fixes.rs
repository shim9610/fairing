//! **The touch widgets hold up under the values a real panel hands them** — a stale or sentinel
//! index, a programmatic set, a NaN reading, a reversed axis, float drift on a setpoint, two
//! icons by one name — and a password field stays masked however it is laid out.

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Response, Vec2};
use fairing_widgets::icons::IconSet;
use fairing_widgets::motion::{AnimationStore, Tween};
use fairing_widgets::theme::Theme;
use fairing_widgets::widgets::{
    NumberField, ProgressRing, TextField, TouchSlider, WheelPicker, WidgetPainters,
};
use fairing_widgets::WidgetCx;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const DT: f32 = 1.0 / 60.0;

type TestResult<T = ()> = Result<T, String>;

#[test]
fn small_progress_rings_render_finite_geometry() -> TestResult {
    for diameter in [-1.0, 0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 48.0] {
        for thickness in [None, Some(0.0), Some(0.25), Some(8.0)] {
            let mut rig = Rig::new();
            let (response, shapes) = rig.run_full(|ui, cx| {
                let mut widget = ProgressRing::determinate(0.5).diameter(diameter);
                if let Some(thickness) = thickness {
                    widget = widget.thickness(thickness);
                }
                fairing_widgets::widgets::show(widget, ui, cx)
            })?;
            assert!(response.rect.is_finite());
            let primitives = rig.ctx.tessellate(shapes, rig.ctx.pixels_per_point());
            assert!(
                !primitives.is_empty(),
                "diameter={diameter}, thickness={thickness:?}"
            );
            for primitive in primitives {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    assert!(mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()));
                }
            }
        }
    }
    Ok(())
}

/// A headless egui context plus everything a `WidgetCx` borrows.
struct Rig {
    ctx: egui::Context,
    theme: Theme,
    icons: IconSet,
    anims: AnimationStore,
    painters: Option<WidgetPainters>,
    frame: u64,
    time: f64,
    pending: Vec<Event>,
}

impl Rig {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            theme: Theme::light(),
            icons: IconSet::new(),
            anims: AnimationStore::new(),
            painters: None,
            frame: 0,
            time: 0.0,
            pending: Vec::new(),
        }
    }

    fn with_painters(mut self, painters: WidgetPainters) -> Self {
        self.painters = Some(painters);
        self
    }

    /// One frame: what the closure returned on its last pass, and the shapes drawn.
    fn run_full<R>(
        &mut self,
        mut f: impl FnMut(&mut egui::Ui, &mut WidgetCx<'_>) -> R,
    ) -> TestResult<(R, Vec<egui::epaint::ClippedShape>)> {
        self.anims.tick(DT, self.frame);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            time: Some(self.time),
            predicted_dt: DT,
            events: std::mem::take(&mut self.pending),
            ..Default::default()
        };
        let mut out = None;
        let Self {
            ctx,
            theme,
            icons,
            anims,
            painters,
            frame,
            ..
        } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = WidgetCx::standalone(fairing_widgets::WidgetResources {
                theme,
                icons,
                anims,
                anim_scope: egui::Id::unique("m7"),
                frame: *frame,
                inset_bottom: 0.0,
                painters: painters.as_mut(),
            });
            out = Some(f(ui, &mut cx));
        });
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        self.time += f64::from(DT);
        self.frame += 1;
        let out = out.ok_or_else(|| "the frame did not run the closure".to_owned())?;
        Ok((out, shapes))
    }

    fn run<R>(&mut self, f: impl FnMut(&mut egui::Ui, &mut WidgetCx<'_>) -> R) -> TestResult<R> {
        Ok(self.run_full(f)?.0)
    }

    fn press(&mut self, pos: Pos2) {
        self.pending.push(Event::PointerMoved(pos));
        self.pending.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::default(),
        });
    }

    fn release(&mut self, pos: Pos2) {
        self.pending.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::default(),
        });
        self.pending.push(Event::PointerGone);
    }
}

/// Every piece of text drawn in `shapes`.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

// ── WheelPicker ────────────────────────────────────────────────────────────────────────────

/// Guards against a `selected` past `u16::MAX` (a sentinel such as `usize::MAX`) hanging the UI
/// thread in the row loop.
#[test]
fn a_wheel_with_a_huge_selected_index_returns_and_pulls_it_onto_the_drum() -> TestResult {
    let worker = std::thread::spawn(|| {
        let mut rig = Rig::new();
        let options = ["a", "b", "c", "d", "e"];
        let mut selected = 70_000_usize;
        rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("hang", &options, &mut selected),
                ui,
                cx,
            );
        })
        .map(|()| selected)
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !worker.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !worker.is_finished() {
        return Err("WheelPicker::show did not return within 10 s for selected = 70 000".into());
    }
    let selected = worker
        .join()
        .map_err(|_| "the wheel thread panicked".to_owned())??;
    assert_eq!(selected, 4, "past the end of an open drum is its last row");
    Ok(())
}

/// What a wheel painter saw last: the index under the window, and each row's index and distance.
type WheelSeen = Rc<RefCell<(usize, Vec<(usize, f32)>)>>;

/// Guards that a `selected` past the end parks the drum on the last row, not off the end with
/// no row drawn.
#[test]
fn a_wheel_with_selected_past_the_end_shows_its_last_row() -> TestResult {
    let seen: WheelSeen = Rc::default();
    let sink = Rc::clone(&seen);
    let painters = WidgetPainters::new().wheel(move |_, look| {
        *sink.borrow_mut() = (
            look.selected,
            look.rows.iter().map(|r| (r.index, r.distance)).collect(),
        );
    });
    let mut rig = Rig::new().with_painters(painters);
    let options = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let mut selected = 20_usize;
    for _ in 0..60 {
        rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("past", &options, &mut selected),
                ui,
                cx,
            );
        })?;
    }
    let (shown, rows) = seen.borrow().clone();
    assert_eq!(selected, 9, "selected is pulled to the last option");
    assert_eq!(shown, 9);
    assert!(
        rows.iter().any(|(index, d)| *index == 9 && *d < 0.5),
        "the window should show option 9; rows drawn: {rows:?}"
    );
    Ok(())
}

/// Guards that a value the caller sets is turned to and kept, not overwritten with the rows the
/// drum passes and reported back as the operator's changes.
#[test]
fn a_wheel_keeps_a_value_the_caller_set_and_reports_no_change() -> TestResult {
    let mut rig = Rig::new();
    let options = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let mut selected = 0_usize;
    for _ in 0..30 {
        rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("prog", &options, &mut selected),
                ui,
                cx,
            );
        })?;
    }
    selected = 9;
    let mut changes = Vec::new();
    let mut passed = Vec::new();
    for _ in 0..30 {
        let reported = rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("prog", &options, &mut selected),
                ui,
                cx,
            )
            .changed()
        })?;
        passed.push(selected);
        if reported {
            changes.push(selected);
        }
    }
    assert!(
        passed.iter().all(|s| *s == 9),
        "the caller's value was overwritten on the way: {passed:?}"
    );
    assert!(changes.is_empty(), "reported as changes: {changes:?}");
    Ok(())
}

/// Guards that a joined drum turns to a caller's value the short way: 23 to 00 is one row.
#[test]
fn a_wrapped_wheel_turns_the_short_way_round() -> TestResult {
    let seen: Rc<RefCell<Vec<usize>>> = Rc::default();
    let sink = Rc::clone(&seen);
    let painters = WidgetPainters::new().wheel(move |_, look| {
        sink.borrow_mut().push(look.selected);
    });
    let mut rig = Rig::new().with_painters(painters);
    let hours: Vec<String> = (0..24).map(|h| format!("{h:02}")).collect();
    let options: Vec<&str> = hours.iter().map(String::as_str).collect();
    let mut selected = 23_usize;
    for _ in 0..30 {
        rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("hours", &options, &mut selected).wrap(true),
                ui,
                cx,
            );
        })?;
    }
    seen.borrow_mut().clear();
    selected = 0;
    for _ in 0..60 {
        rig.run(|ui, cx| {
            fairing_widgets::widgets::show(
                WheelPicker::new("hours", &options, &mut selected).wrap(true),
                ui,
                cx,
            );
        })?;
    }
    let under_window = seen.borrow().clone();
    assert_eq!(selected, 0);
    assert!(
        under_window.iter().all(|s| *s == 0 || *s == 23),
        "23 -> 0 on a joined drum went the long way round: {under_window:?}"
    );
    Ok(())
}

// ── TouchSlider ────────────────────────────────────────────────────────────────────────────

fn tap_slider_at(
    rig: &mut Rig,
    value: &mut f32,
    range: &std::ops::RangeInclusive<f32>,
    frac: f32,
) -> TestResult {
    let rect = rig.run(|ui, cx| {
        fairing_widgets::widgets::show(TouchSlider::new(value, range.clone()), ui, cx).rect
    })?;
    let at = Pos2::new(rect.min.x + rect.width() * frac, rect.center().y);
    rig.press(at);
    rig.run(|ui, cx| {
        fairing_widgets::widgets::show(TouchSlider::new(value, range.clone()), ui, cx)
    })?;
    rig.release(at);
    rig.run(|ui, cx| {
        fairing_widgets::widgets::show(TouchSlider::new(value, range.clone()), ui, cx)
    })?;
    rig.run(|ui, cx| {
        fairing_widgets::widgets::show(TouchSlider::new(value, range.clone()), ui, cx)
    })?;
    Ok(())
}

/// Guards that a NaN value (a bad reading upstream) is put right by a touch.
#[test]
fn a_slider_holding_nan_recovers_on_a_tap() -> TestResult {
    let mut rig = Rig::new();
    let mut value = f32::NAN;
    tap_slider_at(&mut rig, &mut value, &(0.0..=100.0), 0.5)?;
    assert!(
        (value - 50.0).abs() < 5.0,
        "a tap in the middle of 0..=100 left {value}"
    );
    Ok(())
}

/// Guards that a range given high to low still edits instead of pinning every tap to one end.
#[test]
fn a_slider_with_a_reversed_range_still_edits() -> TestResult {
    let mut rig = Rig::new();
    let reversed = 100.0_f32..=0.0;
    let mut value = 50.0_f32;
    tap_slider_at(&mut rig, &mut value, &reversed, 0.2)?;
    let left = value;
    tap_slider_at(&mut rig, &mut value, &reversed, 0.8)?;
    let right = value;
    assert!(
        (left - right).abs() > 1.0,
        "taps at 20 % and 80 % of a 100..=0 slider gave {left} and {right}"
    );
    Ok(())
}

// ── NumberField ────────────────────────────────────────────────────────────────────────────

/// How a field is built.
#[derive(Clone, Copy)]
struct Cfg {
    range: (f64, f64),
    step: f64,
    decimals: usize,
}

const ONE_DECIMAL: Cfg = Cfg {
    range: (0.0, 100.0),
    step: 1.0,
    decimals: 1,
};

fn show_field(ui: &mut egui::Ui, cx: &mut WidgetCx<'_>, value: &mut f64, build: &Cfg) -> Response {
    fairing_widgets::widgets::show(
        NumberField::new(value)
            .range(build.range.0..=build.range.1)
            .step(build.step)
            .decimals(build.decimals),
        ui,
        cx,
    )
}

/// Tap the figure in the middle of the field, so it takes the focus.
fn focus_figure(rig: &mut Rig, value: &mut f64, build: &Cfg) -> TestResult<(Rect, bool)> {
    let rect = rig.run(|ui, cx| show_field(ui, cx, value, build).rect)?;
    let middle = rect.center();
    let mut changed = false;
    rig.press(middle);
    changed |= rig.run(|ui, cx| show_field(ui, cx, value, build).changed())?;
    rig.release(middle);
    changed |= rig.run(|ui, cx| show_field(ui, cx, value, build).changed())?;
    changed |= rig.run(|ui, cx| show_field(ui, cx, value, build).changed())?;
    Ok((rect, changed))
}

/// Guards that focusing the figure and leaving it untouched does not round the setpoint to the
/// decimals shown.
#[test]
fn a_number_field_focused_and_left_keeps_its_value() -> TestResult {
    let mut rig = Rig::new();
    let mut value = 12.34_f64;
    let build = ONE_DECIMAL;
    let (_, mut changed) = focus_figure(&mut rig, &mut value, &build)?;
    let away = Pos2::new(700.0, 550.0);
    rig.press(away);
    changed |= rig.run(|ui, cx| show_field(ui, cx, &mut value, &build).changed())?;
    rig.release(away);
    for _ in 0..3 {
        changed |= rig.run(|ui, cx| show_field(ui, cx, &mut value, &build).changed())?;
    }
    assert!(
        (value - 12.34).abs() < 1e-9 && !changed,
        "focus-and-leave changed the value to {value} (changed = {changed})"
    );
    Ok(())
}

/// Guards that a `+` tap while the figure has focus is not undone by the stale figure being
/// committed when the edit lets go.
#[test]
fn a_number_field_step_while_editing_sticks() -> TestResult {
    let mut rig = Rig::new();
    let mut value = 10.0_f64;
    let build = ONE_DECIMAL;
    let (rect, _) = focus_figure(&mut rig, &mut value, &build)?;
    let plus = Pos2::new(rect.max.x - rect.height() * 0.5, rect.center().y);
    rig.press(plus);
    rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    rig.release(plus);
    for _ in 0..3 {
        rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    }
    assert!(
        (value - 11.0).abs() < 1e-9,
        "a + tap while editing left the value at {value}"
    );
    Ok(())
}

/// Guards that a `+` tap on a figure typed but not yet committed steps from the typed number,
/// rather than the typed figure being committed over the step when the edit lets go.
#[test]
fn a_number_field_step_on_a_typed_figure_steps_from_it() -> TestResult {
    let mut rig = Rig::new();
    let mut value = 10.0_f64;
    let build = ONE_DECIMAL;
    let (rect, _) = focus_figure(&mut rig, &mut value, &build)?;
    rig.pending.push(Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    rig.pending.push(Event::Text("20".into()));
    rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    assert!(
        (value - 10.0).abs() < 1e-9,
        "typing alone committed {value}"
    );
    let plus = Pos2::new(rect.max.x - rect.height() * 0.5, rect.center().y);
    rig.press(plus);
    rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    rig.release(plus);
    for _ in 0..3 {
        rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    }
    assert!(
        (value - 21.0).abs() < 1e-9,
        "+ on a typed 20 left the value at {value}"
    );
    Ok(())
}

type FieldSeen = Rc<RefCell<(String, bool, bool)>>;

fn field_painters() -> (WidgetPainters, FieldSeen) {
    let seen: FieldSeen = Rc::default();
    let sink = Rc::clone(&seen);
    let painters = WidgetPainters::new().number_field(move |_, look| {
        *sink.borrow_mut() = (look.figure_text.to_owned(), look.minus.live, look.plus.live);
    });
    (painters, seen)
}

fn tap_end(rig: &mut Rig, value: &mut f64, build: &Cfg, plus: bool) -> TestResult {
    let rect = rig.run(|ui, cx| show_field(ui, cx, value, build).rect)?;
    let x = if plus {
        rect.max.x - rect.height() * 0.5
    } else {
        rect.min.x + rect.height() * 0.5
    };
    let at = Pos2::new(x, rect.center().y);
    rig.press(at);
    rig.run(|ui, cx| show_field(ui, cx, value, build))?;
    rig.release(at);
    rig.run(|ui, cx| show_field(ui, cx, value, build))?;
    rig.run(|ui, cx| show_field(ui, cx, value, build))?;
    Ok(())
}

/// Guards against `-0.0` on a setpoint after float drift (0.3 − 0.1 − 0.1 − 0.1).
#[test]
fn a_number_field_never_shows_negative_zero() -> TestResult {
    let (painters, seen) = field_painters();
    let mut rig = Rig::new().with_painters(painters);
    let mut value = 0.3_f64;
    let build = Cfg {
        range: (-1.0, 1.0),
        step: 0.1,
        decimals: 1,
    };
    for _ in 0..3 {
        tap_end(&mut rig, &mut value, &build, false)?;
    }
    let shown = seen.borrow().0.clone();
    assert_eq!(shown, "0.0", "three steps down from 0.3 (value {value:e})");
    // A value a float error below zero, as a caller's arithmetic leaves it, reads zero too.
    let mut value = -1e-12_f64;
    rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    let shown = seen.borrow().0.clone();
    assert_eq!(shown, "0.0", "a value of {value:e}");
    Ok(())
}

/// Guards that ten `0.1` steps land on the range's end exactly, so `+` is spent where the figure
/// reads the maximum.
#[test]
fn a_number_field_plus_is_spent_at_the_displayed_maximum() -> TestResult {
    let (painters, seen) = field_painters();
    let mut rig = Rig::new().with_painters(painters);
    let mut value = 0.0_f64;
    let build = Cfg {
        range: (0.0, 1.0),
        step: 0.1,
        decimals: 1,
    };
    for _ in 0..10 {
        tap_end(&mut rig, &mut value, &build, true)?;
    }
    let (shown, _, plus_live) = seen.borrow().clone();
    assert_eq!(shown, "1.0");
    assert!(!plus_live, "+ is still live at the end (value {value:?})");
    assert_eq!(value.to_bits(), 1.0_f64.to_bits(), "value {value:?}");
    // A value a float error short of the top, as a caller's arithmetic leaves it, is at the top.
    let mut value = 1.0 - 1e-12_f64;
    rig.run(|ui, cx| show_field(ui, cx, &mut value, &build))?;
    let (shown, _, plus_live) = seen.borrow().clone();
    assert_eq!(shown, "1.0");
    assert!(!plus_live, "+ is still live at {value:?}");
    Ok(())
}

/// A `+` tap with no focus steps by one: the tap lands on the end the tests above aim at.
#[test]
fn a_number_field_plus_tap_steps_once() -> TestResult {
    let mut rig = Rig::new();
    let mut value = 10.0_f64;
    tap_end(&mut rig, &mut value, &ONE_DECIMAL, true)?;
    assert!((value - 11.0).abs() < 1e-9, "value {value}");
    Ok(())
}

// ── TextField ──────────────────────────────────────────────────────────────────────────────

fn drawn_field(password: bool, multiline: bool) -> TestResult<Vec<String>> {
    let mut rig = Rig::new();
    let mut secret = String::from("hunter2-secret");
    let (_, shapes) = rig.run_full(|ui, cx| {
        fairing_widgets::widgets::show(
            TextField::new(&mut secret)
                .password(password)
                .multiline(multiline),
            ui,
            cx,
        )
    })?;
    Ok(texts(&shapes))
}

/// Guards that a multi-line password field stays masked (its rebuilt `TextEdit` dropped the mask).
#[test]
fn a_password_field_is_masked_single_line_and_multi_line() -> TestResult {
    let plain = drawn_field(false, true)?;
    assert!(
        plain.iter().any(|t| t.contains("hunter2")),
        "the plain field did not draw its text at all: {plain:?}"
    );
    for multiline in [false, true] {
        let drawn = drawn_field(true, multiline)?;
        assert!(
            !drawn.iter().any(|t| t.contains("hunter2")),
            "multiline = {multiline}: the password was drawn in plain text: {drawn:?}"
        );
    }
    Ok(())
}

/// One frame of a password field: its rect, whether it has the focus, and the text drawn.
fn secret_frame(
    rig: &mut Rig,
    secret: &mut String,
    reveal: bool,
) -> TestResult<(Rect, bool, Vec<String>)> {
    let (response, shapes) = rig.run_full(|ui, cx| {
        fairing_widgets::widgets::show(TextField::new(secret).password(true).reveal(reveal), ui, cx)
    })?;
    Ok((response.rect, response.has_focus(), texts(&shapes)))
}

/// A tap — press on one frame, release on the next — then a quiet frame.
fn tap_secret(rig: &mut Rig, secret: &mut String, reveal: bool, at: Pos2) -> TestResult {
    rig.press(at);
    secret_frame(rig, secret, reveal)?;
    rig.release(at);
    secret_frame(rig, secret, reveal)?;
    Ok(())
}

/// Where the eye is: the middle of the square at the field's right end.
fn eye_of(rect: Rect) -> Pos2 {
    Pos2::new(rect.right() - rect.height() / 2.0, rect.center().y)
}

/// Guards the reveal button: a tap on the eye shows the password and a second hides it, and
/// neither takes the focus off the field — a separate button would, and the keyboard would drop.
#[test]
fn a_password_field_eye_shows_and_hides_without_losing_the_focus() -> TestResult {
    let mut rig = Rig::new();
    let mut secret = String::from("hunter2-secret");
    let (rect, _, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(!drawn.iter().any(|t| t.contains("hunter2")), "{drawn:?}");
    tap_secret(
        &mut rig,
        &mut secret,
        true,
        rect.left_center() + Vec2::X * 10.0,
    )?;
    let (_, focused, _) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(focused, "a tap on the text did not focus the field");

    tap_secret(&mut rig, &mut secret, true, eye_of(rect))?;
    let (_, focused, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(
        drawn.iter().any(|t| t.contains("hunter2")),
        "a tap on the eye did not show the password: {drawn:?}"
    );
    assert!(focused, "a tap on the eye took the focus off the field");

    tap_secret(&mut rig, &mut secret, true, eye_of(rect))?;
    let (_, focused, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(
        !drawn.iter().any(|t| t.contains("hunter2")),
        "a second tap did not hide it: {drawn:?}"
    );
    assert!(focused, "the second tap took the focus off the field");
    assert_eq!(
        secret, "hunter2-secret",
        "a tap on the eye changed the text"
    );
    Ok(())
}

/// Guards that a shown password does not outlive the field: undrawn for a frame (the prompt
/// closed), it comes back masked for the next person.
#[test]
fn a_shown_password_is_masked_again_once_the_field_goes_away() -> TestResult {
    let mut rig = Rig::new();
    let mut secret = String::from("hunter2-secret");
    let (rect, _, _) = secret_frame(&mut rig, &mut secret, true)?;
    tap_secret(&mut rig, &mut secret, true, eye_of(rect))?;
    let (_, _, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(drawn.iter().any(|t| t.contains("hunter2")), "{drawn:?}");
    rig.run(|_, _| ())?;
    let (_, _, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(
        !drawn.iter().any(|t| t.contains("hunter2")),
        "the field came back with the password in the clear: {drawn:?}"
    );
    Ok(())
}

/// Guards `reveal(false)`: no eye, so a tap at the right end leaves the password masked.
#[test]
fn a_password_field_without_the_eye_stays_masked() -> TestResult {
    let mut rig = Rig::new();
    let mut secret = String::from("hunter2-secret");
    let (rect, _, _) = secret_frame(&mut rig, &mut secret, false)?;
    tap_secret(&mut rig, &mut secret, false, eye_of(rect))?;
    let (_, _, drawn) = secret_frame(&mut rig, &mut secret, false)?;
    assert!(!drawn.iter().any(|t| t.contains("hunter2")), "{drawn:?}");
    Ok(())
}

/// Guards that a painter is told about the eye, and that the eye works under a painter too.
#[test]
fn a_text_field_painter_sees_the_reveal_state() -> TestResult {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let painters =
        WidgetPainters::new().text_field(move |_, look| sink.borrow_mut().push(look.reveal));
    let mut rig = Rig::new().with_painters(painters);
    let mut secret = String::from("hunter2-secret");
    let (rect, _, _) = secret_frame(&mut rig, &mut secret, true)?;
    tap_secret(&mut rig, &mut secret, true, eye_of(rect))?;
    let (_, _, drawn) = secret_frame(&mut rig, &mut secret, true)?;
    assert!(drawn.iter().any(|t| t.contains("hunter2")), "{drawn:?}");
    let seen = seen.borrow();
    assert_eq!(seen.first(), Some(&Some(false)), "{seen:?}");
    assert_eq!(seen.last(), Some(&Some(true)), "{seen:?}");
    Ok(())
}

// ── AnimationStore ─────────────────────────────────────────────────────────────────────────

/// Guards that one NaN target does not poison an id for good.
#[test]
fn the_animation_store_recovers_after_a_nan_target() {
    let mut store = AnimationStore::new();
    let id = egui::Id::unique("nan");
    let tween = Tween::cubic_out(Duration::from_millis(100));
    let _ = store.animate(id, f32::NAN, tween, 0);
    let first = store.animate(id, 1.0, tween, 0);
    assert!(
        (first - 1.0).abs() < 1e-6,
        "there is nothing to tween from, so it lands: {first}"
    );
    let mut last = f32::NAN;
    for frame in 1..60 {
        store.tick(DT, frame);
        last = store.animate(id, 1.0, tween, frame);
    }
    assert!(
        (last - 1.0).abs() < 1e-3,
        "after a second of asking for 1.0 the value is {last}"
    );
}

// ── IconSet ────────────────────────────────────────────────────────────────────────────────

/// Guards that two registered icons sharing a name each draw their own path (the polyline cache
/// was keyed on the name).
#[test]
fn custom_icons_sharing_a_name_draw_as_themselves() -> TestResult {
    use fairing_widgets::icons::{CustomIconId, IconDef, IconRef, IconStyle, Seg};
    static FLAT: [Seg; 2] = [Seg::M(4.0, 12.0), Seg::L(20.0, 12.0)];
    static TALL: [Seg; 2] = [Seg::M(12.0, 4.0), Seg::L(12.0, 20.0)];
    let mut rig = Rig::new();
    let flat = rig.icons.register(IconDef {
        name: "shared-glyph",
        segs: &FLAT,
        fill: false,
    });
    let tall = rig.icons.register(IconDef {
        name: "shared-glyph",
        segs: &TALL,
        fill: false,
    });
    let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(48.0));
    let draw = |rig: &mut Rig, id: CustomIconId| -> TestResult<Option<[Pos2; 2]>> {
        let (_, shapes) = rig.run_full(|ui, cx| {
            cx.icons.paint(
                ui.painter(),
                rect,
                &IconRef::Custom(id),
                &IconStyle::sized(48.0),
                cx.theme,
                fairing_widgets::kernel::SecurityContext::public(),
            )
        })?;
        Ok(shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::LineSegment { points, .. } => Some(*points),
            _ => None,
        }))
    };
    let first = draw(&mut rig, flat)?;
    let Some([a0, a1]) = first else {
        return Err("the first icon drew no line segment".into());
    };
    let Some([b0, b1]) = draw(&mut rig, tall)? else {
        return Err("the second icon drew no line segment".into());
    };
    assert!((a0.y - a1.y).abs() < 0.5, "the flat icon: {a0:?}-{a1:?}");
    assert!(
        (b0.x - b1.x).abs() < 0.5,
        "the tall icon was drawn as {b0:?}-{b1:?}, the flat icon's line"
    );
    Ok(())
}

// ── Retired interaction sessions ───────────────────────────────────────────────────────────
//
// A press whose release never arrived (a lost touch-up) is followed by a fresh press with no
// release in between. The fresh press must start a new session: the old one is retired, not
// continued. And a session interrupted by a disabled parent must not resume once it is enabled.

/// Frames enough to cross the default long-press threshold (500 ms) at 60 fps.
const HOLD_FRAMES: usize = 45;

/// One pattern pad frame inside a parent that may be disabled: the first row's dot centres and
/// whether it submitted.
fn pattern_frame(
    rig: &mut Rig,
    path: &mut Vec<u8>,
    parent: bool,
) -> TestResult<([Option<Pos2>; 3], bool)> {
    rig.run(|ui, cx| {
        ui.add_enabled_ui(parent, |ui| {
            let result = fairing_widgets::widgets::show(
                fairing_widgets::widgets::PatternPad::new(path).min_points(2),
                ui,
                cx,
            );
            let centers = [0, 1, 2].map(|dot| result.dot_center(dot));
            (centers, result.submitted)
        })
        .inner
    })
}

/// Guards the pattern trace's `Press` lifetime: a fresh press after a lost release starts a new
/// path from where it came down, rather than extending the old one.
#[test]
fn a_fresh_pattern_press_after_a_lost_release_starts_a_new_path() -> TestResult {
    let mut rig = Rig::new();
    let mut path = Vec::new();
    let ([Some(a), Some(b), Some(c)], _) = pattern_frame(&mut rig, &mut path, true)? else {
        return Err("the pad did not report its first row of dots".into());
    };
    rig.press(a);
    pattern_frame(&mut rig, &mut path, true)?;
    rig.pending.push(Event::PointerMoved(b));
    pattern_frame(&mut rig, &mut path, true)?;
    assert_eq!(path, [0, 1], "the first stroke was not drawn");
    // The release of that stroke was lost: the next thing heard is a fresh press.
    rig.press(c);
    pattern_frame(&mut rig, &mut path, true)?;
    assert_eq!(
        path,
        [2],
        "a fresh press continued the old trace instead of starting a new one"
    );
    rig.release(c);
    let (_, submitted) = pattern_frame(&mut rig, &mut path, true)?;
    assert!(
        !submitted,
        "a one-dot path submitted: the old trace was continued to {path:?}"
    );
    Ok(())
}

/// Guards that the pattern trace's lease reads the parent's enabled state: a parent disabled for
/// one frame mid-stroke retires the trace, and the later release submits nothing.
#[test]
fn a_pattern_interrupted_by_a_disabled_parent_cannot_submit_on_release() -> TestResult {
    let mut rig = Rig::new();
    let mut path = Vec::new();
    let ([Some(a), Some(b), _], _) = pattern_frame(&mut rig, &mut path, true)? else {
        return Err("the pad did not report its first row of dots".into());
    };
    rig.press(a);
    pattern_frame(&mut rig, &mut path, true)?;
    rig.pending.push(Event::PointerMoved(b));
    pattern_frame(&mut rig, &mut path, true)?;
    assert_eq!(path, [0, 1], "the stroke was not drawn");
    let (_, during) = pattern_frame(&mut rig, &mut path, false)?;
    rig.release(b);
    let (_, after) = pattern_frame(&mut rig, &mut path, true)?;
    assert!(
        !during && !after,
        "a trace interrupted by a disabled parent submitted (during: {during}, after: {after})"
    );
    // A fresh stroke still works.
    rig.press(a);
    pattern_frame(&mut rig, &mut path, true)?;
    rig.pending.push(Event::PointerMoved(b));
    pattern_frame(&mut rig, &mut path, true)?;
    rig.release(b);
    let (_, submitted) = pattern_frame(&mut rig, &mut path, true)?;
    assert!(
        submitted,
        "a fresh stroke did not submit after the interruption"
    );
    Ok(())
}

/// One long-press button frame: its rect and whether the hold completed.
fn hold_frame(rig: &mut Rig) -> TestResult<(Rect, bool)> {
    rig.run(|ui, cx| {
        let result = fairing_widgets::widgets::show(
            fairing_widgets::widgets::BigButton::new("hold").long_press(Duration::from_millis(100)),
            ui,
            cx,
        );
        (result.response.rect, result.long_pressed())
    })
}

/// Guards the long-press button's `Press` lifetime: a completed hold whose release was lost does
/// not swallow the next press — the fresh press fills the ring again and completes again.
#[test]
fn a_fresh_press_after_a_lost_release_completes_a_new_hold() -> TestResult {
    let mut rig = Rig::new();
    let (rect, _) = hold_frame(&mut rig)?;
    let mut completions = 0;
    rig.press(rect.center());
    for _ in 0..HOLD_FRAMES {
        completions += usize::from(hold_frame(&mut rig)?.1);
    }
    assert_eq!(completions, 1, "the first hold did not complete once");
    // The release was lost: the next thing heard is a fresh press on the same button.
    rig.press(rect.center());
    for _ in 0..HOLD_FRAMES {
        completions += usize::from(hold_frame(&mut rig)?.1);
    }
    assert_eq!(
        completions, 2,
        "the fresh press inherited the completed hold and never completed"
    );
    Ok(())
}

/// One list row frame inside a parent that may be disabled: its rect, tap and long press.
fn row_frame(rig: &mut Rig, parent: bool) -> TestResult<(Rect, bool, bool)> {
    rig.run(|ui, cx| {
        ui.add_enabled_ui(parent, |ui| {
            let row = fairing_widgets::widgets::ListRow::new("row").show_with_long_press(ui, cx);
            (row.response.rect, row.tapped, row.long_pressed)
        })
        .inner
    })
}

/// Holds the row for `frames` frames, counting long presses.
fn hold_row(rig: &mut Rig, frames: usize) -> TestResult<usize> {
    let mut fired = 0;
    for _ in 0..frames {
        fired += usize::from(row_frame(rig, true)?.2);
    }
    Ok(fired)
}

/// Guards the list row's long-press `Press` lifetime: after a long press whose release was lost,
/// a fresh press is timed from its own start, fires its own long press, and a quick one is a tap.
#[test]
fn a_fresh_row_press_after_a_lost_release_is_timed_afresh() -> TestResult {
    let mut rig = Rig::new();
    let (rect, _, _) = row_frame(&mut rig, true)?;
    let at = rect.center();
    rig.press(at);
    assert_eq!(hold_row(&mut rig, HOLD_FRAMES)?, 1, "the first long press");
    // The release was lost: the next thing heard is a fresh press on the same row.
    rig.press(at);
    assert_eq!(
        hold_row(&mut rig, HOLD_FRAMES)?,
        1,
        "the fresh press inherited the fired long press and never fired its own"
    );
    // Lost again, and this time the fresh press is a quick tap.
    rig.press(at);
    row_frame(&mut rig, true)?;
    rig.release(at);
    let (_, tapped, _) = row_frame(&mut rig, true)?;
    assert!(
        tapped,
        "a quick fresh press read the old press's long press and was not a tap"
    );
    Ok(())
}

/// Guards that the list row's press lease reads the row's enabled state: a parent disabled for
/// one frame mid-press retires the press, so continuing to hold never fires a long press.
#[test]
fn a_row_press_interrupted_by_a_disabled_parent_never_becomes_a_long_press() -> TestResult {
    let mut rig = Rig::new();
    let (rect, _, _) = row_frame(&mut rig, true)?;
    let at = rect.center();
    rig.press(at);
    assert_eq!(hold_row(&mut rig, 5)?, 0, "fired before the threshold");
    let (_, _, during) = row_frame(&mut rig, false)?;
    assert!(!during, "a disabled row fired a long press");
    assert_eq!(
        hold_row(&mut rig, HOLD_FRAMES)?,
        0,
        "a press interrupted by a disabled parent fired a long press"
    );
    rig.release(at);
    row_frame(&mut rig, true)?;
    // A fresh press still fires.
    rig.press(at);
    assert_eq!(
        hold_row(&mut rig, HOLD_FRAMES)?,
        1,
        "a fresh press did not fire after the interruption"
    );
    Ok(())
}

/// One search dropdown frame: the trigger's rect, the chosen index, and the text drawn.
fn search_frame(rig: &mut Rig, selected: &mut usize) -> TestResult<(Rect, Vec<String>)> {
    use fairing_widgets::widgets::{Dropdown, Opener};
    let (rect, shapes) = rig.run_full(|ui, cx| {
        fairing_widgets::widgets::show(
            Dropdown::new("search", &["Alpha", "Bravo", "Charlie"], selected)
                .opener(Opener::Search),
            ui,
            cx,
        )
        .rect
    })?;
    Ok((rect, texts(&shapes)))
}

/// Guards that closing a search forgets its query even when it is reopened on the very next pass
/// — the query's lease would otherwise still be live and the old filter would come back.
#[test]
fn a_search_reopened_on_the_next_pass_shows_the_whole_list() -> TestResult {
    let mut rig = Rig::new();
    let mut selected = 0;
    let settle = |rig: &mut Rig, selected: &mut usize| -> TestResult<Vec<String>> {
        let mut drawn = Vec::new();
        for _ in 0..30 {
            drawn = search_frame(rig, selected)?.1;
        }
        Ok(drawn)
    };
    let (trigger, _) = search_frame(&mut rig, &mut selected)?;
    for _ in 0..2 {
        // Open, then tap the head (over the trigger) to focus the field.
        rig.press(trigger.center());
        search_frame(&mut rig, &mut selected)?;
        rig.release(trigger.center());
        settle(&mut rig, &mut selected)?;
    }
    rig.pending.push(Event::Text("char".into()));
    let drawn = settle(&mut rig, &mut selected)?;
    assert!(
        drawn.iter().any(|t| t == "Charlie") && !drawn.iter().any(|t| t == "Bravo"),
        "typing did not narrow the list: {drawn:?}"
    );
    // Pick Charlie, which closes the search on the release's pass; the very next pass is a whole
    // tap (press and release together) on the trigger that opens it again.
    let (_, shapes) = rig.run_full(|ui, cx| {
        fairing_widgets::widgets::show(
            fairing_widgets::widgets::Dropdown::new(
                "search",
                &["Alpha", "Bravo", "Charlie"],
                &mut selected,
            )
            .opener(fairing_widgets::widgets::Opener::Search),
            ui,
            cx,
        )
    })?;
    let charlie = shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "Charlie" && !trigger.contains(t.pos) => {
                Some(t.galley.rect.translate(t.pos.to_vec2()).center())
            }
            _ => None,
        })
        .ok_or("the Charlie row was not drawn")?;
    rig.press(charlie);
    search_frame(&mut rig, &mut selected)?;
    rig.release(charlie);
    search_frame(&mut rig, &mut selected)?;
    assert_eq!(selected, 2, "tapping Charlie did not pick it");
    let at = trigger.center();
    rig.press(at);
    rig.pending.push(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::default(),
    });
    let drawn = settle(&mut rig, &mut selected)?;
    assert!(
        drawn.iter().any(|t| t == "Alpha") && drawn.iter().any(|t| t == "Bravo"),
        "reopened on the next pass, the search kept the old query: {drawn:?}"
    );
    Ok(())
}

/// The release that ends a long press and the next press can arrive in the same frame. The
/// release is not a tap, and the new press is timed from its own start and fires its own long
/// press.
#[test]
fn a_row_press_that_follows_a_long_press_in_one_frame_is_timed_afresh() -> TestResult {
    let mut rig = Rig::new();
    let (rect, _, _) = row_frame(&mut rig, true)?;
    let at = rect.center();
    rig.press(at);
    assert_eq!(hold_row(&mut rig, HOLD_FRAMES)?, 1, "the first long press");
    rig.release(at);
    rig.press(at);
    let (_, tapped, _) = row_frame(&mut rig, true)?;
    assert!(!tapped, "the release that ended a long press was a tap");
    assert_eq!(
        hold_row(&mut rig, HOLD_FRAMES)?,
        1,
        "the press that followed in the same frame never fired"
    );
    // A next press that comes down outside the row starts nothing here.
    rig.release(at);
    rig.press(rect.left_bottom() + egui::vec2(10.0, 40.0));
    assert_eq!(
        hold_row(&mut rig, HOLD_FRAMES)?,
        0,
        "a press outside the row fired its long press"
    );
    Ok(())
}

/// The release that ends a completed hold and the next press can arrive in the same frame. The
/// next press fills the ring again and completes again.
#[test]
fn a_hold_that_follows_a_completed_hold_in_one_frame_completes_again() -> TestResult {
    let mut rig = Rig::new();
    let (rect, _) = hold_frame(&mut rig)?;
    let mut completions = 0;
    rig.press(rect.center());
    for _ in 0..HOLD_FRAMES {
        completions += usize::from(hold_frame(&mut rig)?.1);
    }
    assert_eq!(completions, 1, "the first hold did not complete once");
    rig.release(rect.center());
    rig.press(rect.center());
    for _ in 0..HOLD_FRAMES {
        completions += usize::from(hold_frame(&mut rig)?.1);
    }
    assert_eq!(
        completions, 2,
        "the press that followed in the same frame never completed"
    );
    // A next press that comes down outside the button starts nothing here.
    rig.release(rect.center());
    rig.press(rect.right_bottom() + egui::vec2(10.0, 40.0));
    for _ in 0..HOLD_FRAMES {
        completions += usize::from(hold_frame(&mut rig)?.1);
    }
    assert_eq!(completions, 2, "a press outside the button completed it");
    Ok(())
}

/// An instant hold completes on the frame its press comes down, so a press that shares a frame
/// with a release has to be on the button itself to count.
#[test]
fn an_instant_hold_ignores_a_press_outside_it_that_shares_a_release_frame() -> TestResult {
    fn frame(rig: &mut Rig) -> TestResult<(Rect, bool)> {
        covered(rig, false)
    }
    // With `cover`, a foreground area lies over the button and takes presses there.
    fn covered(rig: &mut Rig, cover: bool) -> TestResult<(Rect, bool)> {
        rig.run(|ui, cx| {
            let result = fairing_widgets::widgets::show(
                fairing_widgets::widgets::BigButton::new("now").long_press(Duration::ZERO),
                ui,
                cx,
            );
            let rect = result.response.rect;
            if cover {
                egui::Area::new(egui::Id::unique("cover"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        ui.allocate_exact_size(rect.size(), egui::Sense::click());
                    });
            }
            (rect, result.long_pressed())
        })
    }
    let mut rig = Rig::new();
    let (rect, _) = frame(&mut rig)?;
    rig.press(rect.center());
    let mut completions = 0;
    for _ in 0..3 {
        completions += usize::from(frame(&mut rig)?.1);
    }
    rig.release(rect.center());
    rig.press(rect.right_bottom() + egui::vec2(10.0, 40.0));
    for _ in 0..4 {
        completions += usize::from(frame(&mut rig)?.1);
    }
    assert_eq!(completions, 1, "a press outside the button completed it");
    // A next press on something drawn over the button does not reach it either.
    rig.release(rect.center());
    covered(&mut rig, true)?;
    rig.press(rect.center());
    covered(&mut rig, true)?;
    rig.release(rect.center());
    rig.press(rect.center());
    for _ in 0..4 {
        completions += usize::from(covered(&mut rig, true)?.1);
    }
    assert_eq!(
        completions, 1,
        "a press on a cover over the button completed it"
    );
    Ok(())
}

/// A held press eases down to the theme's press scale and a release eases back to full size.
#[test]
fn press_scale_eases_to_the_token_and_back() -> TestResult {
    let mut rig = Rig::new();
    let token = rig.theme.motion.press_scale;
    assert!(token < 1.0, "precondition: the theme shrinks a press");
    let id = egui::Id::unique("pressed");
    let mut scale = 1.0;
    for _ in 0..120 {
        scale = rig.run(|_, cx| fairing_widgets::widgets::press_scale(cx, id, true))?;
    }
    assert!(
        (scale - token).abs() < 1e-3,
        "held at {scale}, wanted {token}"
    );
    for _ in 0..120 {
        scale = rig.run(|_, cx| fairing_widgets::widgets::press_scale(cx, id, false))?;
    }
    assert!((scale - 1.0).abs() < 1e-3, "released at {scale}, wanted 1");
    Ok(())
}

/// A focused field that becomes disabled gives the focus up, so typing cannot reach it, and it
/// does not take the focus back when it is enabled again.
#[test]
fn a_disabled_text_field_gives_up_the_focus() -> TestResult {
    let mut rig = Rig::new();
    let mut text = String::from("draft");
    let frame = |rig: &mut Rig, text: &mut String, enabled: bool| {
        rig.run(|ui, cx| {
            if !enabled {
                ui.disable();
            }
            let response = fairing_widgets::widgets::show(TextField::new(text), ui, cx);
            (response.rect, response.id)
        })
    };
    let (rect, id) = frame(&mut rig, &mut text, true)?;
    let at = rect.left_center() + Vec2::X * 10.0;
    rig.press(at);
    frame(&mut rig, &mut text, true)?;
    rig.release(at);
    frame(&mut rig, &mut text, true)?;
    assert!(
        rig.ctx.memory(|m| m.has_focus(id)),
        "precondition: a tap focused the field"
    );
    frame(&mut rig, &mut text, false)?;
    assert!(
        !rig.ctx.memory(|m| m.has_focus(id)),
        "a disabled field kept the focus"
    );
    frame(&mut rig, &mut text, true)?;
    assert!(
        !rig.ctx.memory(|m| m.has_focus(id)),
        "the focus came back without a tap"
    );
    Ok(())
}
