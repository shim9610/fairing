//! The rail-and-alarm-band structure (`[shell] structure = "rail_alarm"`).
//!
//! Three regions, two of them fixed: a **destination rail**, an **alarm band**, and the **main
//! area** between them — the only one that ever changes. The status bar, the nav bar, the icon
//! desktop, the shade, the overview and the split panes are off.
//!
//! # What this module adds, and what decides each of them
//!
//! Everything here is state the shell owns and data the host posts; the structure takes **no
//! host callback**. Each new effect is decided where the shell already decides its like:
//!
//! | effect | path | decided by |
//! |---|---|---|
//! | a destination opens | rail press → `Shell::launch_in(LaunchAction::open)` | the screen's gate, in `open_screen`, at the press |
//! | the band's body opens the alarms destination | the same | the same |
//! | an alarm is acknowledged | ACK press, or `ShellHandle::acknowledge_alarm` → `Shell::acknowledge_alarm_in` | `[rail_alarm] ack_gate` against the session **at that moment** |
//! | the unlock panel opens | level button → `Shell::request_unlock` | the existing prompt, authenticator and access kernel |
//! | a level is chosen in the panel | `PromptAction::Choose` → `Shell::request_unlock` | the same |
//! | the session is ended from the panel | `PromptAction::SignOut` → `LaunchAction::Logout` | the existing `end_session` |
//!
//! Nothing is remembered between a refusal and a later grant: an acknowledgement refused for
//! want of a level asks for the unlock with **no continuation**, so the alarm stays latched
//! until the button is pressed again by a session that passes the gate then.
//!
//! While the unlock prompt or the lock screen is up, the rail and the band are inert: the
//! prompt's backdrop takes every press on the screen, as it does in the default structure, and
//! this module does not offer its controls to egui at all.

mod draw;
mod geometry;

pub(super) use draw::draw;
pub(crate) use geometry::BACK;
pub use geometry::{RailAlarmGeometry, RailShape};

use super::{AppRef, Layout, Shell, ShellEvent};
use crate::access::prompt::{Dock, DockChoice, DockSide, Placement};
use crate::access::{Access, Gate};
use crate::alarm::{Alarm, AlarmBook, AlarmId, AlarmSeverity, MachineStatus, Raised};
use crate::config::RailAlarmConfig;
use crate::desktop::Badge;
use crate::motion::{Animated, Easing, Tween};
use crate::runtime::later;
use crate::screen::LaunchAction;
use crate::theme::MotionTokens;
use crate::workspace::{Instance, SwapTarget, Task, Workspace};
use egui::Rect;
use std::time::Instant;

/// The gate the level button asks for where `[[rail_alarm.levels]]` names none.
pub const RAIL_LEVEL_GATE: Gate = Gate::borrowed("rail.level");

/// The built-in strings (keys of the string table).
pub(crate) mod labels {
    pub(crate) const UNLOCK: &str = "Unlock";
    pub(crate) const ACK: &str = "ACK";
    pub(crate) const COUNT: &str = "{i} of {n}";
    pub(crate) const WARNING: &str = "WARNING";
    pub(crate) const CRITICAL: &str = "CRITICAL";
    pub(crate) const NO_ALARMS: &str = "No active alarms";
}

/// How close a band height has to be to count as arrived, in points.
const SETTLED: f32 = 0.5;

/// What the rail or the band asked for this frame. Carried to the end of the frame, where the
/// shell's own paths decide it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RailAction {
    /// A destination's button.
    Open(String),
    /// The band's body.
    BandBody,
    /// The acknowledge button, for the alarm it showed.
    Ack(AlarmId),
    /// The level button.
    Level,
}

/// Who asked for an acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AckSource {
    /// The band's button: a refusal offers the unlock.
    Band,
    /// A command through the handle: a refusal is only reported.
    Command,
}

/// What the level button says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct LevelFace {
    /// The session's level, as [`Access::subject_name`] gives it.
    pub(super) name: String,
    /// Whether the session is away from where it starts.
    pub(super) away: bool,
}

/// The band's text changing after an acknowledgement: the alarm that was shown fades out, then
/// the next one fades in.
#[derive(Debug, Clone)]
pub(super) struct TextSwap {
    /// The alarm that was acknowledged.
    pub(super) old: Alarm,
    /// `0..1` the old text leaving, `1..2` the new one arriving.
    pub(super) t: Animated<f32>,
}

