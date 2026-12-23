# 11. The rail-and-alarm-band structure

An opt-in arrangement of the shell for machine panels whose operator has to see an alarm
from across the room and reach five places with a glove on. The default structure — status
bar, nav bar, icon desktop, shade — is untouched unless this one is chosen.

```toml
[shell]
structure = "rail_alarm"
```

It has three regions. Two never change:

| Region | 1024 × 600 | What it holds |
|---|---|---|
| **Destination rail** | Left, 120 du wide | Up to six registered screens, each with its icon, its label, a selected mark and a badge; under them the **level button** — a padlock and the session's level |
| **Alarm band** | Bottom, 84 du with an alarm, 40 du without | The most recent unacknowledged alarm: severity icon and word, time, text, "1 of N", the **ACK** button. With nothing unacknowledged, one line of machine status |
| **Main area** | The rest | The only region that swaps. A screen pushed over a destination gets a back control at its top-left |

Off in this structure, whatever the rest of the config says: the status bar, the nav bar, the
icon desktop and its rail, the shade, the recent screens, and the split.

The bundled `machine_panel` example is a whole panel built this way:

```text
cargo run -p fairing --example machine_panel
cargo run -p fairing --example machine_panel -- --size=480x800
```

## 1. Setting it up

```toml
[shell]
structure = "rail_alarm"

[rail_alarm]
destinations = ["home", "trends", "recipes", "alarms", "service"]
home = "home"            # shown at start and on Home; empty = the first destination
alarms = "alarms"        # the band's body opens it; its rail button carries the count
ack_gate = "alarm.ack"   # who may acknowledge; empty = anyone at the panel

[[rail_alarm.levels]]    # the unlock panel's choices, lowest first
label = "Viewer"
gate = "level.viewer"
[[rail_alarm.levels]]
label = "Operator"
gate = "level.operator"
[[rail_alarm.levels]]
label = "Maintainer"
gate = "level.maintainer"

[access]
mode = "prompt"
levels = ["viewer", "operator", "maintainer"]
default_gate = "viewer"

[access.gates]
"alarm.ack" = "operator"
"level.viewer" = "viewer"
"level.operator" = "operator"
"level.maintainer" = "maintainer"
service = "maintainer"
```

The same in code:

```rust,no_run
# fn main() -> fairing::Result<()> {
use fairing::config::{RailAlarmConfig, RailLevelConfig, ShellStructure};
use fairing::{icon, screen, Cx, ShellConfig};

let mut config = ShellConfig::default();
config.shell.structure = ShellStructure::RailAlarm;
let mut rail = RailAlarmConfig::default();
rail.destinations = vec!["home".to_owned(), "alarms".to_owned()];
rail.alarms = "alarms".to_owned();
rail.ack_gate = "alarm.ack".to_owned();
rail.levels = vec![RailLevelConfig::new("Operator", "level.operator")];
config.rail_alarm = rail;

# let ctx = egui::Context::default();
let mut shell = fairing::Shell::builder(config).build(&ctx)?;
shell.add(
    screen("home", |ui: &mut egui::Ui, _: &mut Cx<'_>| {
        ui.label("live overview");
    })
    .title("Home")
    .icon(icon::HOME),
);
shell.add(
    screen("alarms", |ui: &mut egui::Ui, _: &mut Cx<'_>| {
        ui.label("alarm log");
    })
    .title("Alarms")
    .icon(icon::BELL),
);
# Ok(())
# }
```

`ShellBuilder::structure(ShellStructure::RailAlarm)` and
`ShellBuilder::rail_alarm(RailAlarmConfig)` set the same two things on a builder.

A destination is nothing more than a registered screen's id: its declaration supplies the
icon, the label and the gate. **Home is a screen you register**, not the icon desktop. A
destination behind a gate the session does not pass is drawn muted with a padlock, and
pressing it opens the unlock panel.

## 2. Alarms

The host posts alarms; the shell latches them.

```rust,no_run
# fn demo(shell: &mut fairing::Shell) {
use fairing::alarm::{Alarm, AlarmId, MachineStatus, StatusTone};
use fairing::ShellEvent;

let handle = shell.handle();
handle.set_machine_status(MachineStatus::new("RUNNING", "Recipe A-12", StatusTone::Good));
handle.raise_alarm(Alarm::critical(102, "Hydraulic pressure low"));

for event in shell.poll_events() {
    match event {
        // Tell the controller. This is the only way an alarm leaves the band.
        ShellEvent::AlarmAcknowledged { id } => { let _: AlarmId = id; }
        // The session did not pass `ack_gate`; the alarm is still latched.
        ShellEvent::AlarmAckDenied { .. } => {}
        _ => {}
    }
}
# }
```

| Rule | Detail |
|---|---|
| **Latched** | An alarm stays until it is acknowledged. Nothing else removes it — not time, not a change of screen, not a change of session. There is deliberately no "clear" call |
| Same id again | Raising an id that is still latched updates its text and severity in place; it is not a second alarm |
| Which one shows | `band_order = "recent"` (default): the latest raised. `"severity"`: the most severe, latest first among equals |
| Severity | `Alarm::warning` / `Alarm::critical`. The band's fill is the theme's `warning` / `danger`, and never colour alone: each carries its own icon and the word |
| Capacity | `max_alarms` (64). One raised past that is refused with `ShellEvent::AlarmRefused` rather than silently pushing an unacknowledged alarm out |
| The time shown | `Alarm::raised_at`, or the shell's clock when the alarm arrives |
| The band's body | A press anywhere but ACK opens the `alarms` destination. Looking is not acknowledging |

