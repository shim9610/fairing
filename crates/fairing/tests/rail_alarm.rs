//! The rail-and-alarm-band structure (`[shell] structure = "rail_alarm"`).
//!
//! What is checked here:
//!
//! * the geometry at four panel shapes — nothing overlaps, the unlock panel never covers the
//!   band or the rail, every control is at least a touch target;
//! * the latched-alarm model — an alarm stays until it is acknowledged;
//! * the acknowledgement's gate — refused under an insufficient level, decided against the
//!   session at the moment of the acknowledgement, never against an earlier one;
//! * that the rail and the band take no input while the unlock prompt or the lock screen owns
//!   it, and that a screen calling back into the shell from its own frame gains nothing;
//! * the motion rules — an alarm reads on the frame it arrives, the band never drops while
//!   something is unacknowledged, a pressed control never moves, a screen takes input at its
//!   final place from its first frame, and the acknowledge button's re-press guard.
//!
//! The rules are the other integration tests': `fairing::Result<()>`, no `panic!`, no `unwrap`.

use fairing::alarm::{Alarm, AlarmId, AlarmSeverity, MachineStatus};
use fairing::config::{RailLevelConfig, ShellStructure};
use fairing::shell::RailShape;
use fairing::testing::{access_config, Harness};
use fairing::{screen, Cx, LaunchAction, ShellConfig, ShellEvent};
use std::cell::Cell;
use std::rc::Rc;

const DESTINATIONS: [&str; 5] = ["home", "trends", "recipes", "alarms", "service"];
const TARGET: f32 = 48.0;

fn fail(what: impl Into<String>) -> fairing::Error {
    fairing::Error::Config(what.into())
}

/// Three levels with a PIN for the upper two; acknowledging takes an operator; the service
/// destination takes a maintainer.
fn config(reduce: bool) -> ShellConfig {
    let mut config = access_config(&["viewer", "operator", "maintainer"], Some("viewer"));
    config.access.pin_table.pins = [("operator", "1234"), ("maintainer", "9876")]
        .iter()
        .map(|(level, pin)| ((*level).to_owned(), (*pin).to_owned()))
        .collect();
    for (gate, level) in [
        ("alarm.ack", "operator"),
        ("level.viewer", "viewer"),
        ("level.operator", "operator"),
        ("level.maintainer", "maintainer"),
        ("service", "maintainer"),
    ] {
        config
            .access
            .gates
            .insert(gate.to_owned(), level.to_owned());
    }
    config.motion.reduce = reduce;
    config.shell.structure = ShellStructure::RailAlarm;
    config.rail_alarm.destinations = DESTINATIONS.iter().map(|d| (*d).to_owned()).collect();
    "alarms".clone_into(&mut config.rail_alarm.alarms);
    "alarm.ack".clone_into(&mut config.rail_alarm.ack_gate);
    config.rail_alarm.levels = vec![
        RailLevelConfig::new("Viewer", "level.viewer"),
        RailLevelConfig::new("Operator", "level.operator"),
        RailLevelConfig::new("Maintainer", "level.maintainer"),
    ];
    config
}

/// What the screens count: presses on the button each destination draws at its top-left.
#[derive(Default)]
struct Counts {
    home: Cell<u32>,
    trends: Cell<u32>,
}

fn panel(config: ShellConfig, w: f32, h: f32) -> fairing::Result<(Harness, Rc<Counts>)> {
    let services = fairing::services::Services::builder()
        .clock(fairing::services::null::NullClock)
        .build();
    let mut h = Harness::new(config, services)?.with_size(w, h);
    let counts = Rc::new(Counts::default());
    for id in DESTINATIONS {
        let counts = Rc::clone(&counts);
        h.shell.add(
            screen(id, move |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
                if ui
                    .add_sized([160.0, 60.0], egui::Button::new(format!("press {id}")))
                    .clicked()
                {
                    match id {
                        "home" => counts.home.set(counts.home.get() + 1),
                        "trends" => counts.trends.set(counts.trends.get() + 1),
                        "recipes" => cx.shell.launch(LaunchAction::open("detail")),
                        // A screen trying to acknowledge from inside its own frame.
                        "service" | "alarms" => cx.shell.acknowledge_alarm(AlarmId(1)),
                        _ => {}
                    }
                }
            })
            .title(id)
            .icon(fairing::icons::IconRef::Builtin("grid"))
            .gate(id),
        );
    }
    h.shell.add(
        screen("detail", |ui: &mut egui::Ui, _: &mut Cx<'_>| {
            ui.label("recipe detail");
        })
        .title("Detail")
        .gate("viewer"),
    );
    h.frames(3);
    Ok((h, counts))
}

fn rail(h: &Harness) -> fairing::Result<fairing::shell::RailAlarmView<'_>> {
    h.shell
        .rail_alarm()
        .ok_or_else(|| fail("the rail structure is not built"))
}

fn band_height(h: &Harness) -> fairing::Result<f32> {
    Ok(rail(h)?.geometry().band.height())
}

fn events(h: &mut Harness) -> Vec<ShellEvent> {
    h.shell.poll_events()
}

fn count(h: &Harness) -> fairing::Result<usize> {
    Ok(rail(h)?.alarms().len())
}

/// The topmost drawn text that reads exactly `wanted`.
fn text_rect(h: &mut Harness, wanted: &str) -> Option<egui::Rect> {
    fn walk(shape: &egui::Shape, wanted: &str, found: &mut Option<egui::Rect>) {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == wanted => {
                *found = Some(text.galley.rect.translate(text.pos.to_vec2()));
            }
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    walk(s, wanted, found);
                }
            }
            _ => {}
        }
    }
    let mut found = None;
    for clipped in h.frame_shapes() {
        walk(&clipped.shape, wanted, &mut found);
    }
    found
}

fn tap_pin(h: &mut Harness, pin: &str) -> fairing::Result<()> {
    for digit in pin.chars() {
        let rect = text_rect(h, &digit.to_string())
            .ok_or_else(|| fail(format!("key `{digit}` is not drawn")))?;
        h.tap(rect.center());
    }
    h.frames(2);
    Ok(())
}

fn tap_destination(h: &mut Harness, id: &str) -> fairing::Result<()> {
    let rect = rail(h)?
        .destination_rect(id)
        .ok_or_else(|| fail(format!("no rail button for `{id}`")))?;
    h.tap(rect.center());
    Ok(())
}

fn tap_ack(h: &mut Harness) -> fairing::Result<()> {
    let ack = rail(h)?.geometry().ack;
    h.tap(ack.center());
    Ok(())
}

/// The session's level by its name in the config (viewer 0, operator 1, maintainer 2).
fn level_name(h: &Harness) -> &'static str {
    match h.shell.access().session().subject.level.0 {
        0 => "viewer",
        1 => "operator",
        _ => "maintainer",
    }
}