/// The structure's state.
#[derive(Debug)]
pub(super) struct RailAlarmState {
    pub(super) cfg: RailAlarmConfig,
    pub(super) ack_gate: Option<Gate>,
    pub(super) choices: Vec<DockChoice>,
    pub(super) book: AlarmBook,
    pub(super) status: MachineStatus,
    pub(super) badges: Vec<(String, Badge)>,
    pub(super) geometry: RailAlarmGeometry,
    /// The width the unlock panel's level row needs for its labels to be whole.
    pub(super) panel_need: f32,
    /// The band's height, between the strip's and the full one.
    pub(super) band_h: Animated<f32>,
    /// When the band may start to shrink after the last acknowledgement.
    pub(super) shrink_at: Option<Instant>,
    /// The alarm on the band.
    pub(super) shown: Option<AlarmId>,
    pub(super) swap: Option<TextSwap>,
    /// The escalation line's opacity.
    pub(super) flash: Animated<f32>,
    /// Until when the acknowledge button ignores presses.
    pub(super) ack_guard: Option<Instant>,
    /// The selected mark's place on the rail, as a destination index.
    pub(super) mark: Animated<f32>,
    pub(super) selected: Option<usize>,
    pub(super) level: LevelFace,
    pub(super) level_was: Option<LevelFace>,
    pub(super) level_fade: Animated<f32>,
    /// A press is down where a change of the band's height would move what is under it.
    pub(super) held: bool,
    /// A press is down on the band.
    pub(super) band_pressed: bool,
    pub(super) action: Option<RailAction>,
    /// The home destination was refused by its gate: said once, not every frame.
    home_refused: bool,
}

impl RailAlarmState {
    pub(super) fn new(cfg: &RailAlarmConfig) -> Self {
        let ack = cfg.ack_gate.trim();
        Self {
            cfg: cfg.clone(),
            ack_gate: (!ack.is_empty()).then(|| Gate::from(ack)),
            choices: cfg
                .levels
                .iter()
                .map(|level| DockChoice {
                    label: level.label.clone(),
                    gate: Gate::from(level.gate.trim()),
                    passed: false,
                })
                .collect(),
            book: AlarmBook::with_capacity(cfg.max_alarms),
            status: MachineStatus::default(),
            badges: Vec::new(),
            geometry: RailAlarmGeometry::default(),
            panel_need: 0.0,
            band_h: Animated::new(cfg.strip_height),
            shrink_at: None,
            shown: None,
            swap: None,
            flash: Animated::new(0.0),
            ack_guard: None,
            mark: Animated::new(0.0),
            selected: None,
            level: LevelFace::default(),
            level_was: None,
            level_fade: Animated::new(1.0),
            held: false,
            band_pressed: false,
            action: None,
            home_refused: false,
        }
    }

    /// The destination `id` is, by its place on the rail.
    pub(super) fn destination(&self, id: &str) -> Option<usize> {
        self.cfg.destinations.iter().position(|d| d == id)
    }

    /// The alarms destination, where one is named.
    pub(super) fn alarms_id(&self) -> Option<&str> {
        let id = self.cfg.alarms.trim();
        (!id.is_empty()).then_some(id)
    }

    /// The alarm the band shows.
    pub(super) fn shown_alarm(&self) -> Option<&Alarm> {
        self.shown.and_then(|id| self.book.get(id))
    }

    /// Whether the acknowledge button is ignoring presses.
    pub(super) fn ack_guarded(&self, now: Instant) -> bool {
        self.ack_guard.is_some_and(|until| now < until)
    }

    fn is_animating(&self) -> bool {
        (self.band_h.is_animating() && !self.held)
            || self.swap.is_some()
            || self.flash.is_animating()
            || self.mark.is_animating()
            || self.level_fade.is_animating()
    }

