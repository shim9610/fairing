//! The M2 OSK integration test — the OSK, the widgets and the rest of A7 (A5 · A7).
//!
//! The cases: a `TextEdit` tap → the OSK shows
//! plus `PaneInfo.inset_bottom`, the show curve (frame 5 = `osk_h × CubicOut(83.3/180)`), the 60 ms focus-gap
//! debounce, `OskMode::Off` and `Manual` plus the nav `Custom("osk")` toggle, key taps injecting (a letter, ⌫,
//! ⏭ and a face change), the switch's 140 ms, a drag confirming, a long press completing at 500 ms and
//! cancelling at 300 ms, the slider at 1:1, the parametric crossfade at 120 ms and the theme interpolating over
//! 200 ms, and closing with back or the Hide key and staying closed.
//!
//! The rules: `fairing::Result<()>`, and positions come from `osk().key_rect` / `status_bar().item_rect` /
//! `nav_bar().item_rect` and **the `response.rect` the widget gave back** — never from a copy of the layout formula.
// Turning the `osk` feature off drops this target from the build too (checked by `--no-default-features --all-targets`).
#![cfg(feature = "osk")]

use fairing::chrome::{NavItem, NavStyle};
use fairing::motion::Easing;
use fairing::osk::OskLayout;
use fairing::screen::OskMode;
use fairing::testing::{single_level_access, Harness, FRAME_DT_F32};
use fairing::widgets::{BigButton, Switch, TouchSlider};
use fairing::{screen, ChromePolicy, Cx, LaunchAction, Services, ShellEvent};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// The long press the widget harness's button asks for.
const LONG_PRESS: Duration = Duration::from_millis(500);

/// `Option` → `Result` (the tests do not use `unwrap`).
fn need<T>(value: Option<T>, what: &str) -> fairing::Result<T> {
    value.ok_or_else(|| fairing::Error::Config(format!("missing: {what}")))
}

// ------------------------------------------------------------ the form screen

/// What a screen with two `TextEdit`s leaves behind each frame.
struct Form {
    a: String,
    b: String,
    rect_a: egui::Rect,
    rect_b: egui::Rect,
    inset: f32,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            a: String::new(),
            b: String::new(),
            rect_a: egui::Rect::NOTHING,
            rect_b: egui::Rect::NOTHING,
            inset: 0.0,
        }
    }
}

/// Two `TextEdit`s plus some empty space. `reduce` turns the animations on and off.
fn form_harness(
    reduce: bool,
    policy: ChromePolicy,
) -> fairing::Result<(Harness, Rc<RefCell<Form>>)> {
    let mut config = single_level_access();
    config.motion.reduce = reduce;
    form_harness_on(config, policy)
}

/// The same on a config of the test's own.
fn form_harness_on(
    config: fairing::ShellConfig,
    policy: ChromePolicy,
) -> fairing::Result<(Harness, Rc<RefCell<Form>>)> {
    let mut h = Harness::new(config, Services::null())?;
    let form = Rc::new(RefCell::new(Form::default()));
    let seen = Rc::clone(&form);
    h.shell.add(
        screen("form", move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let state = &mut *seen.borrow_mut();
            state.inset = cx.pane.inset_bottom;
            let a = ui.add_sized(
                [300.0, 48.0],
                egui::TextEdit::singleline(&mut state.a).id_salt("a"),
            );
            state.rect_a = a.rect;
            let b = ui.add_sized(
                [300.0, 48.0],
                egui::TextEdit::singleline(&mut state.b).id_salt("b"),
            );
            state.rect_b = b.rect;
        })
        .chrome(policy),
    );
    h.shell.handle().launch(LaunchAction::open("form"));
    // Until the transition (A2) is over — with `reduce = false` it takes 220 ms.
    h.run_for(0.5);
    Ok((h, form))
}

/// Press → release → settle, three frames (the same as the harness's `tap`, but it does not read the coordinates back).
fn tap(h: &mut Harness, pos: egui::Pos2) {
    h.press(pos);
    h.frame();
    h.release(pos);
    h.frame();
    h.frame();
}

/// It runs to the frame where the OSK starts to show (the tween has advanced once on that frame).
fn run_until_shown(h: &mut Harness, max: usize) -> bool {
    for _ in 0..max {
        h.frame();
        if h.shell.osk().is_shown() {
            return true;
        }
    }
    false
}

// ------------------------------------------------------------------ show and inset

/// The skeleton smoke test, widened: tapping a `TextEdit` shows the OSK and the screen gets an `inset_bottom`.
/// The inset is passed **every frame** and the content Rect does not shrink.
#[test]
fn tapping_a_text_edit_shows_the_osk_and_insets_the_pane() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let content_before = h.shell.layout().content;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(h.shell.osk().is_shown(), "the OSK's target is shown");
    let osk_rect = need(h.shell.layout().osk, "Layout.osk")?;
    let inset = form.borrow().inset;
    assert!(inset > 0.0, "inset_bottom = {inset}");
    assert!(
        (inset - h.shell.osk().inset_bottom()).abs() < 0.01,
        "what the screen gets = Osk::inset_bottom"
    );
    assert_eq!(
        h.shell.layout().content,
        content_before,
        "the content is not pushed"
    );
    let nav = need(h.shell.layout().nav, "Layout.nav")?;
    assert!(
        osk_rect.max.y <= nav.min.y + 0.01,
        "the OSK is above the nav bar: osk={osk_rect:?} nav={nav:?}"
    );
    // Passed every frame: one more frame and the value is still there.
    h.frame();
    assert!((form.borrow().inset - inset).abs() < 0.01);
    Ok(())
}

/// A toast while the keyboard is up stands **on the keyboard**, not over its keys: the content is
/// not pushed, so the stack's floor is the keyboard's top rather than the content's
/// bottom.
#[test]
fn a_toast_stands_on_the_keyboard() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    let osk = need(h.shell.layout().osk, "Layout.osk")?;
    h.shell.toast("Saved");
    h.frames(3);
    let toast = need(
        h.shell.toasts().visible().first().map(|t| t.rect),
        "the toast",
    )?;
    assert!(
        toast.max.y <= osk.min.y + 0.01,
        "the toast is above the keyboard: toast={toast:?} osk={osk:?}"
    );
    assert!(
        toast.max.y > osk.min.y - 40.0,
        "and stands on it rather than at the top: toast={toast:?} osk={osk:?}"
    );
    // The keyboard goes, and the toast comes back down to the content's bottom.
    h.shell.hide_osk();
    h.frames(30);
    let content = h.shell.layout().content;
    let toast = need(
        h.shell.toasts().visible().first().map(|t| t.rect),
        "the toast after the keyboard went",
    )?;
    assert!(
        toast.max.y > osk.min.y + 1.0 && toast.max.y <= content.max.y,
        "back at the content's bottom: toast={toast:?} content={content:?}"
    );
    Ok(())
}