/// Sign in as `pin`'s level through the level button and the docked panel.
fn unlock(h: &mut Harness, pin: &str) -> fairing::Result<()> {
    let level = rail(h)?.geometry().level;
    h.tap(level.center());
    h.frames(2);
    if !h.shell.unlock_prompt_visible() {
        return Err(fail("the level button did not open the unlock panel"));
    }
    // Let the panel arrive: the keys are found by where they are painted.
    h.run_for(0.4);
    tap_pin(h, pin)?;
    h.frames(4);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------------------------

fn overlap(a: egui::Rect, b: egui::Rect) -> bool {
    let i = a.intersect(b);
    i.width() > 0.01 && i.height() > 0.01
}

/// At each of the four shapes: the three regions tile the screen without overlapping, the
/// unlock panel stays inside the main area, and every control is a touch target.
#[test]
fn the_regions_never_overlap_and_every_control_is_a_touch_target() -> fairing::Result<()> {
    for (w, hh, shape) in [
        (1024.0, 600.0, RailShape::Side),
        (480.0, 800.0, RailShape::Tabs),
        (720.0, 720.0, RailShape::Side),
        (1920.0, 480.0, RailShape::Column),
    ] {
        for alarm in [false, true] {
            let (mut h, _) = panel(config(true), w, hh)?;
            if alarm {
                h.shell
                    .handle()
                    .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
            }
            h.frames(4);
            let view = rail(&h)?;
            let g = *view.geometry();
            let screen = h.screen_rect();
            assert_eq!(g.shape, shape, "{w}x{hh}");
            for (name, a, b) in [
                ("rail/band", g.rail, g.band),
                ("rail/main", g.rail, g.main),
                ("band/main", g.band, g.main),
                ("panel/band", g.panel, g.band),
                (
                    "panel/band at full height",
                    g.panel,
                    g.band_full.intersect(g.band),
                ),
                ("panel/rail", g.panel, g.rail),
            ] {
                assert!(
                    !overlap(a, b),
                    "{w}x{hh} alarm={alarm}: {name} overlap {a:?} {b:?}"
                );
            }
            // Nothing is left over and nothing hangs off the glass.
            let area = |r: egui::Rect| r.width() * r.height();
            let total = area(g.rail) + area(g.band) + area(g.main);
            assert!(
                (total - area(screen)).abs() < 1.0,
                "{w}x{hh}: the regions do not tile"
            );
            for r in [g.rail, g.band, g.main, g.panel, g.level, g.ack] {
                assert!(screen.contains_rect(r), "{w}x{hh}: {r:?} is off the screen");
            }
            assert!(
                g.main.contains_rect(g.panel),
                "{w}x{hh}: the panel leaves the main area"
            );
            assert_eq!(g.destinations().len(), DESTINATIONS.len());
            let mut controls: Vec<(&str, egui::Rect)> = g
                .destinations()
                .iter()
                .map(|r| ("destination", *r))
                .collect();
            controls.push(("level", g.level));
            controls.push(("back", g.back));
            if alarm {
                controls.push(("ack", g.ack));
                assert!(
                    g.band.contains_rect(g.ack),
                    "{w}x{hh}: ACK is outside the band"
                );
            }
            for (name, r) in &controls {
                assert!(
                    r.width() >= TARGET - 0.01 && r.height() >= TARGET - 0.01,
                    "{w}x{hh}: {name} {r:?} is smaller than a touch target"
                );
                assert!(g.rail.contains_rect(*r) || *name == "ack" || *name == "back");
            }
            for (i, a) in g.destinations().iter().enumerate() {
                assert!(
                    !overlap(*a, g.level),
                    "{w}x{hh}: destination {i} under the level button"
                );
                for b in g.destinations().iter().skip(i + 1) {
                    assert!(!overlap(*a, *b), "{w}x{hh}: two destinations overlap");
                }
            }
        }
    }
    Ok(())
}

/// The reference panel has the stated numbers, and the status bar and the nav bar are off.
#[test]
fn the_reference_panel_has_the_stated_geometry_and_no_bars() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    let g = *rail(&h)?.geometry();
    assert!((g.rail.width() - 120.0).abs() < 0.01);
    assert!(
        (g.band.height() - 40.0).abs() < 0.01,
        "the status strip is 40 high"
    );
    assert!((g.main.width() - 904.0).abs() < 0.01 && (g.main.height() - 560.0).abs() < 0.01);
    let layout = h.shell.layout();
    assert!(layout.status.is_none() && layout.nav.is_none() && layout.rail.is_none());
    assert_eq!(layout.content, g.main);
    assert!(!h.shell.config().status_bar.enabled && !h.shell.config().nav_bar.enabled);
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(1, "Coolant temperature high"));
    h.frames(3);
    let g = *rail(&h)?.geometry();
    assert!((g.band.height() - 84.0).abs() < 0.01);
    assert!((g.main.height() - 516.0).abs() < 0.01);
    // The panel is 300 du unless its one row of level buttons needs more for whole labels.
    assert!(
        (300.0..=330.0).contains(&g.panel.width()) && (g.panel.height() - 516.0).abs() < 0.01,
        "{:?}",
        g.panel
    );
    // The shade does not exist here.
    #[cfg(feature = "overlay")]
    {
        h.shell.handle().toggle_overlay();
        h.frames(3);
        assert!(h.shell.overlay().is_closed());
    }
    Ok(())
}