    fn next_deadline(&self) -> Option<Instant> {
        match (self.shrink_at, self.ack_guard) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Advance the band: its height, the alarm it shows, its fades. Its content is never
    /// animated in: what an alarm says is whole on the frame it arrives.
    fn tick_band(&mut self, now: Instant, dt: f32, tokens: &MotionTokens) {
        let full = self.cfg.band_height;
        let strip = self.cfg.strip_height;
        if self.book.is_empty() {
            // The band only starts down once nothing is left to acknowledge, and after a hold.
            if (self.band_h.target() - strip).abs() > SETTLED {
                let at = *self
                    .shrink_at
                    .get_or_insert(later(now, tokens.band.shrink_delay));
                if now >= at && !self.held {
                    self.band_h.to(strip, tokens.band.shrink);
                    self.shrink_at = None;
                }
            } else {
                self.shrink_at = None;
            }
        } else {
            self.shrink_at = None;
            // Retargeted from wherever it is — a new alarm catches a shrinking band.
            if (self.band_h.target() - full).abs() > SETTLED && !self.held {
                self.band_h.to(full, tokens.band.grow);
            }
        }
        // A press is never moved from under the finger: the height waits for the release.
        if !self.held {
            let _ = self.band_h.tick(dt);
        }
        let front = self.book.front(self.cfg.band_order).map(|alarm| alarm.id);
        let keep = self.band_pressed && self.shown.is_some_and(|id| self.book.get(id).is_some());
        if !keep {
            self.shown = front;
        }
        if let Some(swap) = self.swap.as_mut() {
            if !swap.t.tick(dt) {
                self.swap = None;
            }
        }
        let _ = self.flash.tick(dt);
        if self.ack_guard.is_some_and(|until| now >= until) {
            self.ack_guard = None;
        }
    }

    /// Advance the rail: the selected mark and the level button's face.
    fn tick_rail(
        &mut self,
        dt: f32,
        tokens: &MotionTokens,
        (access, strings): (&Access, &crate::i18n::Strings),
        workspace: &Workspace,
    ) {
        let selected = workspace
            .active_task()
            .and_then(Task::root_id)
            .and_then(|id| self.destination(id));
        if selected != self.selected {
            #[allow(clippy::cast_precision_loss)] // At most six destinations.
            if let Some(index) = selected {
                if self.selected.is_some() {
                    self.mark.to(index as f32, tokens.rail.select);
                } else {
                    self.mark.snap(index as f32);
                }
            }
            self.selected = selected;
        }
        let _ = self.mark.tick(dt);
        let name = access.subject_name(strings);
        let away = access.away_from_start();
        if self.level.name != name || self.level.away != away {
            let was = std::mem::replace(
                &mut self.level,
                LevelFace {
                    name: name.to_owned(),
                    away,
                },
            );
            if was.name.is_empty() {
                self.level_fade.snap(1.0);
            } else {
                self.level_was = Some(was);
                self.level_fade.snap(0.0);
                self.level_fade.to(1.0, tokens.crossfade);
            }
        }
        if !self.level_fade.tick(dt) && !self.level_fade.is_animating() {
            self.level_was = None;
        }
        for choice in &mut self.choices {
            choice.passed = access.allows(&choice.gate);
        }
    }

    /// This frame's geometry.
    fn place(&mut self, screen: Rect, target: f32) {
        let full = self.cfg.band_height;
        let now = self.band_h.value();
        // The screens are laid out against the full band only once it has fully grown, and
        // against the strip from the moment it starts down: in between the band cuts them.
        let laid = if (now - full).abs() <= SETTLED {
            full
        } else {
            self.cfg.strip_height
        };
        self.geometry = geometry::compute(&geometry::GeometryInput {
            screen,
            destinations: self.cfg.destinations.len(),
            target,
            rail_width: self.cfg.rail_width,
            band_full: full,
            band_now: now,
            band_laid: laid,
            panel_width: self.cfg.panel_width.max(self.panel_need),
            column_ratio: self.cfg.column_ratio,
        });
    }

    /// The shell's layout in this structure: no bars, the content is the main area, the keyboard
    /// keeps to the main area's width above the band, and the back swipe starts at the main
    /// area's edge.
    fn layout(&self, edge_px: f32, osk_height: Option<f32>) -> Layout {
        let main = self.geometry.main_laid;
        let seen = self.geometry.main;
        let edge = edge_px.min(seen.width() / 2.0).max(0.0);
        Layout {
            status: None,
            nav: None,
            content: main,
            rail: None,
            osk: osk_height.map(|h| {
                Rect::from_min_max(
                    egui::pos2(seen.min.x, (seen.max.y - h).max(seen.min.y)),
                    seen.max,
                )
            }),
            // No shade and no bottom gestures: only the main area's two sides start a swipe.
            edge_zones: [
                Rect::NOTHING,
                Rect::NOTHING,
                Rect::from_min_size(seen.min, egui::vec2(edge, seen.height())),
                Rect::from_min_max(egui::pos2(seen.max.x - edge, seen.min.y), seen.max),
            ],
            status_overlay: false,
        }
    }

    /// Where the prompt goes: its presses across the whole screen, its paint kept off the band,
    /// and the unlock prompt docked inside the main area. The lock screen (`lock`) also covers
    /// the rail where the rail stands beside the main area.
    pub(super) fn placement(&self, screen: Rect, lock: bool) -> Placement<'_> {
        let g = &self.geometry;
        let (from, lock_cover) = match g.shape {
            // Across the rail and the main area, no lower than the main area: the band stays out.
            RailShape::Side | RailShape::Column => (
                DockSide::Left,
                Rect::from_min_max(egui::pos2(g.rail.min.x, g.main.min.y), g.main.max),
            ),
            RailShape::Tabs => (DockSide::Bottom, g.main),
        };
        Placement {
            screen,
            cover: if lock { lock_cover } else { g.main },
            dock: Some(Dock {
                rect: g.panel,
                from,
                clip: g.main,
                toggle: g.level,
                title: labels::UNLOCK,
                choices: &self.choices,
                away: self.level.away,
            }),
        }
    }