/// A keyboard that leaves no room above it — a short panel, or `height_ratio = 1` here. Pushed up
/// past the content, the toast would go under the status bar and off the top of the screen; it
/// comes down over the keyboard's top rows instead, below the status bar.
#[test]
fn a_toast_stays_below_the_status_bar_over_a_tall_keyboard() -> fairing::Result<()> {
    let mut config = single_level_access();
    config.motion.reduce = true;
    config.osk.height_ratio = 1.0;
    // Rows that big, so the keyboard outgrows the content whatever the finger size: the floor wins
    // over the one-and-a-half-finger cap.
    config.osk.min_key_px = 140.0;
    let (mut h, form) = form_harness_on(config, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    let osk = need(h.shell.layout().osk, "Layout.osk")?;
    let content = h.shell.layout().content;
    assert!(
        osk.min.y < content.min.y,
        "the keyboard covers the content: osk={osk:?} content={content:?}"
    );
    h.shell.toast("Saved");
    h.frames(3);
    let toast = need(
        h.shell.toasts().visible().first().map(|t| t.rect),
        "the toast",
    )?;
    assert!(
        toast.min.y >= content.min.y - 0.01 && toast.max.y <= content.max.y + 0.01,
        "the toast is inside the content, below the status bar: toast={toast:?} content={content:?}"
    );
    Ok(())
}

// ------------------------------------------------------------------ show curve and debounce

/// A5: on frame 5 (≈83 ms) after the show trigger, `inset_bottom == osk_h × CubicOut(83.3/180)`; a focus gap of
/// 60 ms that comes back gives no hide (the 100 ms debounce).
#[test]
fn osk_show_curve_at_frame_five_and_debounce() -> fairing::Result<()> {
    let (mut h, form) = form_harness(false, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    let empty = h.shell.layout().content.center() + egui::vec2(0.0, 120.0);
    h.press(field);
    h.frame();
    h.release(field);
    assert!(run_until_shown(&mut h, 10), "a tap shows the OSK");
    // The tween has advanced once (= 1 frame) here. Four more = 5 frames.
    h.frames(4);
    let osk_h = h.shell.osk().height();
    // The show tween's length from the token, not a copy of its default.
    let show = h.shell.theme().motion.osk_show.duration.as_secs_f32();
    let expected = osk_h * Easing::CubicOut.apply(5.0 * FRAME_DT_F32 / show);
    let got = h.shell.osk().inset_bottom();
    assert!(
        (got - expected).abs() < 1.0,
        "frame 5: {got} != {expected} (osk_h = {osk_h})"
    );
    h.run_for(0.3);
    assert!(
        (h.shell.osk().inset_bottom() - osk_h).abs() < 0.5,
        "180 ms later it is fully open"
    );
    assert!(!h.shell.osk().is_animating());

    // A 60 ms focus gap and back: inside the debounce (100 ms), so it does not hide.
    tap(&mut h, empty);
    assert!(
        h.shell.osk().is_shown(),
        "tapping empty space and losing focus keeps it for 100 ms"
    );
    tap(&mut h, field);
    assert!(h.shell.osk().is_shown());
    assert!(
        (h.shell.osk().inset_bottom() - osk_h).abs() < 0.5,
        "it did not go back down"
    );
    Ok(())
}

/// `OskMode::Off` does not show on focus. In Manual mode, focus alone does not show
/// the keyboard, while the nav item's Custom("osk") action toggles it.
#[test]
fn osk_mode_off_and_manual_toggle() -> fairing::Result<()> {
    let off = ChromePolicy {
        osk: OskMode::Off,
        ..ChromePolicy::default()
    };
    let (mut h, form) = form_harness(true, off)?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(!h.shell.osk().is_shown(), "an Off screen has no OSK");
    assert!(h.shell.layout().osk.is_none());

    let manual = ChromePolicy {
        osk: OskMode::Manual,
        ..ChromePolicy::default()
    };
    let (mut h, form) = form_harness(true, manual)?;
    h.shell.set_nav_style(NavStyle::Buttons {
        items: vec![
            NavItem::Back,
            NavItem::Home,
            NavItem::Custom("osk".to_owned()),
        ],
    });
    h.frames(2);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(!h.shell.osk().is_shown(), "Manual does not open from focus");
    let item = need(
        h.shell
            .nav_bar()
            .item_rect(&NavItem::Custom("osk".to_owned())),
        "nav Custom(osk)",
    )?;
    let _ = h.shell.poll_events();
    tap(&mut h, item.center());
    assert!(h.shell.osk().is_shown(), "a nav item tap opens it");
    assert!(h
        .shell
        .poll_events()
        .iter()
        .any(|e| matches!(e, ShellEvent::OskToggled(true))));
    tap(&mut h, item.center());
    assert!(!h.shell.osk().is_shown(), "one more tap closes it");
    Ok(())
}

// ------------------------------------------------------------------ key taps

/// A key tap → the letter goes into the focused field. ⌫ clears it, ⏭ moves to the next field, ⇧ changes face.
#[test]
fn osk_key_tap_injects_text_into_the_focused_edit() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(h.shell.osk().is_visible());

    let q = need(h.shell.osk().key_rect("q"), "key q")?;
    tap(&mut h, q.center());
    assert_eq!(
        form.borrow().a,
        "q",
        "a key tap goes into the focused field"
    );

    // Typing on keeps the focus alive.
    let w = need(h.shell.osk().key_rect("w"), "key w")?;
    tap(&mut h, w.center());
    assert_eq!(form.borrow().a, "qw");

    let back = need(h.shell.osk().key_rect("⌫"), "key ⌫")?;
    tap(&mut h, back.center());
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "", "⌫ empties it");

    // ⇧ → the upper-case face; one letter and it comes back to lower case.
    let shift = need(h.shell.osk().key_rect("⇧"), "key ⇧")?;
    tap(&mut h, shift.center());
    assert_eq!(h.shell.osk().face(), 1, "the face changed");
    let upper_q = need(h.shell.osk().key_rect("Q"), "key Q")?;
    tap(&mut h, upper_q.center());
    assert_eq!(form.borrow().a, "Q");
    assert_eq!(
        h.shell.osk().face(),
        0,
        "the lower-case face after one letter"
    );

    // ⏭ = Tab → the focus moves to the next field.
    let next = need(h.shell.osk().key_rect("⏭"), "key ⏭")?;
    tap(&mut h, next.center());
    let q = need(h.shell.osk().key_rect("q"), "key q")?;
    tap(&mut h, q.center());
    assert_eq!(form.borrow().a, "Q", "the first field is as it was");
    assert_eq!(form.borrow().b, "q", "it goes into the second field");
    Ok(())
}

fn numpad_form() -> fairing::Result<(Harness, Rc<RefCell<Form>>)> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::NumPad {
        decimal: true,
        sign: false,
    });
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(h.shell.osk().is_visible());
    Ok((h, form))
}

fn touch(h: &mut Harness, phase: egui::TouchPhase, pos: egui::Pos2) {
    h.push_event(egui::Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(0),
        phase,
        pos,
        force: None,
    });
    match phase {
        egui::TouchPhase::Start => h.press(pos),
        egui::TouchPhase::Move => h.move_to(pos),
        egui::TouchPhase::End => h.release(pos),
        egui::TouchPhase::Cancel => h.push_event(egui::Event::PointerGone),
    }
    h.frame();
}

#[test]
fn drifting_touches_still_type_on_the_numpad_left_column() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    let edge = h.shell.layout().edge_zones[2];
    for label in ["1", "4", "7"] {
        let rect = need(h.shell.osk().key_rect(label), "numpad digit")?;
        let start = egui::pos2(edge.right() - 1.0, rect.center().y);
        let moved = start + egui::vec2(9.0, 0.0);
        assert!(
            rect.contains(start) && rect.contains(moved),
            "{label}: {rect:?}, edge {edge:?}"
        );
        let layer = need(h.ctx.layer_id_at(start), "keyboard layer")?;
        assert_eq!(layer.id, egui::Id::unique("fairing.osk"));
        touch(&mut h, egui::TouchPhase::Start, start);
        touch(&mut h, egui::TouchPhase::Move, moved);
        touch(&mut h, egui::TouchPhase::End, moved);
        h.frame();
    }
    assert_eq!(form.borrow().a, "147");
    Ok(())
}