/// The docked keypad's keys are glove-sized: at least 64 × 56 on the reference panel, and the
/// open panel covers neither the band nor the rail.
#[test]
fn the_unlock_panel_has_glove_sized_keys_and_stays_off_the_band() -> fairing::Result<()> {
    for (w, hh) in [
        (1024.0, 600.0),
        (480.0, 800.0),
        (720.0, 720.0),
        (1920.0, 480.0),
    ] {
        let (mut h, _) = panel(config(true), w, hh)?;
        h.shell
            .handle()
            .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
        h.frames(3);
        let level = rail(&h)?.geometry().level;
        h.tap(level.center());
        h.frames(3);
        assert!(h.shell.unlock_prompt_visible(), "{w}x{hh}");
        let g = *rail(&h)?.geometry();
        // Every digit key, by the rectangle it takes a press in.
        for digit in 0..=9u8 {
            let key = h
                .shell
                .prompt_digit_rect(digit)
                .ok_or_else(|| fail(format!("{w}x{hh}: key {digit} is not on the panel")))?;
            assert!(
                g.panel.contains_rect(key),
                "{w}x{hh}: key {digit} at {key:?} is outside the panel {:?}",
                g.panel
            );
            assert!(!overlap(key, g.band) && !overlap(key, g.rail));
            if (w, hh) == (1024.0, 600.0) {
                assert!(
                    key.width() >= 64.0 - 0.01 && key.height() >= 56.0 - 0.01,
                    "key {digit} is {:?}, smaller than 64x56",
                    key.size()
                );
            }
            assert!(
                key.width() >= TARGET - 0.01 && key.height() >= TARGET - 0.01,
                "{w}x{hh}: key {digit} is {:?}, under a touch target",
                key.size()
            );
        }
        // The alarm is still there to read with the panel open.
        assert!(
            text_rect(&mut h, "Hydraulic pressure low").is_some(),
            "{w}x{hh}"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The latched model
// ---------------------------------------------------------------------------------------------

/// An alarm stays on the band until it is acknowledged, however long that takes, and the
/// band says which of how many it is.
#[test]
fn an_alarm_stays_until_it_is_acknowledged() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    assert_eq!(level_name(&h), "operator");
    h.shell.handle().set_machine_status(MachineStatus::new(
        "RUNNING",
        "Recipe A-12",
        fairing::alarm::StatusTone::Good,
    ));
    h.frames(2);
    assert!(
        text_rect(&mut h, "RUNNING").is_some(),
        "the status strip shows the host's line"
    );
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(7, "Coolant temperature high"));
    h.frames(2);
    assert!(matches!(
        events(&mut h).as_slice(),
        [.., ShellEvent::AlarmRaised { id: AlarmId(7) }]
    ));
    h.run_for(120.0);
    assert_eq!(
        count(&h)?,
        1,
        "nothing but an acknowledgement takes it away"
    );
    assert!(text_rect(&mut h, "Coolant temperature high").is_some());
    assert!(text_rect(&mut h, "1 of 1").is_some());
    assert!(
        text_rect(&mut h, "RUNNING").is_none(),
        "the alarm has the band"
    );
    // A second, more recent one takes the front; the first is still held.
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(8, "Hydraulic pressure low"));
    h.frames(2);
    assert_eq!(rail(&h)?.shown_alarm().map(|a| a.id), Some(AlarmId(8)));
    assert!(text_rect(&mut h, "1 of 2").is_some());
    assert!(
        text_rect(&mut h, "CRITICAL · 00:00:00").is_some()
            || text_rect(&mut h, "CRITICAL").is_some()
    );
    let _ = events(&mut h);
    tap_ack(&mut h)?;
    h.run_for(0.5);
    assert!(matches!(
        events(&mut h).as_slice(),
        [ShellEvent::AlarmAcknowledged { id: AlarmId(8) }]
    ));
    assert_eq!(rail(&h)?.shown_alarm().map(|a| a.id), Some(AlarmId(7)));
    assert_eq!(
        rail(&h)?.shown_alarm().map(|a| a.severity),
        Some(AlarmSeverity::Warning)
    );
    tap_ack(&mut h)?;
    h.run_for(0.5);
    assert_eq!(count(&h)?, 0);
    assert!(
        (band_height(&h)? - 40.0).abs() < 0.01,
        "back to the status strip"
    );
    assert!(text_rect(&mut h, "RUNNING").is_some());
    Ok(())
}

/// The band's body opens the alarms destination; the rail carries the unacknowledged count.
#[test]
fn the_band_body_opens_the_alarms_destination() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(1, "Coolant temperature high"));
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("home"));
    let band = rail(&h)?.geometry().band;
    h.tap(egui::pos2(band.min.x + 200.0, band.center().y));
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("alarms"));
    assert_eq!(count(&h)?, 1, "going to look is not acknowledging");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The acknowledgement's gate
// ---------------------------------------------------------------------------------------------

/// A session below the gate cannot acknowledge — from the button or through the handle. The
/// button offers the unlock, and the unlock acknowledges nothing by itself.
#[test]
fn an_insufficient_level_cannot_acknowledge() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.frames(3);
    let _ = events(&mut h);
    assert_eq!(level_name(&h), "viewer");
    // Through the handle: refused, reported, no prompt.
    h.shell.handle().acknowledge_alarm(AlarmId(1));
    h.frames(2);
    assert_eq!(count(&h)?, 1);
    assert!(!h.shell.unlock_prompt_visible());
    assert!(events(&mut h)
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAckDenied { id: AlarmId(1), .. })));
    // From the button: refused, and the unlock is offered.
    tap_ack(&mut h)?;
    h.frames(2);
    assert_eq!(count(&h)?, 1);
    assert!(h.shell.unlock_prompt_visible());
    let seen = events(&mut h);
    assert!(seen
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAckDenied { .. })));
    assert!(!seen
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAcknowledged { .. })));
    // The right PIN raises the session — and the alarm is still latched: no verdict is carried
    // across the change of session.
    tap_pin(&mut h, "1234")?;
    h.run_for(1.0);
    assert_eq!(level_name(&h), "operator");
    assert!(!h.shell.unlock_prompt_visible());
    assert_eq!(count(&h)?, 1, "the unlock must not acknowledge by itself");
    assert!(!events(&mut h)
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAcknowledged { .. })));
    // Pressed again by the session that now passes.
    tap_ack(&mut h)?;
    h.frames(2);
    assert_eq!(count(&h)?, 0);
    Ok(())
}

/// The gate is asked of the session as it is when the acknowledgement is decided: a session
/// that ended between the press and the release, or between the command and its handling,
/// acknowledges nothing.
#[test]
fn an_acknowledgement_is_decided_against_the_session_of_that_moment() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    assert_eq!(level_name(&h), "operator");
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(2, "Coolant temperature high"));
    h.frames(3);
    let _ = events(&mut h);
    // The finger goes down as an operator …
    let ack = rail(&h)?.geometry().ack;
    h.press(ack.center());
    h.frames(2);
    // … the session ends under it …
    h.shell.handle().logout();
    h.frames(2);
    assert_eq!(level_name(&h), "viewer");
    // … and the release acknowledges nothing.
    h.release(ack.center());
    h.frames(3);
    assert_eq!(
        count(&h)?,
        2,
        "the old session's standing must not acknowledge"
    );
    assert!(!events(&mut h)
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAcknowledged { .. })));
    if h.shell.unlock_prompt_visible() {
        h.shell.handle().back();
        h.frames(3);
    }
    // The same through the handle: the logout is queued ahead of the acknowledgement.
    unlock(&mut h, "1234")?;
    assert_eq!(level_name(&h), "operator");
    let _ = events(&mut h);
    let handle = h.shell.handle();
    handle.logout();
    handle.acknowledge_alarm(AlarmId(1));
    h.frames(3);
    assert_eq!(count(&h)?, 2);
    let seen = events(&mut h);
    assert!(seen
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAckDenied { id: AlarmId(1), .. })));
    assert!(!seen
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAcknowledged { .. })));
    // And the other way round: acknowledged first as an operator, then signed out.
    unlock(&mut h, "1234")?;
    let handle = h.shell.handle();
    handle.acknowledge_alarm(AlarmId(1));
    handle.logout();
    h.frames(3);
    assert_eq!(count(&h)?, 1);
    Ok(())
}