    /// The index of the level the level button asks for: the lowest the session does not pass,
    /// or the highest where it passes them all.
    fn next_level(&self) -> Option<usize> {
        self.choices
            .iter()
            .position(|choice| !choice.passed)
            .or_else(|| self.choices.len().checked_sub(1))
    }

    /// Latch `alarm`. An arrival is shown at once: a fade under way is dropped.
    fn raise(&mut self, alarm: Alarm, tokens: &MotionTokens) -> Raised {
        let before = self.book.most_severe();
        let severity = alarm.severity;
        let raised = self.book.raise(alarm);
        if raised == Raised::Refused {
            return raised;
        }
        self.swap = None;
        if severity == AlarmSeverity::Critical && before < Some(AlarmSeverity::Critical) {
            // The one thing that marks an escalation: a line on the band's edge fading out.
            self.flash.snap(1.0);
            self.flash.to(0.0, tokens.band.flash);
        }
        raised
    }

    /// Take `id` out, starting the band's text fade where another alarm follows.
    fn acknowledge(&mut self, id: AlarmId, now: Instant, tokens: &MotionTokens) -> Option<Alarm> {
        let was_shown = self.shown == Some(id);
        let alarm = self.book.take(id)?;
        self.ack_guard = Some(later(now, tokens.band.ack_guard));
        if was_shown && !self.book.is_empty() && !tokens.band.swap.duration.is_zero() {
            let mut t = Animated::new(0.0);
            t.to(
                2.0,
                Tween {
                    duration: tokens.band.swap.duration.saturating_mul(2),
                    easing: Easing::Linear,
                },
            );
            self.swap = Some(TextSwap {
                old: alarm.clone(),
                t,
            });
        }
        if was_shown {
            self.shown = self.book.front(self.cfg.band_order).map(|a| a.id);
        }
        Some(alarm)
    }
}

/// What a host or a test may read of the structure.
#[derive(Debug, Clone, Copy)]
pub struct RailAlarmView<'a> {
    state: &'a RailAlarmState,
    prompt: &'a crate::access::prompt::Prompt,
    now: Instant,
}

impl<'a> RailAlarmView<'a> {
    /// Where everything was placed on the last frame.
    #[must_use]
    pub fn geometry(&self) -> &'a RailAlarmGeometry {
        &self.state.geometry
    }

    /// The unacknowledged alarms.
    #[must_use]
    pub fn alarms(&self) -> &'a AlarmBook {
        &self.state.book
    }

    /// The alarm the band shows.
    #[must_use]
    pub fn shown_alarm(&self) -> Option<&'a Alarm> {
        self.state.shown_alarm()
    }

    /// The machine status the band shows while nothing is unacknowledged.
    #[must_use]
    pub fn machine_status(&self) -> &'a MachineStatus {
        &self.state.status
    }

    /// The destination whose screen is on show.
    #[must_use]
    pub fn selected(&self) -> Option<&'a str> {
        self.state
            .selected
            .and_then(|index| self.state.cfg.destinations.get(index))
            .map(String::as_str)
    }

    /// The button of destination `id`.
    #[must_use]
    pub fn destination_rect(&self, id: &str) -> Option<Rect> {
        let index = self.state.destination(id)?;
        self.state.geometry.destinations().get(index).copied()
    }

    /// What the level button says.
    #[must_use]
    pub fn level_name(&self) -> &'a str {
        &self.state.level.name
    }

    /// Whether the acknowledge button is ignoring presses after one it took.
    #[must_use]
    pub fn ack_guarded(&self) -> bool {
        self.state.ack_guarded(self.now)
    }

    /// How far in the unlock panel is: `0` out of sight, `1` at rest.
    #[must_use]
    pub fn panel_slide(&self) -> f32 {
        self.prompt.slide()
    }

    /// The unlock panel's row for level `index`, while the panel is open.
    #[must_use]
    pub fn level_choice_rect(&self, index: usize) -> Option<Rect> {
        self.prompt.choice_rect(index)
    }
}