#[test]
fn numpad_backspace_repeats_at_deadlines_and_stops_when_the_touch_ends() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text("1234567890");
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
    touch(&mut h, egui::TouchPhase::Start, back.center());
    h.frame();
    assert_eq!(form.borrow().a, "123456789");
    h.sleep(0.58);
    h.frames(2);
    assert_eq!(form.borrow().a, "123456");
    touch(&mut h, egui::TouchPhase::End, back.center());
    h.run_for(0.6);
    assert_eq!(form.borrow().a, "123456", "release adds no deletion");
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "12345", "a short tap deletes once");
    Ok(())
}

#[test]
fn numpad_press_buttons_own_their_edge_touches_until_release() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    let key = need(h.shell.osk().key_rect("1"), "key 1")?;
    let edge = h.shell.layout().edge_zones[2];
    let start = egui::pos2(edge.right() - 1.0, key.center().y);
    let moved = start + egui::vec2(30.0, 0.0);
    assert!(key.contains(start) && key.contains(moved));
    touch(&mut h, egui::TouchPhase::Start, start);
    touch(&mut h, egui::TouchPhase::Move, moved);
    assert!(
        !matches!(
            h.shell.gestures().recognizer(),
            fairing::gesture::Recognizer::EdgeSwipe { .. }
        ),
        "an OSK press must not become an edge swipe"
    );
    h.run_for(0.9);
    assert_eq!(form.borrow().a, "", "character keys never repeat");
    touch(&mut h, egui::TouchPhase::End, moved);
    h.frame();
    assert_eq!(form.borrow().a, "1");
    Ok(())
}

#[test]
fn numpad_touch_releases_on_its_original_key_only() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    let one = need(h.shell.osk().key_rect("1"), "key 1")?.center();
    let two = need(h.shell.osk().key_rect("2"), "key 2")?.center();
    touch(&mut h, egui::TouchPhase::Start, one);
    touch(&mut h, egui::TouchPhase::Move, two);
    touch(&mut h, egui::TouchPhase::End, two);
    h.frame();
    assert_eq!(form.borrow().a, "");

    // A complete tap may also arrive in one slow frame.
    h.press(one);
    h.move_to(one + egui::vec2(9.0, 0.0));
    h.release(one + egui::vec2(9.0, 0.0));
    h.frames(2);
    assert_eq!(form.borrow().a, "1");
    Ok(())
}

#[test]
fn numpad_backspace_stops_on_exit_close_and_focus_change() -> fairing::Result<()> {
    for stop in ["exit", "close", "focus"] {
        let (mut h, form) = numpad_form()?;
        h.type_text("1234567890");
        h.frame();
        let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
        touch(&mut h, egui::TouchPhase::Start, back.center());
        h.run_for(0.43);
        assert_eq!(form.borrow().a, "12345678", "{stop}: repetition started");

        match stop {
            "exit" => {
                let other = need(h.shell.osk().key_rect("7"), "key 7")?;
                touch(&mut h, egui::TouchPhase::Move, other.center());
                touch(&mut h, egui::TouchPhase::Move, back.center());
            }
            "close" => {
                // Make a repeat due, then hide before egui can deliver it.
                h.sleep(0.08);
                h.frame();
                h.shell.hide_osk();
            }
            "focus" => {
                h.sleep(0.08);
                h.frame();
                h.key(egui::Key::Tab);
                h.frames(2);
                h.type_text("keep");
                h.frame();
                assert_eq!(form.borrow().b, "keep", "focus moved to the second field");
            }
            _ => unreachable!(),
        }
        h.run_for(0.6);
        touch(&mut h, egui::TouchPhase::End, back.center());
        h.frame();
        assert_eq!(form.borrow().a, "12345678", "{stop}: deletion stopped");
        if stop == "focus" {
            assert_eq!(
                form.borrow().b,
                "keep",
                "repeat never transfers to another field"
            );
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ Hangul

/// It taps the jamo labels in turn.
fn tap_jamo(h: &mut Harness, jamo: &[&str]) -> fairing::Result<()> {
    for label in jamo {
        let key = need(h.shell.osk().key_rect(label), label)?;
        tap(h, key.center());
    }
    Ok(())
}

/// Dubeolsik jamo are composed into syllables and committed into the field.
/// Composition updates replace the preceding syllable through synthetic key/text
/// events; the test checks the resulting `TextEdit` buffer, not IME preedit state.
#[test]
fn hangul_keys_compose_syllables_in_the_focused_edit() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(h.shell.osk().is_visible());

    // "한" — the final piles up inside the one syllable too.
    tap_jamo(&mut h, &["ㅎ", "ㅏ", "ㄴ"])?;
    assert_eq!(
        form.borrow().a,
        "한",
        "a letter mid-composition shows in the buffer too"
    );
    assert!(h.shell.osk().is_composing());
    assert_eq!(h.shell.osk().preedit(), "한");

    // "글" — the previous syllable is committed and a new one opens.
    tap_jamo(&mut h, &["ㄱ", "ㅡ", "ㄹ"])?;
    assert_eq!(form.borrow().a, "한글");

    // Space commits the composition and goes in as it is.
    let space = need(h.shell.osk().key_rect(" "), "space")?;
    tap(&mut h, space.center());
    assert_eq!(form.borrow().a, "한글 ");
    assert!(!h.shell.osk().is_composing());
    Ok(())
}

/// Mid-composition ⌫ unwinds one jamo — it does not erase the whole syllable.
#[test]
fn backspace_unwinds_one_jamo_while_composing() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);

    tap_jamo(&mut h, &["ㄱ", "ㅏ", "ㅂ", "ㅅ"])?;
    assert_eq!(form.borrow().a, "값");

    let back = need(h.shell.osk().key_rect("⌫"), "key ⌫")?;
    tap(&mut h, back.center());
    assert_eq!(
        form.borrow().a,
        "갑",
        "a compound final unwinds one step only"
    );
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "가");
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "ㄱ");
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "");
    // The composition is over, so it is a real backspace now (the field is empty, so it stays empty).
    tap(&mut h, back.center());
    assert_eq!(form.borrow().a, "");
    Ok(())
}

/// The `한/영` key crosses between dubeolsik and English. A letter mid-composition is committed on the way over.
#[test]
fn the_lang_key_switches_between_hangul_and_qwerty() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);

    tap_jamo(&mut h, &["ㄱ", "ㅏ"])?;
    assert!(h.shell.osk().is_composing());

    let lang = need(h.shell.osk().key_rect("한/영"), "the 한/영 key")?;
    tap(&mut h, lang.center());
    assert!(!h.shell.osk().is_composing(), "changing language commits");
    assert_eq!(h.shell.osk().layout(), &OskLayout::Qwerty);
    assert!(
        h.shell.osk().is_shown(),
        "a language change revives the focus too, so the keyboard stays"
    );

    // Typing on the English face goes in as it is.
    let q = need(h.shell.osk().key_rect("q"), "key q")?;
    tap(&mut h, q.center());
    assert_eq!(form.borrow().a, "가q");

    // And back again.
    let lang = need(h.shell.osk().key_rect("한/영"), "the 한/영 key")?;
    tap(&mut h, lang.center());
    assert_eq!(h.shell.osk().layout(), &OskLayout::Hangul);
    tap_jamo(&mut h, &["ㄴ", "ㅏ"])?;
    assert_eq!(form.borrow().a, "가q나");
    Ok(())
}