/// With the lock screen up, or the unlock prompt, the rail and the band take nothing: no
/// acknowledgement, no change of destination.
#[test]
fn the_rail_and_the_band_take_no_input_while_locked() -> fairing::Result<()> {
    let (mut h, counts) = panel(config(true), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.frames(3);
    // Locked: the session goes down and the lock screen stands over the panel.
    h.shell.launch(LaunchAction::Lock);
    h.frames(3);
    assert!(h.shell.lock_screen_visible());
    let _ = events(&mut h);
    let g = *rail(&h)?.geometry();
    tap_ack(&mut h)?;
    h.frames(2);
    tap_destination(&mut h, "trends")?;
    h.frames(2);
    h.tap(egui::pos2(g.band.min.x + 200.0, g.band.center().y));
    h.frames(2);
    h.tap(g.main.min + egui::vec2(40.0, 30.0));
    h.frames(2);
    assert_eq!(count(&h)?, 1, "a locked panel must not acknowledge");
    assert_eq!(rail(&h)?.selected(), Some("home"));
    assert_eq!(
        counts.home.get(),
        0,
        "the screen under the lock screen was pressed"
    );
    assert!(!events(&mut h).iter().any(|e| matches!(
        e,
        ShellEvent::AlarmAcknowledged { .. } | ShellEvent::ScreenOpened { .. }
    )));
    // The alarm is still there to read.
    assert!(text_rect(&mut h, "Hydraulic pressure low").is_some());
    // A locked session cannot acknowledge through the handle either.
    h.shell.handle().acknowledge_alarm(AlarmId(1));
    h.frames(2);
    assert_eq!(count(&h)?, 1);
    Ok(())
}

/// The unlock panel is the existing prompt: while it is open, a press on the band or on a
/// destination closes it at most — it never reaches the control underneath.
#[test]
fn the_band_takes_no_input_under_the_unlock_panel() -> fairing::Result<()> {
    let (mut h, counts) = panel(config(true), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.frames(3);
    let g = *rail(&h)?.geometry();
    // Open the panel again (an operator is offered the next level up).
    h.tap(g.level.center());
    h.frames(3);
    assert!(h.shell.unlock_prompt_visible());
    tap_ack(&mut h)?;
    h.frames(3);
    assert_eq!(
        count(&h)?,
        1,
        "ACK under the open panel must not acknowledge"
    );
    h.tap(g.level.center());
    h.frames(3);
    h.tap(g.level.center());
    h.frames(3);
    assert!(h.shell.unlock_prompt_visible());
    tap_destination(&mut h, "trends")?;
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("home"));
    // A press on the main area beside the panel does not reach the screen.
    if !h.shell.unlock_prompt_visible() {
        h.tap(g.level.center());
        h.frames(3);
    }
    h.tap(egui::pos2(g.panel.max.x + 80.0, g.main.min.y + 30.0));
    h.frames(3);
    assert_eq!(counts.home.get(), 0);
    Ok(())
}

/// A screen that calls back into the shell from inside its own frame gains nothing: the
/// acknowledgement it posts is decided like any other, once, against the session.
#[test]
fn a_screen_acknowledging_from_its_own_frame_goes_through_the_gate() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.frames(3);
    tap_destination(&mut h, "alarms")?;
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("alarms"));
    let _ = events(&mut h);
    // The alarms screen's button posts an acknowledgement from inside the frame, as a viewer.
    let main = rail(&h)?.geometry().main;
    h.tap(main.min + egui::vec2(60.0, 30.0));
    h.frames(3);
    assert_eq!(count(&h)?, 1);
    assert!(events(&mut h)
        .iter()
        .any(|e| matches!(e, ShellEvent::AlarmAckDenied { .. })));
    assert!(
        !h.shell.unlock_prompt_visible(),
        "only the band's own button offers the unlock"
    );
    // As an operator the same press acknowledges — exactly once, however often it is posted.
    unlock(&mut h, "1234")?;
    let _ = events(&mut h);
    let handle = h.shell.handle();
    handle.acknowledge_alarm(AlarmId(1));
    handle.acknowledge_alarm(AlarmId(1));
    let main = rail(&h)?.geometry().main;
    h.tap(main.min + egui::vec2(60.0, 30.0));
    h.frames(3);
    let acknowledged = events(&mut h)
        .iter()
        .filter(|e| matches!(e, ShellEvent::AlarmAcknowledged { .. }))
        .count();
    assert_eq!(acknowledged, 1, "one alarm is acknowledged once");
    assert_eq!(count(&h)?, 0);
    // An id raised again while acknowledgements for it are still queued is a new alarm: the
    // stale ones were already spent.
    handle.raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.frames(3);
    assert_eq!(count(&h)?, 1);
    Ok(())
}

/// A destination behind a gate asks for the unlock instead of opening, and opens nothing by
/// itself afterwards beyond what the existing unlock path carries.
#[test]
fn a_gated_destination_asks_before_it_opens() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    tap_destination(&mut h, "service")?;
    h.frames(3);
    assert!(h.shell.unlock_prompt_visible());
    assert_eq!(rail(&h)?.selected(), Some("home"));
    assert!(h.shell.workspace().find("service").is_none());
    // The operator's PIN is not enough for it.
    tap_pin(&mut h, "1234")?;
    h.run_for(1.0);
    assert!(h.shell.workspace().find("service").is_none());
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Destinations
// ---------------------------------------------------------------------------------------------