`Shell::rail_alarm()` returns a read-only view — the unacknowledged alarms, the one shown,
the geometry of every region and control — for a host's own screens and for tests.

## 3. Who may acknowledge

`ack_gate` names a gate. It is asked of the session **at the moment of each
acknowledgement** — on the frame the press is let go, or when the command is handled — and
never earlier:

- A session below the gate cannot acknowledge. The button shows a padlock before it is
  pressed; a press reports `AlarmAckDenied` and opens the unlock panel for that gate.
- The unlock **does not acknowledge**. Nothing is carried from the refused press across the
  change of session: the alarm stays latched until the button is pressed again by a session
  that passes then.
- A session that ends while a finger is on ACK acknowledges nothing on release.
- While the unlock panel or the lock screen is up, the rail and the band take no input at
  all. A locked panel cannot acknowledge.
- `ShellHandle::acknowledge_alarm(id)` — for a hardware ACK key, say — goes through the same
  gate. A screen calling it from inside its own frame gains nothing by that.
- After a press the button ignores presses for `[motion.band] ack_guard_ms` (250 ms), so a
  double tap cannot take the next alarm with it.

Leave `ack_gate` empty only where anyone standing at the panel may silence an alarm.

## 4. The level button and the unlock panel

The level button opens the shell's **existing unlock prompt**, docked: it slides out from
beside the rail inside the main area, with the level choice, the PIN dots and a keypad whose
keys are at least 64 × 56 du on the reference panel. It never covers the alarm band.

The level choice is **one horizontal row** of equal buttons at the top of the panel, so that
everything under it is the keypad's, and its keys grow into that room (up to 1.6 touch
targets tall). Each button is at least a touch target across and carries its level's name
whole, at the body size where that fits and at the smallest label size otherwise — never
smaller. Where the names would not fit at `panel_width`, **the panel is drawn wider**, as wide
as the row needs and never past the main area less one touch target; only beyond that are
names cut with an ellipsis, and the panel's title always gives the level being asked for in
full ("Unlock · Maintainer"). At most four levels are accepted.

Everything behind it is [05 Access control](05-access-control.md) unchanged: the same
authenticator, the same attempt limit and lockout, the same session rules. `[access] mode`
must be `"prompt"` with an authenticator (`[access.pin_table]`, or your own).

| Control | Does |
|---|---|
| Level button | Asks for the lowest `[[rail_alarm.levels]]` gate the session does not pass; with no levels configured, the gate `rail.level`. Pressed again, it closes the panel |
| A level button with a padlock | A level the session does not pass: the prompt asks for that level's gate instead. The one being asked for has the heavier border and a bar along its foot |
| The first level button, while signed in above the starting level | Signs out (`LaunchAction::Logout`) |
| The level button with the tick | The level in force |

The lock screen keeps its own look and, in this structure, leaves the alarm band in sight.

## 5. Other panel shapes

The arrangement follows the panel's proportions; nothing is configured per shape.

| Panel | Arrangement |
|---|---|
| Landscape, e.g. 1024 × 600 | Rail left, band along the bottom beside it |
| Square, e.g. 720 × 720 | The same, with a narrower rail (it scales with the width, down to a touch target and its margins) |
| Portrait (taller than 1.2 × its width), e.g. 480 × 800 | The rail becomes a **tab row** along the bottom, the band sits directly above it, and the unlock panel rises from the bottom |
| Very wide (at least 2.5 × its height), e.g. 1920 × 480 | The band becomes a **column** down the right (`column_ratio`, 20 % of the width), the main area in the middle |

At every shape the regions tile the screen without overlapping, the unlock panel stays
inside the main area, and every control is at least the theme's touch target.

## 6. Motion

Every duration, easing and offset of this structure is a token in `[motion.rail]`,
`[motion.band]` and `[motion.panel]` ([07 §10.13–§10.15](07-config-reference.md#1013-motionrail)).
The rules the defaults are built on:

1. **An alarm never waits.** Its text, colour and count are whole on the frame it arrives;
   only the band's height is still moving.
2. **The band never drops while anything is unacknowledged.** It starts down only after the
   count reaches zero, and a new alarm catches it on the way.
3. **Nothing moves under a finger.** ACK, the rail buttons and the keypad keys have fixed
   places; a press shows as a fill. While a finger is down on the main area or the band, a
   change of the band's height waits for it to lift.
4. **A press lands where things will be.** An arriving screen or panel takes input at its
   final place from its first frame; one leaving takes none.
5. Interruptions retarget from where things are; nothing is queued.
6. `[motion] reduce = true` makes every move immediate. The escalation line and the ACK
   guard stay: neither moves anything.
7. Nothing loops. Once the tweens end the shell stops repainting.

## 7. What is not here

- **Host callbacks.** The structure takes none: destinations are screen ids, alarms and the
  status line are data, and an acknowledgement comes back as an event.
- **The shade and the recent screens.** `LaunchAction::OpenOverlay`, the edge pulls and the
  emergency gesture's shade do nothing in this structure.
- **A second unlock path.** The panel is the prompt of chapter 05 with a different place to
  stand.

## Related pages

| Topic | Page |
|---|---|
| Every `[rail_alarm]` and `[motion.*]` key | [07 §17](07-config-reference.md#17-rail_alarm) |
| Levels, gates, the authenticator, lockout | [05 Access control](05-access-control.md) |
| Registering screens and pushing deeper ones | [02 Screens](02-screens.md) |