/// Moving to another field throws away only the composition state — the same letter does not go into the new field again.
#[test]
fn moving_focus_drops_the_composition_without_repeating_it() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field_a = form.borrow().rect_a.center();
    tap(&mut h, field_a);
    tap_jamo(&mut h, &["ㄱ", "ㅏ"])?;
    assert_eq!(form.borrow().a, "가");

    let field_b = form.borrow().rect_b.center();
    tap(&mut h, field_b);
    assert!(
        !h.shell.osk().is_composing(),
        "moving the focus throws the composition away"
    );

    tap_jamo(&mut h, &["ㄴ", "ㅏ"])?;
    assert_eq!(form.borrow().a, "가", "the previous field is as it was");
    assert_eq!(
        form.borrow().b,
        "나",
        "only the new composition goes into the new field"
    );
    Ok(())
}

// --------------------------------------------------------------- regressions

/// A regression: the keyboard used to go down after a face-change key (`?123` · ⇧) **if it was then left alone**.
/// egui drops the `TextEdit` focus on a press, and the face-change path alone did not revive it, so the panel went
/// down after `osk_hide_debounce` (100 ms). The existing test pressed the next key straight after the change and
/// never crossed the debounce window, so it missed this — here it rests for half a second.
#[test]
fn switching_face_keeps_the_osk_up_and_focused() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    assert!(h.shell.osk().is_visible());

    // Change to the numbers-and-symbols face and rest.
    let sym = need(h.shell.osk().key_rect("?123"), "key ?123")?;
    tap(&mut h, sym.center());
    assert_eq!(h.shell.osk().face(), 2, "the symbol face");
    h.run_for(0.5);
    assert!(
        h.shell.osk().is_shown(),
        "the keyboard is still there after a face change and half a second's rest"
    );
    let one = need(h.shell.osk().key_rect("1"), "key 1")?;
    tap(&mut h, one.center());
    assert_eq!(
        form.borrow().a,
        "1",
        "the focus is alive, so typing carries on"
    );

    // ⇧ takes the same path.
    let abc = need(h.shell.osk().key_rect("abc"), "key abc")?;
    tap(&mut h, abc.center());
    let shift = need(h.shell.osk().key_rect("⇧"), "key ⇧")?;
    tap(&mut h, shift.center());
    h.run_for(0.5);
    assert!(h.shell.osk().is_shown(), "still there after ⇧ too");
    let upper = need(h.shell.osk().key_rect("Q"), "key Q")?;
    tap(&mut h, upper.center());
    assert_eq!(form.borrow().a, "1Q");
    Ok(())
}

// ------------------------------------------------------------------ back and Hide close it

/// Closed with back or the Hide key it does not open again even with the focus as it was, and tapping
/// another field to take the focus afresh opens it again.
#[test]
fn back_closes_the_osk_and_it_stays_closed() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let (field_a, field_b) = {
        let f = form.borrow();
        (f.rect_a.center(), f.rect_b.center())
    };
    tap(&mut h, field_a);
    assert!(h.shell.osk().is_shown());

    h.shell.back();
    h.frames(2);
    assert!(!h.shell.osk().is_shown(), "back closes the OSK first");
    assert!(h.shell.osk().is_dismissed());
    assert!(
        h.shell.osk().inset_bottom() < 0.5,
        "with reduce it is 0 at once"
    );
    h.frames(10);
    assert!(
        !h.shell.osk().is_shown() && h.shell.osk().is_dismissed(),
        "with the focus as it was it stays closed"
    );
    assert!(h.shell.layout().osk.is_none());

    tap(&mut h, field_b);
    assert!(
        h.shell.osk().is_shown(),
        "tapping another field = taking the focus afresh"
    );
    // Tapping the same field again opens it too (egui passes the focus between fields in one pass).
    h.shell.back();
    h.frames(2);
    assert!(!h.shell.osk().is_shown());
    tap(&mut h, field_b);
    assert!(
        h.shell.osk().is_shown(),
        "re-tapping the same field opens it again"
    );

    // The Hide key (▾) takes the same path.
    let hide = need(h.shell.osk().key_rect("▾"), "key ▾")?;
    tap(&mut h, hide.center());
    assert!(!h.shell.osk().is_shown() && h.shell.osk().is_dismissed());
    h.frames(10);
    assert!(!h.shell.osk().is_shown());
    tap(&mut h, field_a);
    assert!(h.shell.osk().is_shown());
    Ok(())
}

// ---------------------------------------------------------- the widget screen

/// What the widget screen leaves behind each frame.
struct Widgets {
    on: bool,
    value: f32,
    changed: u32,
    completions: u32,
    progress: f32,
    switch_rect: egui::Rect,
    button_rect: egui::Rect,
    slider_rect: egui::Rect,
}

impl Default for Widgets {
    fn default() -> Self {
        Self {
            on: false,
            value: 0.0,
            changed: 0,
            completions: 0,
            progress: 0.0,
            switch_rect: egui::Rect::NOTHING,
            button_rect: egui::Rect::NOTHING,
            slider_rect: egui::Rect::NOTHING,
        }
    }
}

/// One switch, one long-press button and one slider. `reduce = false` so the animations can be seen.
fn widget_harness() -> fairing::Result<(Harness, Rc<RefCell<Widgets>>)> {
    let mut h = Harness::new(single_level_access(), Services::null())?;
    let state = Rc::new(RefCell::new(Widgets::default()));
    let seen = Rc::clone(&state);
    h.shell.add(screen(
        "widgets",
        move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
            let w = &mut *seen.borrow_mut();
            let sw = fairing::widgets::show(Switch::new(&mut w.on), ui, &mut cx.widgets());
            w.switch_rect = sw.rect;
            if sw.changed() {
                w.changed += 1;
            }
            let big = fairing::widgets::show(
                BigButton::new("hold").long_press(LONG_PRESS),
                ui,
                &mut cx.widgets(),
            );
            w.button_rect = big.response.rect;
            w.progress = big.progress;
            if big.completed {
                w.completions += 1;
            }
            let sl = fairing::widgets::show(
                TouchSlider::new(&mut w.value, 0.0..=100.0),
                ui,
                &mut cx.widgets(),
            );
            w.slider_rect = sl.rect;
        },
    ));
    h.shell.handle().launch(LaunchAction::open("widgets"));
    h.run_for(0.5);
    Ok((h, state))
}

/// It drags slowly and lets go **after stopping** — the release velocity is 0, so only the distance rule applies.
fn drag_and_settle(h: &mut Harness, from: egui::Pos2, to: egui::Pos2, steps: usize) {
    h.press(from);
    h.frame();
    let steps = steps.max(1);
    for i in 1..=steps {
        #[allow(clippy::cast_precision_loss)]
        let t = i as f32 / steps as f32;
        h.move_to(from + (to - from) * t);
        h.frame();
    }
    // Several frames in place so the velocity window (100 ms) empties.
    for _ in 0..10 {
        h.move_to(to);
        h.frame();
    }
    h.release(to);
    h.frame();
    h.frame();
}

// ------------------------------------------------------------------ widgets