/// Choosing a destination replaces what is on show; a pushed screen gets a back control at
/// the main area's top-left and a destination's root has none.
#[test]
fn destinations_swap_the_main_area_and_deeper_screens_get_a_back_control() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    assert_eq!(
        rail(&h)?.selected(),
        Some("home"),
        "home is a registered screen, shown at start"
    );
    assert!(text_rect(&mut h, "Detail").is_none());
    tap_destination(&mut h, "recipes")?;
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("recipes"));
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("recipes")
    );
    // Back at a destination's root does nothing: there is no desktop to fall back to.
    h.shell.handle().back();
    h.frames(3);
    assert_eq!(rail(&h)?.selected(), Some("recipes"));
    assert!(!h.shell.workspace().is_home());
    // The recipes screen pushes a detail screen.
    let g = *rail(&h)?.geometry();
    h.tap(g.main.min + egui::vec2(60.0, 30.0));
    h.frames(4);
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("detail")
    );
    assert_eq!(
        rail(&h)?.selected(),
        Some("recipes"),
        "the rail still marks where it belongs"
    );
    let title =
        text_rect(&mut h, "Detail").ok_or_else(|| fail("the pushed screen has no header"))?;
    assert!(g.main.contains_rect(title) && title.min.x >= g.back.max.x - 0.01);
    // The back control, at the main area's top-left.
    assert_eq!(g.back.min, g.main.min);
    h.tap(g.back.center());
    h.frames(4);
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("recipes")
    );
    // Pushed again, then the rail: the destination wins and the stack is dropped.
    h.tap(g.main.min + egui::vec2(60.0, 30.0));
    h.frames(4);
    tap_destination(&mut h, "trends")?;
    h.frames(4);
    assert_eq!(rail(&h)?.selected(), Some("trends"));
    assert!(
        h.shell.workspace().find("detail").is_none(),
        "the stack went with its destination"
    );
    Ok(())
}

/// A screen the session may no longer see is off the glass at once, even while a destination
/// swap is carrying it out: one cleared from above the destination left, and that
/// destination's own root.
#[test]
fn a_revoked_screen_leaving_in_a_swap_is_not_drawn_again() -> fairing::Result<()> {
    for pushed in [true, false] {
        let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
        let drawn: Rc<Cell<u32>> = Rc::default();
        let count = Rc::clone(&drawn);
        h.shell.add(
            screen("deep", move |ui: &mut egui::Ui, _: &mut Cx<'_>| {
                count.set(count.get() + 1);
                ui.label("deep");
            })
            .title("Deep")
            .gate("service"),
        );
        h.shell.set_subject(fairing::access::Subject {
            level: fairing::access::Level(2),
            ..Default::default()
        });
        h.frame();
        if pushed {
            // Over the home destination: cleared, and held by the swap, when the rail leaves.
            h.shell.launch(LaunchAction::open("deep"));
        } else {
            // A gated destination, with the counted screen as what the session loses.
            h.shell.launch(LaunchAction::open("service"));
            h.run_for(1.0);
            h.shell.launch(LaunchAction::open("deep"));
            h.run_for(1.0);
            h.shell.handle().back();
        }
        h.run_for(1.0);
        let leaving = if pushed { "deep" } else { "service" };
        assert_eq!(
            h.shell
                .workspace()
                .focused()
                .map(fairing::workspace::Instance::decl_id),
            Some(leaving)
        );
        h.shell.launch(LaunchAction::open("trends"));
        h.frame();
        assert!(h.shell.workspace().is_swapping(), "still going");
        let before = drawn.get();
        assert!(before > 0);
        h.shell.set_subject(fairing::access::Subject::default());
        h.frames(3);
        assert_eq!(drawn.get(), before, "drawn after the revocation");
        assert!(!h.shell.workspace().is_swapping(), "the swap ended with it");
        assert!(h.shell.workspace().find(leaving).is_none());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------------------------

/// Rule 1: what an alarm says is whole on the frame it arrives — the text, the count and
/// the severity — while only the band's height is still on its way.
#[test]
fn an_alarm_reads_on_the_frame_it_arrives() -> fairing::Result<()> {
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    // One frame handles the command; the frame drawn next is the alarm's first.
    h.frame();
    let text = text_rect(&mut h, "Hydraulic pressure low")
        .ok_or_else(|| fail("the alarm's text is not on its arrival frame"))?;
    let g = *rail(&h)?.geometry();
    assert!(
        g.band.height() < 84.0 - 1.0,
        "the band is expected to be still growing"
    );
    assert!(
        g.band.contains_rect(text),
        "the text is inside the band as it stands: {text:?} {:?}",
        g.band
    );
    assert!(text_rect(&mut h, "1 of 1").is_some());
    assert_eq!(
        rail(&h)?.shown_alarm().map(|a| a.severity),
        Some(AlarmSeverity::Critical)
    );
    // 220 ms later the band is at its full height, and the motion has stopped.
    h.run_for(0.3);
    assert!((band_height(&h)? - 84.0).abs() < 0.01);
    assert!(
        !h.shell.is_animating(),
        "nothing loops once the band has arrived"
    );
    Ok(())
}

/// Rule 2: while anything is unacknowledged the band never goes below its full height, and
/// it starts down only once the count has reached zero (and after the hold).
#[test]
fn the_band_never_drops_while_an_alarm_is_unacknowledged() -> fairing::Result<()> {
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    h.run_for(1.0);
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(1, "Coolant temperature high"));
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(2, "Hydraulic pressure low"));
    h.run_for(0.4);
    assert!((band_height(&h)? - 84.0).abs() < 0.01);
    // Acknowledge one of two: the band holds through the text change.
    tap_ack(&mut h)?;
    for _ in 0..40 {
        h.frame();
        assert_eq!(count(&h)?, 1);
        assert!(
            (band_height(&h)? - 84.0).abs() < 0.01,
            "the band dropped with an alarm latched"
        );
    }
    // The last one: held at full height for the delay, then down.
    tap_ack(&mut h)?;
    assert_eq!(count(&h)?, 0);
    h.frames(3);
    assert!(
        (band_height(&h)? - 84.0).abs() < 0.01,
        "the shrink waits out its delay"
    );
    h.run_for(0.15);
    let mid = band_height(&h)?;
    assert!(
        mid < 84.0 && mid > 40.0,
        "the band is on its way down: {mid}"
    );
    // A new alarm catches it on the way: back up from where it is, never through the strip.
    h.shell.handle().raise_alarm(Alarm::warning(3, "Door open"));
    let mut last = mid;
    for _ in 0..30 {
        h.frame();
        let now = band_height(&h)?;
        assert!(
            now >= last - 0.01,
            "the band kept shrinking with an alarm latched"
        );
        last = now;
    }
    assert!((last - 84.0).abs() < 0.01);
    Ok(())
}