impl Shell {
    /// The rail-and-alarm-band structure, where the shell was built with it.
    #[must_use]
    pub fn rail_alarm(&self) -> Option<RailAlarmView<'_>> {
        self.rail_alarm.as_deref().map(|state| RailAlarmView {
            state,
            prompt: &self.prompt,
            now: self.mono,
        })
    }

    /// Whether the shade exists in this structure.
    pub(super) fn has_shade(&self) -> bool {
        self.rail_alarm.is_none()
    }

    /// The first step of a frame in this structure: advance its tweens and place it.
    pub(super) fn rail_tick(&mut self, ctx: &egui::Context, screen: Rect, now: Instant, dt: f32) {
        let Some(state) = self.rail_alarm.as_deref_mut() else {
            return;
        };
        let tokens = self.theme.motion;
        let down = ctx.input(|i| {
            i.pointer
                .any_down()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        let g = state.geometry;
        // The frame a press is let go on still counts: its click is decided on that frame,
        // against what was under the finger.
        let lifted = ctx.input(|i| i.pointer.any_released());
        let on_band = down.is_some_and(|at| g.band_full.contains(at));
        let on_content =
            down.is_some_and(|at| g.main_laid.contains(at) || g.band_full.contains(at));
        state.band_pressed = on_band || (lifted && state.band_pressed);
        state.held = on_content || (lifted && state.held);
        state.tick_band(now, dt, &tokens);
        state.tick_rail(dt, &tokens, (&self.access, &self.strings), &self.workspace);
        // The level row is one row: the panel is as wide as its labels need, whole.
        state.panel_need = crate::access::prompt::choice_row_need(
            ctx,
            &self.theme,
            state
                .choices
                .iter()
                .map(|choice| self.strings.get(&choice.label)),
        );
        state.place(screen, self.theme.metrics.touch_target);
        self.workspace.set_view_clip(Some(state.geometry.main));
    }

    /// The layout in this structure, or `None` in the default one.
    pub(super) fn rail_layout(&self) -> Option<Layout> {
        let state = self.rail_alarm.as_deref()?;
        let inset = self.osk.inset_bottom();
        Some(state.layout(self.theme.metrics.edge_px, (inset > 0.5).then_some(inset)))
    }

    /// The height the keyboard has to fit in.
    pub(super) fn rail_keyboard_room(&self) -> Option<f32> {
        self.rail_alarm
            .as_deref()
            .map(|state| state.geometry.main.height())
    }

    pub(super) fn rail_is_animating(&self) -> bool {
        self.rail_alarm
            .as_deref()
            .is_some_and(RailAlarmState::is_animating)
    }

    pub(super) fn rail_deadline(&self) -> Option<Instant> {
        self.rail_alarm
            .as_deref()
            .and_then(RailAlarmState::next_deadline)
    }

    /// Home is a destination here: where nothing is on show, open it — through the same launch
    /// path as a press on its button, so its gate decides.
    pub(super) fn rail_ensure_home(&mut self, app: &mut AppRef<'_>) {
        let Some(state) = self.rail_alarm.as_deref() else {
            return;
        };
        if !self.workspace.is_home() || self.workspace.is_animating() || self.prompt.is_open() {
            return;
        }
        let Some(home) = state.cfg.home_id().map(str::to_owned) else {
            return;
        };
        let Some(gate) = self
            .registry
            .screen(&home)
            .map(crate::screen::ScreenDecl::gate_name)
        else {
            return;
        };
        if !self.access.allows(&gate) {
            // A gated home is not asked for on every frame: the rail's button asks.
            if let Some(state) = self.rail_alarm.as_deref_mut() {
                if !std::mem::replace(&mut state.home_refused, true) {
                    log::warn!("[rail_alarm] home `{home}` is behind a gate the session at start does not pass");
                }
            }
            return;
        }
        self.launch_in(LaunchAction::open(home), app);
        // Nothing to come from: it is simply there.
        self.workspace.settle_transitions();
    }

    /// Home, in this structure: the home destination.
    pub(super) fn rail_home(&mut self) -> bool {
        let Some(home) = self
            .rail_alarm
            .as_deref()
            .and_then(|state| state.cfg.home_id().map(str::to_owned))
        else {
            return self.rail_alarm.is_some();
        };
        self.launch_in(LaunchAction::open(home), &mut None);
        true
    }

    /// Open `id` as a destination: replace the task on show with its own, swapping vertically.
    /// `false` where `id` is not a destination (or the structure is the default one) — the
    /// caller opens it as any screen. The caller has already checked the screen's gate.
    pub(super) fn rail_open(&mut self, id: &str) -> bool {
        let Some(state) = self.rail_alarm.as_deref() else {
            return false;
        };
        let Some(index) = state.destination(id) else {
            return false;
        };
        let tokens = self.theme.motion;
        let current = self
            .workspace
            .active_task()
            .filter(|_| !self.workspace.is_home())
            .and_then(Task::root_id)
            .map(str::to_owned);
        if current.as_deref() == Some(id) {
            // Already there: back to its root.
            let cleared: Vec<_> = self
                .workspace
                .active_task()
                .map(|task| {
                    task.iter()
                        .skip(1)
                        .map(|i| (i.decl_id().to_owned(), i.id()))
                        .collect()
                })
                .unwrap_or_default();
            if self.workspace.clear_top_to(id) {
                for (id, instance) in cleared {
                    self.events.push(ShellEvent::ScreenClosed { id, instance });
                }
            }
            return true;
        }
        // A destination lower on the rail moves the content up.
        let from = current.as_deref().and_then(|id| state.destination(id));
        let dir = match from {
            Some(from) if index < from => -1.0,
            _ => 1.0,
        };
        let mut opened = None;
        let target = if let Some(task) = self.workspace.task_rooted_at(id) {
            SwapTarget::Task(task)
        } else {
            let instance_id = self.workspace.alloc_id();
            let Some(decl) = self.registry.screen_mut(id) else {
                return true;
            };
            let screen = decl.spawn();
            opened = Some(instance_id);
            SwapTarget::New(Box::new(Instance::new(instance_id, decl, screen)))
        };
        for (id, instance) in self.workspace.swap_to(target, dir, &tokens) {
            self.events.push(ShellEvent::ScreenClosed { id, instance });
        }
        if let Some(instance) = opened {
            self.events.push(ShellEvent::ScreenOpened {
                id: id.to_owned(),
                instance,
            });
        }
        true
    }

    /// Whether back has nothing to do: a destination's root is where this structure rests.
    pub(super) fn rail_back_ends_here(&self) -> bool {
        self.rail_alarm.is_some()
            && self
                .workspace
                .active_task()
                .is_none_or(|task| task.len() <= 1)
    }

    /// Carry out what the rail or the band asked for this frame.
    pub(super) fn rail_dispatch(&mut self, app: &mut AppRef<'_>) {
        let Some(action) = self
            .rail_alarm
            .as_deref_mut()
            .and_then(|state| state.action.take())
        else {
            return;
        };
        // What was drawn was drawn before this frame's commands could change the session; a
        // press is decided against the session as it is now, behind no prompt.
        if self.prompt.is_open() {
            return;
        }
        match action {
            RailAction::Open(id) => self.launch_in(LaunchAction::open(id), app),
            RailAction::BandBody => {
                let alarms = self
                    .rail_alarm
                    .as_deref()
                    .and_then(|state| state.alarms_id().map(str::to_owned));
                if let Some(id) = alarms {
                    self.launch_in(LaunchAction::open(id), app);
                }
            }
            RailAction::Ack(id) => self.acknowledge_alarm_in(id, AckSource::Band, app),
            RailAction::Level => self.rail_level_pressed(app),
        }
    }

    /// The level button: ask the existing unlock path for the next level up.
    fn rail_level_pressed(&mut self, app: &mut AppRef<'_>) {
        self.sync_session(app);
        if self.faulted {
            return;
        }
        self.observe_subject_change(app);
        let Some(state) = self.rail_alarm.as_deref() else {
            return;
        };
        let gate = state
            .next_level()
            .and_then(|index| state.choices.get(index))
            .map_or(RAIL_LEVEL_GATE, |choice| choice.gate.clone());
        self.request_unlock(gate, None);
    }

    /// A level chosen in the unlock panel: ask the existing unlock path for it. A level the
    /// session already passes asks for nothing.
    pub(super) fn rail_choose_level(&mut self, index: usize, app: &mut AppRef<'_>) {
        self.sync_session(app);
        if self.faulted {
            return;
        }
        self.observe_subject_change(app);
        let Some(gate) = self
            .rail_alarm
            .as_deref()
            .and_then(|state| state.choices.get(index))
            .map(|choice| choice.gate.clone())
        else {
            return;
        };
        if self.access.allows(&gate) {
            return;
        }
        self.request_unlock(gate, None);
    }

    /// Latch an alarm (`ShellHandle::raise_alarm`).
    pub(super) fn raise_alarm(&mut self, mut alarm: Alarm) {
        let tokens = self.theme.motion;
        let Some(state) = self.rail_alarm.as_deref_mut() else {
            log::warn!(
                "raise_alarm: alarm {} dropped - the shell was not built with [shell] structure = \"rail_alarm\"",
                alarm.id.0
            );
            return;
        };
        if alarm.raised.is_none() {
            alarm.raised = Some(self.services.clock.now());
        }
        let id = alarm.id;
        match state.raise(alarm, &tokens) {
            Raised::New => self.events.push(ShellEvent::AlarmRaised { id }),
            Raised::Updated { .. } => {}
            Raised::Refused => {
                log::warn!(
                    "raise_alarm: alarm {} refused - [rail_alarm] max_alarms are already unacknowledged",
                    id.0
                );
                self.events.push(ShellEvent::AlarmRefused { id });
            }
        }
    }

    /// Set the band's status line (`ShellHandle::set_machine_status`).
    pub(super) fn set_machine_status(&mut self, status: MachineStatus) {
        if let Some(state) = self.rail_alarm.as_deref_mut() {
            state.status = status;
        }
    }

    /// Remember a destination's badge.
    pub(super) fn rail_set_badge(&mut self, id: &str, badge: Option<&Badge>) {
        let Some(state) = self.rail_alarm.as_deref_mut() else {
            return;
        };
        if state.destination(id).is_none() {
            return;
        }
        state.badges.retain(|(held, _)| held != id);
        if let Some(badge) = badge {
            state.badges.push((id.to_owned(), badge.clone()));
        }
    }

    /// **The one way an alarm leaves the book.**
    ///
    /// The session is brought up to date first, then `[rail_alarm] ack_gate` is asked of it as
    /// it stands now — never of what it was when the button was drawn or the command was
    /// posted. A refusal leaves the alarm latched and reports
    /// [`ShellEvent::AlarmAckDenied`]; from the band it also asks for the unlock, with nothing
    /// to carry out afterwards.
    pub(super) fn acknowledge_alarm_in(
        &mut self,
        id: AlarmId,
        source: AckSource,
        app: &mut AppRef<'_>,
    ) {
        self.sync_session(app);
        if self.faulted {
            return;
        }
        self.observe_subject_change(app);
        let now = self.mono;
        let tokens = self.theme.motion;
        let Some(state) = self.rail_alarm.as_deref_mut() else {
            return;
        };
        if state.book.get(id).is_none() {
            // Acknowledged already, or never raised: nothing to decide.
            return;
        }
        if source == AckSource::Band && state.ack_guarded(now) {
            return;
        }
        if let Some(gate) = state.ack_gate.clone() {
            if !self.access.allows(&gate) {
                self.events.push(ShellEvent::AlarmAckDenied {
                    id,
                    gate: gate.clone(),
                });
                if source == AckSource::Band {
                    self.request_unlock(gate, None);
                }
                return;
            }
        }
        if state.acknowledge(id, now, &tokens).is_some() {
            self.events.push(ShellEvent::AlarmAcknowledged { id });
        }
    }
}