/// A7: the switch's tap at 140 ms and its drag confirming at 50 %, the long press completing once at 500 ms and
/// cancelling at 300 ms, and the slider's value at 1:1.
#[test]
fn switch_and_long_press_and_slider() -> fairing::Result<()> {
    let (mut h, w) = widget_harness()?;
    let switch = w.borrow().switch_rect;
    assert!(switch.is_positive(), "the switch Rect");

    // A tap → it flips and the knob moves for 140 ms.
    tap(&mut h, switch.center());
    {
        let state = w.borrow();
        assert!(state.on, "a tap turns it on");
        assert_eq!(state.changed, 1);
    }
    assert!(h.shell.is_animating(), "the knob tween is running");
    let knob_tween = h.shell.theme().motion.switch.duration.as_secs_f64();
    h.run_for(knob_tween + 0.06);
    assert!(
        !h.shell.is_animating(),
        "it is over inside the switch tween"
    );

    // Back again by dragging: let go short of half and it stays, past half and it flips.
    let left = switch.left_center() + egui::vec2(2.0, 0.0);
    let right = switch.right_center() - egui::vec2(2.0, 0.0);
    drag_and_settle(&mut h, right, switch.center() + egui::vec2(3.0, 0.0), 8);
    assert!(w.borrow().on, "let go past half, it stays on");
    drag_and_settle(&mut h, right, left, 8);
    assert!(
        !w.borrow().on,
        "dragged to the left end and let go, it goes off"
    );
    h.run_for(0.2);

    // The long press: filling 500 ms completes **once**.
    let button = w.borrow().button_rect;
    h.hold(button.center(), 32);
    assert_eq!(w.borrow().completions, 1, "once at 500 ms");
    assert!((w.borrow().progress - 1.0).abs() < 1e-3);
    h.frames(30);
    assert_eq!(w.borrow().completions, 1, "holding on does not repeat it");
    h.release(button.center());
    h.frames(2);
    let back = h.shell.theme().motion.press_release.duration.as_secs_f64();
    h.run_for(back + 0.04);
    assert!(
        w.borrow().progress < 0.01,
        "letting go makes the ring go inside the release tween"
    );

    // Letting go at 300 ms plays back with no completion.
    let (mut h, w) = widget_harness()?;
    let button = w.borrow().button_rect;
    h.hold(button.center(), 18);
    let at_release = w.borrow().progress;
    assert!(
        at_release > 0.4 && at_release < 0.8,
        "300 ms ≈ 0.6: {at_release}"
    );
    assert_eq!(w.borrow().completions, 0);
    h.release(button.center());
    h.frames(2);
    h.run_for(back + 0.04);
    assert!(
        w.borrow().progress < 0.01,
        "the release tween of playing back"
    );
    assert_eq!(w.borrow().completions, 0);

    // The slider: the value tracks the finger 1:1 (no easing).
    let slider = w.borrow().slider_rect;
    let thumb = h.shell.theme().metrics.slider_thumb;
    let axis = slider.width() - thumb;
    h.press(slider.center());
    h.frame();
    h.frame();
    assert!(
        (w.borrow().value - 50.0).abs() < 0.5,
        "the middle = 50: {}",
        w.borrow().value
    );
    let step = 100.0f32;
    h.move_to(slider.center() + egui::vec2(step, 0.0));
    h.frame();
    let expected = 50.0 + step / axis * 100.0;
    assert!(
        (w.borrow().value - expected).abs() < 0.5,
        "1:1: {} != {expected}",
        w.borrow().value
    );
    h.release(slider.center() + egui::vec2(step, 0.0));
    h.frames(2);
    Ok(())
}

// ------------------------------------------------------------------ crossfade and theme

/// A7: a change in the Wi-Fi strength crossfades the status bar icon over 120 ms, and a theme change interpolates
/// the palette over 200 ms.
#[test]
#[cfg(feature = "mock")]
fn parametric_and_theme_crossfade() -> fairing::Result<()> {
    use fairing::services::{
        mock::{MockPower, MockWifi, WifiMsg},
        WifiState,
    };
    use fairing::theme::Palette;
    let wifi = MockWifi::new();
    let control = wifi.control();
    let services = Services::builder()
        .clock(fairing::services::null::NullClock)
        .wifi(wifi)
        .power(MockPower::new(72, false))
        .build();
    let mut h = Harness::new(single_level_access(), services)?;
    // Until the first frame's initial-value-to-real-value fade is over.
    h.run_for(0.25);
    assert!(
        h.shell.status_bar().item_rect("status.wifi").is_some(),
        "the Wi-Fi item is drawn"
    );
    assert!(
        !h.shell.status_bar().is_animating(h.now()),
        "it starts idle"
    );

    control.send(WifiMsg::State(WifiState::Connected {
        ssid: "fairing-lab".to_owned(),
        strength: 4,
    }));
    h.frames(2);
    assert!(
        h.shell.status_bar().is_animating(h.now()),
        "a change in strength crossfades"
    );
    h.run_for(0.15);
    assert!(
        !h.shell.status_bar().is_animating(h.now()),
        "it is over inside 120 ms"
    );

    // The theme: dark → light interpolating over 200 ms.
    assert_eq!(h.shell.theme().palette, Palette::dark());
    h.shell.set_theme_dark(false);
    h.run_for(0.1);
    let mid = h.shell.theme().palette;
    assert_ne!(mid, Palette::dark(), "a middle value at 100 ms");
    assert_ne!(mid, Palette::light());
    h.run_for(0.15);
    assert_eq!(
        h.shell.theme().palette,
        Palette::light(),
        "light after 200 ms"
    );
    h.frames(3);
    assert!(!h.shell.is_animating(), "idle after settling");
    Ok(())
}

/// Going to English with `set_layout` and back **keeps the `한/영` key.**
///
/// It used to attach the pair only on dubeolsik, so an integrator calling `set_layout(Qwerty)` lost the key that
/// would come back and was stuck in English. `toggle_lang`, which the `한/영` key calls, kept it all along — only
/// this path did not. The other way round, **starting on qwerty does not attach one** — a German kiosk has no
/// reason to carry a `한/영` key.
#[test]
fn the_language_key_survives_a_layout_change() -> fairing::Result<()> {
    let mut h = Harness::new(single_level_access(), Services::null())?;
    h.frames(2);
    // Starting on qwerty: no pair.
    h.shell.set_osk_layout(fairing::osk::OskLayout::Qwerty);
    assert!(
        !h.shell.osk().has_lang_key(),
        "it started on qwerty and a 한/영 key was attached"
    );

    // Dubeolsik: the pair is attached.
    h.shell.set_osk_layout(fairing::osk::OskLayout::Hangul);
    assert!(
        h.shell.osk().has_lang_key(),
        "it is dubeolsik and there is no 한/영 key"
    );

    // Moving to English keeps it — there has to be a way back.
    h.shell.set_osk_layout(fairing::osk::OskLayout::Qwerty);
    assert!(
        h.shell.osk().has_lang_key(),
        "the 한/영 key went on the way to English — there is no way back"
    );
    Ok(())
}

/// Intermediate Hangul composition is present in the field after each supplied jamo.
#[test]
fn every_jamo_shows_its_half_built_syllable() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);

    for (jamo, seen) in [("ㅎ", "ㅎ"), ("ㅏ", "하"), ("ㄴ", "한")] {
        let key = need(h.shell.osk().key_rect(jamo), jamo)?;
        tap(&mut h, key.center());
        assert_eq!(form.borrow().a, seen, "straight after typing {jamo}");
        assert_eq!(
            h.shell.osk().preedit(),
            seen,
            "the composition state for {jamo}"
        );
    }
    Ok(())
}