/// Rule 3: a pressed control never moves. The acknowledge button has one place whatever the
/// band's height, and a change of the band's height waits for a finger on the main area or
/// the band to lift.
#[test]
fn nothing_moves_under_a_finger() -> fairing::Result<()> {
    let (mut h, counts) = panel(config(false), 1024.0, 600.0)?;
    let before = *rail(&h)?.geometry();
    // A finger is down on a button in the main area when an alarm arrives.
    let at = before.main.min + egui::vec2(60.0, 30.0);
    h.press(at);
    h.frames(2);
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    for _ in 0..30 {
        h.frame();
        let g = *rail(&h)?.geometry();
        assert!(
            (g.band.height() - 40.0).abs() < 0.01,
            "the band moved under a held press"
        );
        assert_eq!(
            g.main_laid, before.main_laid,
            "the screen was laid out again under a press"
        );
    }
    // The alarm is not held back by that: it reads at once, in the band as it stands.
    assert!(text_rect(&mut h, "Hydraulic pressure low").is_some());
    h.release(at);
    h.frames(2);
    assert_eq!(
        counts.home.get(),
        1,
        "the held press still lands on what it went down on"
    );
    h.run_for(0.4);
    let grown = *rail(&h)?.geometry();
    assert!((grown.band.height() - 84.0).abs() < 0.01);
    // The acknowledge button is where it always is.
    assert_eq!(grown.ack, before.ack);
    // And the rail's buttons and the level button never move at all.
    assert_eq!(grown.destinations(), before.destinations());
    assert_eq!(grown.level, before.level);
    // A finger on ACK when a second alarm arrives: the alarm under the finger stays the one
    // shown — only the count rises — and the button stays put.
    unlock(&mut h, "1234")?;
    h.run_for(0.5);
    h.press(grown.ack.center());
    h.frames(2);
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(2, "Spindle overload"));
    h.frames(3);
    assert_eq!(rail(&h)?.shown_alarm().map(|a| a.id), Some(AlarmId(1)));
    assert!(
        text_rect(&mut h, "1 of 2").is_some(),
        "the count rises at once"
    );
    assert_eq!(rail(&h)?.geometry().ack, grown.ack);
    h.release(grown.ack.center());
    h.frames(2);
    // What was acknowledged is what was under the finger.
    assert!(rail(&h)?.alarms().get(AlarmId(1)).is_none());
    assert!(rail(&h)?.alarms().get(AlarmId(2)).is_some());
    Ok(())
}

/// Rule 4: an arriving screen takes input at its final place from its first frame, and the
/// one leaving takes none.
#[test]
fn an_arriving_screen_takes_input_at_its_final_place_at_once() -> fairing::Result<()> {
    let (mut h, counts) = panel(config(false), 1024.0, 600.0)?;
    h.run_for(0.5);
    let g = *rail(&h)?.geometry();
    let button = g.main.min + egui::vec2(60.0, 30.0);
    tap_destination(&mut h, "trends")?;
    // The swap has only just begun: both screens are on the glass.
    assert!(h.shell.is_animating());
    assert_eq!(
        rail(&h)?.selected(),
        Some("trends"),
        "the rail marks the target at once"
    );
    h.tap(button);
    assert!(
        h.shell.is_animating(),
        "the tap landed while the swap was still under way"
    );
    h.run_for(0.5);
    assert_eq!(
        counts.trends.get(),
        1,
        "the arriving screen takes the press where it will stand"
    );
    assert_eq!(counts.home.get(), 0, "the leaving screen takes none");
    assert!(!h.shell.is_animating());
    // A second destination chosen mid-way wins; nothing is queued behind it.
    tap_destination(&mut h, "home")?;
    h.frames(2);
    tap_destination(&mut h, "recipes")?;
    h.run_for(0.5);
    assert_eq!(rail(&h)?.selected(), Some("recipes"));
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("recipes")
    );
    Ok(())
}

/// The unlock panel slides, its hit area is the panel's final place from the first frame,
/// and the level button — which never moves — closes it from wherever it is.
#[test]
fn the_unlock_panel_slides_and_the_level_button_reverses_it() -> fairing::Result<()> {
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    h.run_for(0.5);
    let g = *rail(&h)?.geometry();
    h.tap(g.level.center());
    h.frames(2);
    assert!(h.shell.unlock_prompt_visible());
    let early = rail(&h)?.panel_slide();
    assert!(
        early > 0.0 && early < 1.0,
        "the panel is sliding in: {early}"
    );
    assert_eq!(rail(&h)?.geometry().level, g.level);
    // Pressed again while it opens: it goes back from where it is.
    h.tap(g.level.center());
    h.run_for(0.5);
    assert!(!h.shell.unlock_prompt_visible());
    assert!(!h.shell.is_animating());
    // Opened and left to arrive; then the PIN.
    h.tap(g.level.center());
    h.run_for(0.5);
    assert!((rail(&h)?.panel_slide() - 1.0).abs() < 0.001);
    assert_eq!(rail(&h)?.level_name(), "viewer");
    tap_pin(&mut h, "1234")?;
    h.run_for(1.0);
    assert!(!h.shell.unlock_prompt_visible());
    assert_eq!(
        rail(&h)?.level_name(),
        "operator",
        "the level button says who is signed in"
    );
    assert!(text_rect(&mut h, "operator").is_some());
    Ok(())
}

/// The level choice is one horizontal row at the top of the panel, at every panel shape: equal
/// buttons side by side, each a touch target, each label whole (never cut, never under the
/// smallest label size), all of it over the keys and inside the panel.
#[test]
fn the_level_choice_is_one_row_of_touch_targets_with_whole_labels() -> fairing::Result<()> {
    let small = fairing::theme::Theme::default().metrics.type_scale.small;
    for (w, hh) in [
        (1024.0, 600.0),
        (480.0, 800.0),
        (720.0, 720.0),
        (1920.0, 480.0),
    ] {
        let (mut h, _) = panel(config(true), w, hh)?;
        let level = rail(&h)?.geometry().level;
        h.tap(level.center());
        h.frames(3);
        assert!(h.shell.unlock_prompt_visible(), "{w}x{hh}");
        let g = *rail(&h)?.geometry();
        let mut cells = Vec::new();
        for index in 0..3 {
            cells.push(
                rail(&h)?
                    .level_choice_rect(index)
                    .ok_or_else(|| fail(format!("{w}x{hh}: no level button {index}")))?,
            );
        }
        assert!(rail(&h)?.level_choice_rect(3).is_none());
        let first = *cells.first().ok_or_else(|| fail("no cells"))?;
        for (index, cell) in cells.iter().enumerate() {
            assert!(
                (cell.min.y - first.min.y).abs() < 0.01 && (cell.max.y - first.max.y).abs() < 0.01,
                "{w}x{hh}: button {index} at {cell:?} is not on the row of {first:?}"
            );
            assert!(
                (cell.width() - first.width()).abs() < 0.01,
                "{w}x{hh}: the buttons are not equal: {cells:?}"
            );
            assert!(
                cell.width() >= TARGET - 0.01 && cell.height() >= TARGET - 0.01,
                "{w}x{hh}: button {index} is {:?}, under a touch target",
                cell.size()
            );
            assert!(
                g.panel.contains_rect(*cell),
                "{w}x{hh}: button {index} at {cell:?} is outside the panel {:?}",
                g.panel
            );
            assert!(!overlap(*cell, g.band) && !overlap(*cell, g.rail));
        }
        for pair in cells.windows(2) {
            if let [left, right] = pair {
                assert!(
                    left.max.x <= right.min.x + 0.01,
                    "{w}x{hh}: {left:?} and {right:?} are not side by side"
                );
            }
        }
        // Over the keys: the room under the row is the keypad's.
        for digit in 0..=9u8 {
            let key = h
                .shell
                .prompt_digit_rect(digit)
                .ok_or_else(|| fail(format!("{w}x{hh}: key {digit} is not on the panel")))?;
            assert!(first.max.y <= key.min.y + 0.01, "{w}x{hh}: key {digit}");
        }
        // Each label whole, inside its own button, at a legible size.
        for (label, cell) in ["Viewer", "Operator", "Maintainer"].iter().zip(&cells) {
            let text = text_rect(&mut h, label)
                .ok_or_else(|| fail(format!("{w}x{hh}: \"{label}\" is cut or missing")))?;
            assert!(
                cell.contains_rect(text.shrink(0.5)),
                "{w}x{hh}: \"{label}\" at {text:?} leaves its button {cell:?}"
            );
            assert!(
                text.height() >= small,
                "{w}x{hh}: \"{label}\" is set under the smallest label size"
            );
        }
        // The panel keeps to the main area, as wide as the row needed.
        assert!(g.main.contains_rect(g.panel), "{w}x{hh}");
    }
    Ok(())
}