/// **A letter mid-composition survives the integration layer sending an empty `Preedit("")`.**
///
/// This reproduces the symptom on real hardware where a letter mid-composition was not visible at all and only the
/// committed one appeared. winit can emit an empty IME event every time `set_ime_allowed` and `set_ime_cursor_area`
/// are called (= every time the caret moves, so every time a letter is typed), and `TextEdit`, mid-composition,
/// reads that as "composition cancelled" and clears the whole composition string. So a syllable being composed goes
/// in as **a real letter** rather than a `Preedit`.
#[test]
fn a_stray_empty_preedit_does_not_wipe_the_syllable() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);

    let key = need(h.shell.osk().key_rect("ㅎ"), "the ㅎ key")?;
    tap(&mut h, key.center());
    assert_eq!(form.borrow().a, "ㅎ");

    // The empty composition event the platform lets slip as it announces the caret moving.
    h.push_event(egui::Event::Ime(egui::ImeEvent::Preedit {
        text: String::new(),
        active_range_chars: None,
    }));
    h.frames(2);
    assert_eq!(
        form.borrow().a,
        "ㅎ",
        "the letter was swept away by an empty Preedit"
    );

    // The composition carries on.
    let key = need(h.shell.osk().key_rect("ㅏ"), "the ㅏ key")?;
    tap(&mut h, key.center());
    assert_eq!(form.borrow().a, "하");
    Ok(())
}

/// Pressing outside the panel ends the composition — even inside the same field the caret may have moved, and then
/// the next jamo's ⌫ erases the wrong letter.
#[test]
fn pressing_outside_the_keyboard_ends_the_composition() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    tap_jamo(&mut h, &["ㅎ", "ㅏ"])?;
    assert_eq!(form.borrow().a, "하");
    assert!(h.shell.osk().is_composing());

    // Press the field again (the caret may have moved).
    tap(&mut h, field);
    assert!(!h.shell.osk().is_composing(), "the composition did not end");

    // Typing on piles up a new syllable without touching the previous letter.
    tap_jamo(&mut h, &["ㄱ", "ㅏ"])?;
    assert_eq!(form.borrow().a, "하가", "the previous syllable was erased");
    Ok(())
}

/// An inline editor may commit and disappear as soon as its Response loses focus.
/// Restoring the focus after the screen callback is too late in that case.
#[test]
fn native_text_edits_keep_focus_through_keyboard_touches() -> fairing::Result<()> {
    use egui::SurrenderFocusOn::{Clicks, Presses};
    for (policy, scale) in [(Clicks, 1.0), (Presses, 1.0), (Clicks, 1.3), (Presses, 1.3)] {
        let mut config = single_level_access();
        config.motion.reduce = true;
        let mut h = Harness::new(config, Services::null())?;
        h.ctx
            .options_mut(|o| o.input_options.surrender_focus_on = policy);
        let fields = Rc::new(RefCell::new([
            (String::new(), egui::Rect::NOTHING, false),
            (String::new(), egui::Rect::NOTHING, false),
        ]));
        let edits = Rc::clone(&fields);
        h.shell.add(screen(
            "native",
            move |ui: &mut egui::Ui, _: &mut Cx<'_>| {
                assert_eq!(
                    ui.ctx().options(|o| o.input_options.surrender_focus_on),
                    policy,
                    "the edit must see the host's policy even on the key edge"
                );
                for (index, (text, rect, committed)) in edits.borrow_mut().iter_mut().enumerate() {
                    let response = if index == 0 {
                        ui.text_edit_singleline(text)
                    } else {
                        ui.add(egui::TextEdit::multiline(text).desired_rows(2))
                    };
                    *rect = response.rect;
                    *committed |= response.lost_focus();
                }
            },
        ));
        h.set_size(1280.0 / scale, 800.0 / scale);
        h.shell.launch(LaunchAction::open("native"));
        h.frames(5);
        for index in 0..2 {
            let field = need(fields.borrow().get(index), "edit")?.1.center();
            h.tap(field);
            h.frames(3);
            let q = need(h.shell.osk().key_rect("q"), "q")?.center();
            touch(&mut h, egui::TouchPhase::Start, q);
            assert!(
                !h.ctx
                    .input(|i| i.pointer.primary_pressed() || i.pointer.primary_down()),
                "OSK press leaked to the host"
            );
            h.frames(6);
            assert!(
                h.shell.gestures().hold().is_some(),
                "keep the emergency hold sample"
            );
            touch(&mut h, egui::TouchPhase::End, q);
            assert!(!h
                .ctx
                .input(|i| i.pointer.primary_released() || i.pointer.any_click()));
            h.frames(3);
            assert!(
                !need(fields.borrow().get(index), "edit")?.2,
                "{policy:?} field {index} committed on a key"
            );
            assert_eq!(need(fields.borrow().get(index), "edit")?.0, "q");
            assert_eq!(
                h.ctx.options(|o| o.input_options.surrender_focus_on),
                policy
            );
        }
        assert!(
            need(fields.borrow().first(), "first edit")?.2,
            "a real focus transfer should commit"
        );
        assert_eq!(need(fields.borrow().first(), "first edit")?.0, "q");
    }
    Ok(())
}

#[test]
fn keyboard_capture_cancels_without_stealing_an_incoming_drag() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    let key = need(h.shell.osk().key_rect("1"), "1")?.center();
    touch(&mut h, egui::TouchPhase::Start, key);
    touch(&mut h, egui::TouchPhase::Cancel, key);
    h.frames(3);
    assert_eq!(form.borrow().a, "");
    assert!(h.shell.gestures().hold().is_none());

    let field = form.borrow().rect_a.center();
    h.press(field);
    h.frame();
    assert!(h.ctx.input(|i| i.pointer.primary_pressed()));
    h.move_to(key);
    h.frame();
    assert!(h.ctx.input(|i| i.pointer.primary_down()));
    h.release(key);
    h.frame();
    assert!(h.ctx.input(|i| i.pointer.primary_released()));
    h.frames(2);
    assert_eq!(form.borrow().a, "");
    h.tap(key);
    assert_eq!(form.borrow().a, "1");
    Ok(())
}

#[test]
fn keyboard_capture_does_not_replay_after_resize_or_a_lost_window() -> fairing::Result<()> {
    // Also exercise a real resize smaller than half an egui rounding step.
    for resize in [Some(1.0), Some(1.0 / 128.0), None] {
        let (mut h, form) = numpad_form()?;
        let key = need(h.shell.osk().key_rect("1"), "1")?.center();
        h.press(key);
        h.frame();
        if let Some(delta) = resize {
            let size = h.screen_rect().size();
            h.set_size(size.x + delta, size.y);
        } else {
            h.push_event(egui::Event::WindowFocused(false));
        }
        h.release(key);
        h.frames(3);
        assert_eq!(form.borrow().a, "");
        assert!(h.shell.gestures().hold().is_none());
    }
    Ok(())
}

/// Losing a key's geometry must never turn its tap into an outside click.
#[test]
fn resizing_during_a_key_keeps_the_editor_and_consumes_the_release() -> fairing::Result<()> {
    for edge in ["press", "held", "release", "tap"] {
        let (mut h, form) = numpad_form()?;
        h.frames(4);
        let focus = need(h.ctx.memory(egui::Memory::focused), "field focus")?;
        let key = need(h.shell.osk().key_rect("1"), "1")?.center();
        let size = h.screen_rect().size();
        if matches!(edge, "held" | "release") {
            h.press(key);
            h.frame();
        }
        h.set_size(size.x + 20.0, size.y);
        if matches!(edge, "press" | "tap") {
            h.press(key);
        }
        if matches!(edge, "press" | "held") {
            h.frames(3);
        }
        h.release(key);
        h.frame();
        let leaked = h.ctx.input(|i| i.pointer.primary_released());
        h.run_for(0.4);
        assert!(h.shell.osk().is_shown(), "{edge}: keyboard closed");
        assert!(!leaked, "{edge}: key release leaked");
        assert_eq!(h.ctx.memory(egui::Memory::focused), Some(focus));
        assert_eq!(form.borrow().a, "", "{edge}: stale key activated");
        let next = need(h.shell.osk().key_rect("1"), "resized 1")?.center();
        h.tap(next);
        assert_eq!(form.borrow().a, "1", "{edge}: next key failed");
    }
    Ok(())
}

#[test]
fn resize_stops_held_backspace_without_dismissing_the_keyboard() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text("12345");
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "Backspace")?.center();
    touch(&mut h, egui::TouchPhase::Start, back);
    h.frame();
    assert_eq!(form.borrow().a, "1234");
    let size = h.screen_rect().size();
    h.set_size(size.x, size.y + 1.0);
    h.run_for(0.7);
    assert!(h.shell.gestures().hold().is_none());
    touch(&mut h, egui::TouchPhase::End, back);
    h.run_for(0.4);
    assert_eq!(form.borrow().a, "1234");
    assert!(h.shell.osk().is_shown());
    Ok(())
}

fn batch(h: &mut Harness, labels: &[&str]) -> fairing::Result<()> {
    for label in labels {
        let pos = need(h.shell.osk().key_rect(label), label)?.center();
        h.press(pos);
        h.release(pos);
    }
    h.frame();
    Ok(())
}

#[test]
fn batched_taps_keep_order_and_backspace_position() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    batch(&mut h, &["1", "2"])?;
    h.frames(2);
    assert_eq!(form.borrow().a, "12", "lost a batched key");
    batch(&mut h, &["3", "3", "⌫", "4"])?;
    h.frames(6);
    assert_eq!(form.borrow().a, "1234");
    Ok(())
}

#[test]
fn batched_jamo_wait_for_each_edit() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    h.shell.set_osk_layout(OskLayout::Hangul);
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    batch(&mut h, &["ㅎ", "ㅏ", "ㄴ", "ㄱ", "ㅡ", "ㄹ"])?;
    h.frames(8);
    assert_eq!(form.borrow().a, "한글");
    Ok(())
}

#[test]
fn batched_shift_and_focus_boundary() -> fairing::Result<()> {
    let (mut h, form) = form_harness(true, ChromePolicy::default())?;
    let field = form.borrow().rect_a.center();
    tap(&mut h, field);
    batch(&mut h, &["⇧", "q", "w"])?;
    h.frames(5);
    assert_eq!(form.borrow().a, "Qw");
    batch(&mut h, &["e", "⏭", "r"])?;
    h.frames(6);
    assert_eq!(form.borrow().a, "Qwe");
    assert_eq!(form.borrow().b, "");
    h.type_text("x");
    h.frames(2);
    assert_eq!(form.borrow().b, "x");
    Ok(())
}

#[test]
fn consecutive_batches_do_not_move_deletes_past_text() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text("9");
    h.frame();
    batch(&mut h, &["⌫", "1"])?;
    batch(&mut h, &["2", "3"])?;
    batch(&mut h, &["4"])?;
    h.frames(6);
    assert_eq!(form.borrow().a, "1234");
    Ok(())
}

#[test]
fn pending_taps_cannot_follow_a_focus_or_screen_change() -> fairing::Result<()> {
    for change in ["field", "resize", "blur", "layout"] {
        let (mut h, form) = numpad_form()?;
        batch(&mut h, &["1", "2", "3"])?;
        match change {
            "field" => {
                let b = form.borrow().rect_b.center();
                h.tap(b);
            }
            "resize" => {
                let size = h.screen_rect().size();
                h.set_size(size.x + 5.0, size.y);
            }
            "blur" => h.push_event(egui::Event::WindowFocused(false)),
            _ => h.shell.set_osk_layout(OskLayout::Qwerty),
        }
        h.frames(6);
        assert_eq!(form.borrow().b, "", "{change}");
        assert!(!form.borrow().a.contains(['2', '3']), "{change}");
    }
    Ok(())
}

/// Each guard on the pending queue on its own: a focus move with no press
/// (only the focus check sees it), and a fresh press that keeps the same
/// editor (only the redirect check sees it).
#[test]
fn pending_taps_stop_at_a_silent_focus_move_or_a_fresh_press() -> fairing::Result<()> {
    for change in ["focus", "press"] {
        let (mut h, form) = numpad_form()?;
        let a = need(h.ctx.memory(egui::Memory::focused), "field a focus")?;
        let field_b = form.borrow().rect_b.center();
        h.tap(field_b);
        h.frames(2);
        let b = need(h.ctx.memory(egui::Memory::focused), "field b focus")?;
        assert_ne!(a, b, "the two fields have their own ids");
        h.ctx.memory_mut(|m| m.request_focus(a));
        h.frames(2);
        assert_eq!(h.ctx.memory(egui::Memory::focused), Some(a));
        batch(&mut h, &["1", "2", "3"])?;
        if change == "focus" {
            // Moved by the program between passes: no press, no Tab, no blur.
            h.ctx.memory_mut(|m| m.request_focus(b));
        } else {
            // Pressed again on the same editor in one pass: focus stays on it.
            let field_a = form.borrow().rect_a.center();
            h.press(field_a);
            h.release(field_a);
        }
        h.frames(6);
        let expected = if change == "focus" { Some(b) } else { Some(a) };
        assert_eq!(h.ctx.memory(egui::Memory::focused), expected, "{change}");
        assert_eq!(form.borrow().b, "", "{change}: a queued tap followed focus");
        assert!(
            !form.borrow().a.contains(['2', '3']),
            "{change}: a queued tap outlived its redirect: {:?}",
            form.borrow().a
        );
    }
    Ok(())
}

/// Tab is a redirect even when the editor keeps the focus (a multiline edit
/// with `lock_focus` indents instead of moving on), so only the redirect check
/// can retire the queue here.
#[test]
fn pending_taps_stop_at_a_tab_that_keeps_the_editor() -> fairing::Result<()> {
    let mut config = single_level_access();
    config.motion.reduce = true;
    let mut h = Harness::new(config, Services::null())?;
    let field = Rc::new(RefCell::new((String::new(), egui::Rect::NOTHING)));
    let seen = Rc::clone(&field);
    h.shell.add(screen(
        "locked",
        move |ui: &mut egui::Ui, _: &mut Cx<'_>| {
            let (text, rect) = &mut *seen.borrow_mut();
            *rect = ui
                .add(egui::TextEdit::multiline(text).lock_focus(true))
                .rect;
        },
    ));
    h.shell.launch(LaunchAction::open("locked"));
    h.frames(5);
    h.shell.set_osk_layout(OskLayout::NumPad {
        decimal: true,
        sign: false,
    });
    let center = field.borrow().1.center();
    tap(&mut h, center);
    let focus = need(h.ctx.memory(egui::Memory::focused), "field focus")?;
    batch(&mut h, &["1", "2", "3"])?;
    h.key(egui::Key::Tab);
    h.frames(6);
    assert_eq!(h.ctx.memory(egui::Memory::focused), Some(focus));
    let text = field.borrow().0.clone();
    assert!(text.contains('\t'), "the Tab reached the editor: {text:?}");
    assert!(
        !text.contains(['2', '3']),
        "a queued tap outlived a Tab: {text:?}"
    );
    Ok(())
}

/// At most 64 taps wait behind the one delivered at once; the rest of a burst
/// is dropped rather than queued without bound.
#[test]
fn a_tap_burst_queues_at_most_sixty_four_taps() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    batch(&mut h, &["1"; 70])?;
    h.frames(80);
    assert_eq!(form.borrow().a, "1".repeat(65), "1 delivered + 64 queued");
    Ok(())
}