/// The level buttons: an operator chooses Maintainer in the panel and the same prompt asks for
/// that level; the first button signs out.
#[test]
fn the_panel_offers_the_levels_through_the_same_prompt() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    let g = *rail(&h)?.geometry();
    h.tap(g.level.center());
    h.frames(3);
    let row = rail(&h)?
        .level_choice_rect(2)
        .ok_or_else(|| fail("the panel has no Maintainer row"))?;
    assert!(g.panel.contains_rect(row) && row.height() >= TARGET - 0.01);
    h.tap(row.center());
    h.frames(3);
    assert!(h.shell.unlock_prompt_visible());
    // The operator's PIN does not satisfy the maintainer's gate …
    tap_pin(&mut h, "1234")?;
    h.run_for(1.0);
    assert_ne!(level_name(&h), "maintainer");
    // … the maintainer's does.
    if !h.shell.unlock_prompt_visible() {
        h.tap(g.level.center());
        h.frames(3);
        let row = rail(&h)?
            .level_choice_rect(2)
            .ok_or_else(|| fail("no Maintainer row"))?;
        h.tap(row.center());
        h.frames(3);
    }
    tap_pin(&mut h, "9876")?;
    h.run_for(1.0);
    assert_eq!(level_name(&h), "maintainer");
    // The first row, away from the starting level: sign out.
    h.tap(g.level.center());
    h.frames(3);
    let first = rail(&h)?
        .level_choice_rect(0)
        .ok_or_else(|| fail("no first row"))?;
    h.tap(first.center());
    h.frames(4);
    assert_eq!(level_name(&h), "viewer");
    assert!(!h.shell.unlock_prompt_visible());
    Ok(())
}

/// The acknowledge button ignores a second press for 250 ms after one it took, so a double
/// tap cannot take the next alarm with it — with reduced motion too.
#[test]
fn the_acknowledge_button_guards_against_a_second_press() -> fairing::Result<()> {
    for reduce in [false, true] {
        let (mut h, _) = panel(config(reduce), 1024.0, 600.0)?;
        unlock(&mut h, "1234")?;
        h.run_for(1.0);
        for id in 1..=3 {
            h.shell
                .handle()
                .raise_alarm(Alarm::critical(id, format!("Alarm {id}")));
        }
        h.run_for(0.5);
        tap_ack(&mut h)?;
        assert_eq!(count(&h)?, 2);
        assert!(rail(&h)?.ack_guarded());
        // Straight away, and again at about 150 ms: both ignored.
        tap_ack(&mut h)?;
        h.run_for(0.1);
        tap_ack(&mut h)?;
        assert_eq!(
            count(&h)?,
            2,
            "reduce={reduce}: the guard let a second press through"
        );
        // Past 250 ms the button is live again.
        h.run_for(0.2);
        assert!(!rail(&h)?.ack_guarded());
        tap_ack(&mut h)?;
        assert_eq!(count(&h)?, 1, "reduce={reduce}");
    }
    Ok(())
}

/// From one frame: the band's fill and which of the two texts is drawn.
fn band_look(h: &mut Harness, texts: [&str; 2]) -> fairing::Result<(egui::Color32, [bool; 2])> {
    struct Look<'a> {
        band: egui::Rect,
        texts: [&'a str; 2],
        fill: Option<egui::Color32>,
        drawn: [bool; 2],
    }
    fn walk(shape: &egui::Shape, look: &mut Look<'_>) {
        match shape {
            egui::Shape::Rect(rect) if look.fill.is_none() && rect.rect == look.band => {
                look.fill = Some(rect.fill);
            }
            egui::Shape::Text(text) => {
                for (drawn, wanted) in look.drawn.iter_mut().zip(look.texts) {
                    if text.galley.text() == wanted {
                        *drawn = true;
                    }
                }
            }
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    walk(s, look);
                }
            }
            _ => {}
        }
    }
    let mut look = Look {
        band: rail(h)?.geometry().band,
        texts,
        fill: None,
        drawn: [false; 2],
    };
    for clipped in h.frame_shapes() {
        walk(&clipped.shape, &mut look);
    }
    let fill = look
        .fill
        .ok_or_else(|| fail("the band's fill is not drawn"))?;
    Ok((fill, look.drawn))
}

/// While an acknowledgement swaps the text, the fill is that of the alarm whose text is drawn:
/// a critical alarm's words never sit on a warning's colour, nor the reverse.
#[test]
fn the_band_fill_belongs_to_the_text_on_it() -> fairing::Result<()> {
    const WARN: &str = "Coolant temperature high";
    const CRIT: &str = "Hydraulic pressure low";
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    unlock(&mut h, "1234")?;
    h.run_for(1.0);
    h.shell.handle().raise_alarm(Alarm::warning(1, WARN));
    h.run_for(0.5);
    h.shell.handle().raise_alarm(Alarm::critical(2, CRIT));
    h.run_for(1.0);
    let (critical_fill, drawn) = band_look(&mut h, [CRIT, WARN])?;
    assert_eq!(drawn, [true, false], "the critical alarm is the one shown");
    tap_ack(&mut h)?;
    assert_eq!(count(&h)?, 1);
    let mut seen = Vec::new();
    for _ in 0..40 {
        let (fill, drawn) = band_look(&mut h, [CRIT, WARN])?;
        assert!(
            drawn[0] != drawn[1],
            "exactly one alarm's text is on the band: {drawn:?}"
        );
        assert_eq!(
            fill == critical_fill,
            drawn[0],
            "the fill and the text are of different alarms"
        );
        seen.push(drawn[0]);
    }
    assert_eq!(
        seen.first(),
        Some(&true),
        "the swap starts from the acknowledged alarm's text"
    );
    assert_eq!(seen.last(), Some(&false), "and ends on the next alarm");
    Ok(())
}