/// A held Backspace after a multi-second stall issues at most 32 repeats in the
/// pass that catches up, not one per missed interval.
#[test]
fn a_stalled_backspace_repeats_at_most_thirty_two_times_per_pass() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text(&"7".repeat(100));
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
    touch(&mut h, egui::TouchPhase::Start, back.center());
    h.frame();
    assert_eq!(form.borrow().a.len(), 99, "the press deletes once");
    // Nearly 60 intervals are missed in one pass.
    h.sleep(5.0);
    h.frames(2);
    let left = form.borrow().a.len();
    assert_eq!(left, 99 - 32, "one pass issued {} repeats", 99 - left);
    touch(&mut h, egui::TouchPhase::End, back.center());
    Ok(())
}

/// A held Backspace that leaves its key stops repeating even when the finger comes
/// back to it before the pass ends: the repeat belongs to an unbroken hold.
#[test]
fn a_backspace_hold_that_leaves_its_key_within_one_pass_stops() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text("1234567890");
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
    let other = need(h.shell.osk().key_rect("7"), "key 7")?;
    touch(&mut h, egui::TouchPhase::Start, back.center());
    h.frame();
    assert_eq!(form.borrow().a, "123456789", "the press deletes once");
    h.move_to(other.center());
    h.move_to(back.center());
    h.frame();
    h.run_for(0.8);
    assert_eq!(
        form.borrow().a,
        "123456789",
        "the broken hold kept repeating"
    );
    touch(&mut h, egui::TouchPhase::End, back.center());
    h.frame();
    assert_eq!(form.borrow().a, "123456789", "the release adds nothing");
    Ok(())
}

/// A key's hit area reaches only halfway into the gap beside it: a tap just inside a
/// key types that key, never its neighbour.
#[test]
fn a_tap_just_inside_a_key_types_that_key() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    let one = need(h.shell.osk().key_rect("1"), "key 1")?;
    let two = need(h.shell.osk().key_rect("2"), "key 2")?;
    assert!(
        one.right() < two.left(),
        "precondition: a gap between the keys"
    );
    tap(&mut h, egui::pos2(two.left() + 0.5, two.center().y));
    tap(&mut h, egui::pos2(one.right() - 0.5, one.center().y));
    h.frames(2);
    assert_eq!(form.borrow().a, "21");
    Ok(())
}

/// Only leaving the key breaks a hold: a Backspace finger that drifts within its key
/// keeps repeating, and a character key that wanders off and comes back still types
/// on its own key's release.
#[test]
fn drifting_within_a_key_keeps_its_hold() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text("1234567890");
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
    touch(&mut h, egui::TouchPhase::Start, back.center());
    touch(
        &mut h,
        egui::TouchPhase::Move,
        back.center() + egui::vec2(3.0, 0.0),
    );
    h.sleep(0.58);
    h.frames(2);
    assert_eq!(
        form.borrow().a,
        "123456",
        "a drift within the key stopped the repeat"
    );
    touch(&mut h, egui::TouchPhase::End, back.center());
    h.frame();

    let one = need(h.shell.osk().key_rect("1"), "key 1")?.center();
    let two = need(h.shell.osk().key_rect("2"), "key 2")?.center();
    touch(&mut h, egui::TouchPhase::Start, one);
    touch(&mut h, egui::TouchPhase::Move, two);
    touch(&mut h, egui::TouchPhase::Move, one);
    touch(&mut h, egui::TouchPhase::End, one);
    h.frames(2);
    assert_eq!(
        form.borrow().a,
        "1234561",
        "a character key that came back did not type"
    );
    Ok(())
}

/// A held Backspace repeats every interval after the first delay, frame after frame,
/// not only when a stalled pass catches up.
#[test]
fn a_held_backspace_keeps_its_cadence() -> fairing::Result<()> {
    let (mut h, form) = numpad_form()?;
    h.type_text(&"7".repeat(40));
    h.frame();
    let back = need(h.shell.osk().key_rect("⌫"), "numpad Backspace")?;
    touch(&mut h, egui::TouchPhase::Start, back.center());
    h.run_for(1.2);
    let deleted = 40 - form.borrow().a.len();
    // The press, then a repeat at 0.4 s and every 0.08 s after it.
    assert!((11..=13).contains(&deleted), "{deleted} deleted in 1.2 s");
    touch(&mut h, egui::TouchPhase::End, back.center());
    Ok(())
}

/// A field plus a button in an `Area` of the given order, placed over `cover` once set.
/// (text, field rect, cover rect, cover clicks, presses egui reported to the screen)
type Cover = Rc<RefCell<(String, egui::Rect, Option<egui::Rect>, usize, usize)>>;
fn covered_form(order: egui::Order) -> fairing::Result<(Harness, Cover)> {
    let mut config = single_level_access();
    config.motion.reduce = true;
    let mut h = Harness::new(config, Services::null())?;
    let state: Cover = Rc::new(RefCell::new((
        String::new(),
        egui::Rect::NOTHING,
        None,
        0,
        0,
    )));
    let seen = Rc::clone(&state);
    h.shell
        .add(screen("form", move |ui: &mut egui::Ui, _: &mut Cx<'_>| {
            let state = &mut *seen.borrow_mut();
            state.1 = ui
                .add_sized(
                    [300.0, 48.0],
                    egui::TextEdit::singleline(&mut state.0).id_salt("a"),
                )
                .rect;
            if ui.input(|i| i.pointer.primary_pressed()) {
                state.4 += 1;
            }
            if let Some(rect) = state.2 {
                egui::Area::new(egui::Id::unique("cover"))
                    .order(order)
                    .fixed_pos(rect.min)
                    .show(ui.ctx(), |ui| {
                        if ui
                            .add_sized(rect.size(), egui::Button::new("cover"))
                            .clicked()
                        {
                            state.3 += 1;
                        }
                    });
            }
        }));
    h.shell.handle().launch(LaunchAction::open("form"));
    h.run_for(0.5);
    let field = state.borrow().1.center();
    tap(&mut h, field);
    assert!(
        h.shell.osk().is_visible(),
        "precondition: the keyboard is up"
    );
    Ok((h, state))
}

/// The keyboard owns a press only where it is the topmost layer: a widget drawn over
/// a key gets its own tap, and the key under it types nothing.
#[test]
fn a_layer_over_the_keyboard_keeps_its_own_press() -> fairing::Result<()> {
    let (mut h, state) = covered_form(egui::Order::Tooltip)?;
    let q = need(h.shell.osk().key_rect("q"), "key q")?;
    state.borrow_mut().2 = Some(q);
    h.frames(2);
    assert_eq!(
        h.ctx.layer_id_at(q.center()).map(|l| l.order),
        Some(egui::Order::Tooltip)
    );
    tap(&mut h, q.center());
    h.frames(2);
    let state = state.borrow();
    assert_eq!(state.3, 1, "the covering button lost its tap");
    assert_eq!(state.0, "", "the key under the cover typed");
    Ok(())
}

/// A hidden keyboard stops owning presses at once: the first press after it goes
/// down, where a key used to be, reaches egui and types nothing.
#[test]
fn a_press_right_after_the_keyboard_hides_reaches_the_screen() -> fairing::Result<()> {
    let (mut h, state) = covered_form(egui::Order::Background)?;
    let q = need(h.shell.osk().key_rect("q"), "key q")?;
    h.frames(2);
    h.shell.hide_osk();
    let before = state.borrow().4;
    h.press(q.center());
    h.frame();
    h.release(q.center());
    h.frames(2);
    let state = state.borrow();
    assert_eq!(
        state.4,
        before + 1,
        "the first press after hiding was kept by the keyboard"
    );
    assert_eq!(state.0, "", "a key typed after the keyboard hid");
    Ok(())
}