/// Back pressed while a deeper screen is still sliding in turns it round where it is: the pop
/// starts at the progress that matches the push's, not from the far edge.
#[test]
fn back_during_a_push_returns_from_where_the_screen_is() -> fairing::Result<()> {
    use fairing::workspace::StackTransition;
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    tap_destination(&mut h, "recipes")?;
    h.run_for(1.0);
    let g = *rail(&h)?.geometry();
    h.tap(g.main.min + egui::vec2(60.0, 30.0));
    // Step until the push is under way but short of half.
    let mut pushed = None;
    for _ in 0..12 {
        h.frames(1);
        if let StackTransition::Pushing { t } = h.shell.workspace().stack_transition() {
            if t.value() > 0.05 {
                pushed = Some(t.value());
                break;
            }
        }
    }
    let pushed = pushed.ok_or_else(|| fail("the push never showed part-way"))?;
    assert!(pushed < 0.6, "caught too late to tell: {pushed}");
    h.shell.handle().back();
    h.frames(1);
    let StackTransition::Popping { t, .. } = h.shell.workspace().stack_transition() else {
        return Err(fail("back did not start a pop"));
    };
    assert!(
        t.value() >= 1.0 - pushed - 0.001,
        "the pop began at {} with the push at {pushed}",
        t.value()
    );
    h.run_for(1.0);
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("recipes")
    );
    Ok(())
}

/// The line an escalation draws on the band's top edge: the opacity of a 4 du rect there.
fn escalation_line(h: &mut Harness) -> fairing::Result<f32> {
    fn walk(shape: &egui::Shape, edge: egui::Rect, alpha: &mut f32) {
        match shape {
            egui::Shape::Rect(rect) if rect.rect == edge => {
                *alpha = alpha.max(f32::from(rect.fill.a()) / 255.0);
            }
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    walk(s, edge, alpha);
                }
            }
            _ => {}
        }
    }
    let band = rail(h)?.geometry().band;
    let edge = egui::Rect::from_min_size(band.min, egui::vec2(band.width(), 4.0));
    let mut alpha = 0.0;
    for clipped in h.frame_shapes() {
        walk(&clipped.shape, edge, &mut alpha);
    }
    Ok(alpha)
}

/// A critical alarm over a warning marks the band's top edge once: drawn on arrival, fading,
/// gone after its 320 ms. A warning alone, or a second critical, draws none.
#[test]
fn an_escalation_marks_the_band_edge_once() -> fairing::Result<()> {
    let (mut h, _) = panel(config(false), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(1, "Coolant temperature high"));
    h.run_for(1.0);
    assert!(
        escalation_line(&mut h)? == 0.0,
        "a warning is no escalation"
    );
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(2, "Hydraulic pressure low"));
    h.frames(1);
    let first = escalation_line(&mut h)?;
    assert!(first > 0.5, "the line is plain on arrival: {first}");
    h.run_for(0.15);
    let mid = escalation_line(&mut h)?;
    assert!(mid > 0.0 && mid < first, "it fades: {first} then {mid}");
    h.run_for(0.4);
    assert!(escalation_line(&mut h)? == 0.0, "and is gone");
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(3, "Spindle overload"));
    h.frames(2);
    assert!(
        escalation_line(&mut h)? == 0.0,
        "a second critical alarm is not an escalation"
    );
    Ok(())
}

/// With reduced motion every move is immediate.
#[test]
fn reduced_motion_moves_nothing() -> fairing::Result<()> {
    let (mut h, _) = panel(config(true), 1024.0, 600.0)?;
    h.shell
        .handle()
        .raise_alarm(Alarm::warning(1, "Coolant temperature high"));
    h.frames(2);
    assert!((band_height(&h)? - 84.0).abs() < 0.01);
    tap_destination(&mut h, "trends")?;
    h.frames(2);
    assert_eq!(
        h.shell
            .workspace()
            .focused()
            .map(fairing::workspace::Instance::decl_id),
        Some("trends")
    );
    let level = rail(&h)?.geometry().level;
    h.tap(level.center());
    h.frames(2);
    assert!((rail(&h)?.panel_slide() - 1.0).abs() < 0.001);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The default structure
// ---------------------------------------------------------------------------------------------

/// Nothing of this exists unless it is asked for.
#[test]
fn the_default_structure_has_no_rail_and_no_band() -> fairing::Result<()> {
    let mut config = access_config(&["viewer", "operator"], Some("viewer"));
    config.motion.reduce = true;
    assert_eq!(config.shell.structure, ShellStructure::Desktop);
    let mut h = Harness::new(config, fairing::services::Services::null())?;
    h.frames(3);
    assert!(h.shell.rail_alarm().is_none());
    assert!(h.shell.layout().status.is_some() && h.shell.layout().nav.is_some());
    // An alarm raised at a shell without a band is dropped, not latched somewhere unseen.
    h.shell
        .handle()
        .raise_alarm(Alarm::critical(1, "Hydraulic pressure low"));
    h.shell.handle().acknowledge_alarm(AlarmId(1));
    h.frames(3);
    assert!(!h.shell.poll_events().iter().any(|e| matches!(
        e,
        ShellEvent::AlarmRaised { .. } | ShellEvent::AlarmAcknowledged { .. }
    )));
    Ok(())
}

/// The config refuses what the structure cannot draw.
#[test]
fn the_config_is_checked() {
    let mut bad = config(true);
    "nowhere".clone_into(&mut bad.rail_alarm.alarms);
    assert!(bad.validate().is_err());
    let mut bad = config(true);
    bad.rail_alarm.destinations = (0..7).map(|i| format!("d{i}")).collect();
    bad.rail_alarm.alarms.clear();
    assert!(bad.validate().is_err());
    let mut bad = config(true);
    bad.rail_alarm.strip_height = 100.0;
    assert!(bad.validate().is_err());
    assert!(config(true).validate().is_ok());
    let parsed: Result<ShellConfig, _> = toml::from_str(
        "[shell]\nstructure = \"rail_alarm\"\n[rail_alarm]\ndestinations = [\"home\"]\nack_gate = \"alarm.ack\"\n[[rail_alarm.levels]]\nlabel = \"Operator\"\ngate = \"level.operator\"\n",
    );
    assert!(parsed.is_ok_and(
        |c| c.shell.structure == ShellStructure::RailAlarm && c.rail_alarm.levels.len() == 1
    ));
}
