//! A production machine's panel in the **rail-and-alarm-band** structure
//! (`[shell] structure = "rail_alarm"`): `cargo run -p fairing --example machine_panel`.
//!
//! Three regions, two of them fixed:
//!
//! * the **rail** — Home, Trends, Recipes, Alarms, Service, and the level button under them;
//! * the **alarm band** — the most recent unacknowledged alarm with its ACK button, or one line
//!   of machine status when there is none;
//! * the **main area** — the only part that changes.
//!
//! The machine here is a simulation (`Machine`): six process values, a trend, a recipe list and
//! an alarm log. A controller would be read where `Machine::values` is. Two things are worth
//! copying:
//!
//! * alarms are **posted** to the shell (`ShellHandle::raise_alarm`) and the host hears back
//!   through `ShellEvent::AlarmAcknowledged` — the shell holds the latch and decides who may
//!   acknowledge (`[rail_alarm] ack_gate`), the host tells the controller;
//! * nothing on the rail or the band is the host's code: destinations are registered screens,
//!   the level button is the shell's own unlock prompt, docked.
//!
//! PINs: operator `1234`, maintainer `9876`. `--size=WxH` picks the panel; a 480 × 800 panel
//! gets the tab row, a 1920 × 480 one the alarm column. `--tour <dir>` runs the scripted
//! tour (`--record` writes the motion frames, `--scene=still` one picture of the shape).

mod common;

use common::{Act, Expect, Spot};
use fairing::alarm::{Alarm, AlarmId, AlarmSeverity, MachineStatus, StatusTone};
use fairing::config::{RailLevelConfig, ShellStructure};
use fairing::runner::{self, Options};
use fairing::services::mock::MockClock;
use fairing::services::{Services, WallTime};
use fairing::widgets::ListRow;
use fairing::{icon, screen, ColorRole, Cx, Shell, ShellConfig, ShellEvent};

const RECIPES: [(&str, &str); 6] = [
    ("A-12 Housing, aluminium", "Cycle 42 s · 12 000 rpm"),
    ("A-14 Housing, steel", "Cycle 61 s · 8 500 rpm"),
    ("B-03 Bracket", "Cycle 18 s · 14 000 rpm"),
    ("B-07 Bracket, long", "Cycle 24 s · 14 000 rpm"),
    ("C-21 Cover plate", "Cycle 33 s · 10 000 rpm"),
    ("D-02 Test coupon", "Cycle 9 s · 6 000 rpm"),
];

/// One line of the alarm log.
struct Logged {
    id: AlarmId,
    severity: AlarmSeverity,
    text: &'static str,
    at: &'static str,
    acknowledged: bool,
}

/// The machine, as the panel knows it.
struct Machine {
    /// The recipe loaded.
    recipe: usize,
    /// The recipe whose detail is open.
    viewing: usize,
    log: Vec<Logged>,
    /// The simulation's clock, in seconds (the input clock, so a tour is the same every run).
    t: f64,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            recipe: 0,
            viewing: 0,
            log: vec![
                Logged {
                    id: AlarmId(90),
                    severity: AlarmSeverity::Warning,
                    text: "Tool 4 wear limit near",
                    at: "13:58:02",
                    acknowledged: true,
                },
                Logged {
                    id: AlarmId(89),
                    severity: AlarmSeverity::Critical,
                    text: "Door interlock open",
                    at: "11:20:47",
                    acknowledged: true,
                },
            ],
            t: 0.0,
        }
    }
}

/// A process value: its name, its unit, and its reading at `t`.
struct Value {
    name: &'static str,
    unit: &'static str,
    reading: f64,
    /// Outside its band.
    high: bool,
}

impl Machine {
    /// The six values on the overview. A controller's tags would be read here.
    fn values(&self) -> [Value; 6] {
        // Whole seconds, so the readings step once a second rather than shimmer.
        let t = self.t.floor();
        let wave = |period: f64, phase: f64| ((t / period + phase) * std::f64::consts::TAU).sin();
        let coolant = 41.5 + 2.4 * wave(37.0, 0.1);
        let hot = self.unacknowledged(AlarmId(101));
        let low = self.unacknowledged(AlarmId(102));
        [
            Value {
                name: "Spindle speed",
                unit: "rpm",
                reading: 12_000.0 + 60.0 * wave(11.0, 0.0),
                high: false,
            },
            Value {
                name: "Feed rate",
                unit: "mm/min",
                reading: 840.0 + 12.0 * wave(17.0, 0.3),
                high: false,
            },
            Value {
                name: "Coolant temp",
                unit: "°C",
                reading: if hot { 58.2 } else { coolant },
                high: hot,
            },
            Value {
                name: "Hydraulic pressure",
                unit: "bar",
                reading: if low {
                    71.0
                } else {
                    118.0 + 1.5 * wave(23.0, 0.6)
                },
                high: low,
            },
            Value {
                name: "Spindle load",
                unit: "%",
                reading: 63.0 + 6.0 * wave(9.0, 0.2),
                high: false,
            },
            Value {
                name: "Parts today",
                unit: "pcs",
                reading: 412.0 + (t / 42.0).floor(),
                high: false,
            },
        ]
    }

    fn unacknowledged(&self, id: AlarmId) -> bool {
        self.log.iter().any(|l| l.id == id && !l.acknowledged)
    }

    /// The spindle load over the last `n` samples ending at `t`.
    fn trend(&self, n: usize, period: f64, phase: f64) -> Vec<f32> {
        (0..n)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let at = self.t.floor() - (n - 1 - i) as f64;
                let v = 0.5
                    + 0.28 * ((at / period + phase) * std::f64::consts::TAU).sin()
                    + 0.12 * ((at / (period * 0.31) + phase) * std::f64::consts::TAU).sin();
                #[allow(clippy::cast_possible_truncation)]
                let v = v as f32;
                v
            })
            .collect()
    }

    /// The shell said something: keep the log in step, and here a controller would be told.
    fn on_event(&mut self, event: &ShellEvent) {
        if let ShellEvent::AlarmAcknowledged { id } = event {
            for line in self.log.iter_mut().filter(|l| l.id == *id) {
                line.acknowledged = true;
            }
        }
    }

    /// The controller raised an alarm: log it and post it to the band.
    fn raise(&mut self, shell: &Shell, alarm: &Alarm, text: &'static str, at: &'static str) {
        self.log.insert(
            0,
            Logged {
                id: alarm.id,
                severity: alarm.severity,
                text,
                at,
                acknowledged: false,
            },
        );
        shell.handle().raise_alarm(alarm.clone());
    }
}

/// A time of day on the panel's (fixed) date.
fn clock(h: u64, m: u64, s: u64) -> WallTime {
    WallTime {
        utc_secs: 20_800 * 86_400 + h * 3600 + m * 60 + s,
        offset_min: 0,
    }
}

const COOLANT: &str = "Coolant temperature high";
const HYDRAULIC: &str = "Hydraulic pressure low";

fn coolant_alarm() -> Alarm {
    Alarm::warning(101, COOLANT).raised_at(clock(14, 2, 11))
}

fn hydraulic_alarm() -> Alarm {
    Alarm::critical(102, HYDRAULIC).raised_at(clock(14, 3, 27))
}

fn status_line() -> MachineStatus {
    MachineStatus::new(
        "RUNNING",
        "A-12 Housing, aluminium · 412 parts",
        StatusTone::Good,
    )
}

fn config() -> ShellConfig {
    let mut config = ShellConfig::default();
    config.shell.structure = ShellStructure::RailAlarm;
    "dark".clone_into(&mut config.shell.theme);
    config.rail_alarm.destinations = ["home", "trends", "recipes", "alarms", "service"]
        .map(str::to_owned)
        .to_vec();
    "alarms".clone_into(&mut config.rail_alarm.alarms);
    // Acknowledging takes an operator: a panel nobody is signed in at cannot silence an alarm.
    "alarm.ack".clone_into(&mut config.rail_alarm.ack_gate);
    config.rail_alarm.levels = vec![
        RailLevelConfig::new("Viewer", "level.viewer"),
        RailLevelConfig::new("Operator", "level.operator"),
        RailLevelConfig::new("Maintainer", "level.maintainer"),
    ];
    "prompt".clone_into(&mut config.access.mode);
    config.access.levels = ["viewer", "operator", "maintainer"]
        .map(str::to_owned)
        .to_vec();
    config.access.default_gate = Some("viewer".to_owned());
    for (gate, level) in [
        ("alarm.ack", "operator"),
        ("level.viewer", "viewer"),
        ("level.operator", "operator"),
        ("level.maintainer", "maintainer"),
        ("recipe.load", "operator"),
        ("service", "maintainer"),
    ] {
        config
            .access
            .gates
            .insert(gate.to_owned(), level.to_owned());
    }
    config.access.pin_table.pins = [("operator", "1234"), ("maintainer", "9876")]
        .iter()
        .map(|(level, pin)| ((*level).to_owned(), (*pin).to_owned()))
        .collect();
    config
}

fn build(ctx: &egui::Context) -> fairing::Result<(Shell, Machine)> {
    let services = Services::builder()
        .clock(MockClock::fixed(clock(14, 5, 0)))
        .build();
    let mut shell = Shell::builder(config())
        .services(services)
        .fonts(common::korean_fonts())
        .build(ctx)?;
    shell.add(
        screen("home", home)
            .title("Home")
            .icon(icon::HOME)
            .gate("viewer"),
    );
    shell.add(
        screen("trends", trends)
            .title("Trends")
            .icon(icon::CHART)
            .gate("viewer"),
    );
    shell.add(
        screen("recipes", recipes)
            .title("Recipes")
            .icon(icon::FOLDER)
            .gate("viewer"),
    );
    shell.add(
        screen("alarms", alarms)
            .title("Alarms")
            .icon(icon::BELL)
            .gate("viewer"),
    );
    shell.add(
        screen("service", service)
            .title("Service")
            .icon(icon::WRENCH)
            .gate("service"),
    );
    // Not a destination: Recipes pushes it, and the shell gives it the back control.
    shell.add(screen("recipe", recipe).title("Recipe").gate("viewer"));
    shell.handle().set_machine_status(status_line());
    Ok((shell, Machine::default()))
}

// ---------------------------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------------------------

const PAD: f32 = 16.0;

fn card(ui: &egui::Ui, cx: &Cx<'_>, rect: egui::Rect) {
    ui.painter()
        .rect_filled(rect, 8.0, cx.theme.color(ColorRole::Surface));
    let edge = egui::Stroke::new(1.0, cx.theme.color(ColorRole::Outline));
    ui.painter()
        .rect_stroke(rect, 8.0, edge, egui::StrokeKind::Inside);
}

fn text(
    ui: &egui::Ui,
    at: egui::Pos2,
    anchor: egui::Align2,
    what: impl ToString,
    font: egui::FontId,
    color: egui::Color32,
) -> egui::Rect {
    ui.painter().text(at, anchor, what, font, color)
}

/// Keep the simulation's clock and wake once a second, so the readings step without the
/// panel repainting in between.
fn keep_time(ui: &egui::Ui, cx: &mut Cx<'_>) {
    let now = ui.input(|i| i.time);
    if let Some(machine) = cx.app_mut::<Machine>() {
        machine.t = now;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(1.0 - now.fract()));
}

fn format_reading(value: &Value) -> String {
    if value.reading.abs() >= 1000.0 {
        #[allow(clippy::cast_possible_truncation)]
        let whole = value.reading.round() as i64;
        format!("{} {:03}", whole / 1000, whole % 1000)
    } else if value.unit == "pcs" || value.unit == "mm/min" {
        format!("{:.0}", value.reading)
    } else {
        format!("{:.1}", value.reading)
    }
}

/// A polyline of `samples` (0..1) inside `rect`.
fn plot(ui: &egui::Ui, rect: egui::Rect, samples: &[f32], color: egui::Color32, width: f32) {
    if samples.len() < 2 {
        return;
    }
    #[allow(clippy::cast_precision_loss)]
    let step = rect.width() / (samples.len() - 1) as f32;
    let points: Vec<egui::Pos2> = samples
        .iter()
        .enumerate()
        .map(|(i, v)| {
            #[allow(clippy::cast_precision_loss)]
            let x = rect.min.x + step * i as f32;
            egui::pos2(x, rect.max.y - rect.height() * v.clamp(0.0, 1.0))
        })
        .collect();
    ui.painter()
        .with_clip_rect(rect.expand(2.0))
        .add(egui::Shape::line(points, egui::Stroke::new(width, color)));
}

fn grid(ui: &egui::Ui, cx: &Cx<'_>, rect: egui::Rect, rows: usize) {
    let line = egui::Stroke::new(1.0, cx.theme.color(ColorRole::Outline));
    for i in 0..=rows {
        #[allow(clippy::cast_precision_loss)]
        let y = rect.min.y + rect.height() * i as f32 / rows as f32;
        ui.painter().hline(rect.x_range(), y, line);
    }
}

/// The live overview: the machine's state, six values, the load's trend.
fn home(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    keep_time(ui, cx);
    let area = ui.max_rect().shrink(PAD);
    let theme = cx.theme;
    let (values, trend, recipe) = cx.app::<Machine>().map_or_else(
        || (Machine::default().values(), Vec::new(), recipe_at(0).0),
        |m| (m.values(), m.trend(90, 53.0, 0.0), recipe_at(m.recipe).0),
    );
    let small = egui::FontId::proportional(theme.metrics.type_scale.small);
    let muted = theme.color(ColorRole::Muted);
    let narrow = area.width() < 520.0;

    // The state, across the top.
    let state_h = 84.0_f32.min(area.height() * 0.2);
    let state = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), state_h));
    home_state(ui, cx, state, recipe, narrow);

    // The six values.
    let gap = 12.0;
    let below = state.max.y + gap;
    let trend_h = (area.height() * 0.26).clamp(72.0, 150.0);
    let tiles_h = (area.max.y - below - trend_h - gap).max(120.0);
    let tiles = egui::Rect::from_min_size(
        egui::pos2(area.min.x, below),
        egui::vec2(area.width(), tiles_h),
    );
    home_values(ui, cx, tiles, &values, if narrow { 2 } else { 3 });

    // The trend.
    let chart = egui::Rect::from_min_max(egui::pos2(area.min.x, area.max.y - trend_h), area.max);
    if chart.height() > 40.0 {
        card(ui, cx, chart);
        text(
            ui,
            chart.min + egui::vec2(14.0, 10.0),
            egui::Align2::LEFT_TOP,
            "Spindle load · last 90 s",
            small,
            muted,
        );
        let inner = egui::Rect::from_min_max(
            chart.min + egui::vec2(14.0, 34.0),
            chart.max - egui::vec2(14.0, 12.0),
        );
        grid(ui, cx, inner, 2);
        plot(ui, inner, &trend, theme.color(ColorRole::Primary), 2.0);
    }
    let _ = ui.allocate_rect(area, egui::Sense::hover());
}

/// The recipe at `index`, or the last one past the end.
fn recipe_at(index: usize) -> (&'static str, &'static str) {
    RECIPES
        .get(index)
        .or(RECIPES.last())
        .copied()
        .unwrap_or_default()
}

/// The overview's top card: the machine's state, the recipe, the batch.
fn home_state(ui: &egui::Ui, cx: &mut Cx<'_>, state: egui::Rect, recipe: &str, narrow: bool) {
    let theme = cx.theme;
    let small = egui::FontId::proportional(theme.metrics.type_scale.small);
    let muted = theme.color(ColorRole::Muted);
    let ink = theme.color(ColorRole::OnSurface);
    card(ui, cx, state);
    let lamp = egui::pos2(state.min.x + 28.0, state.center().y);
    ui.painter()
        .circle_filled(lamp, 9.0, theme.color(ColorRole::Success));
    text(
        ui,
        egui::pos2(lamp.x + 24.0, state.center().y - 12.0),
        egui::Align2::LEFT_CENTER,
        "RUNNING",
        theme.strong(theme.metrics.type_scale.heading + 6.0),
        ink,
    );
    text(
        ui,
        egui::pos2(lamp.x + 24.0, state.center().y + 18.0),
        egui::Align2::LEFT_CENTER,
        recipe,
        small.clone(),
        muted,
    );
    if !narrow {
        // The batch, at the trailing end.
        let bar = egui::Rect::from_min_size(
            egui::pos2(state.max.x - 260.0, state.center().y + 6.0),
            egui::vec2(236.0, 10.0),
        );
        ui.painter()
            .rect_filled(bar, 5.0, theme.color(ColorRole::SurfaceVariant));
        let done = egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * 0.69, bar.height()));
        ui.painter()
            .rect_filled(done, 5.0, theme.color(ColorRole::Primary));
        text(
            ui,
            bar.left_top() - egui::vec2(0.0, 10.0),
            egui::Align2::LEFT_BOTTOM,
            "Batch 412 / 600",
            small.clone(),
            muted,
        );
        text(
            ui,
            bar.right_top() - egui::vec2(0.0, 10.0),
            egui::Align2::RIGHT_BOTTOM,
            "69 %",
            small.clone(),
            ink,
        );
    }
}

/// The overview's six values, `columns` across in `area`.
fn home_values(ui: &egui::Ui, cx: &mut Cx<'_>, area: egui::Rect, values: &[Value], columns: usize) {
    let theme = cx.theme;
    let small = egui::FontId::proportional(theme.metrics.type_scale.small);
    let muted = theme.color(ColorRole::Muted);
    let ink = theme.color(ColorRole::OnSurface);
    let rows = values.len().div_ceil(columns);
    let gap = 12.0;
    let (below, tiles_h) = (area.min.y, area.height());
    #[allow(clippy::cast_precision_loss)]
    let (cell_w, cell_h) = (
        (area.width() - gap * (columns as f32 - 1.0)) / columns as f32,
        (tiles_h - gap * (rows as f32 - 1.0)) / rows as f32,
    );
    for (i, value) in values.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let (col, row) = ((i % columns) as f32, (i / columns) as f32);
        let rect = egui::Rect::from_min_size(
            egui::pos2(
                area.min.x + col * (cell_w + gap),
                below + row * (cell_h + gap),
            ),
            egui::vec2(cell_w, cell_h),
        );
        card(ui, cx, rect);
        let color = if value.high {
            theme.color(ColorRole::Danger)
        } else {
            ink
        };
        text(
            ui,
            rect.min + egui::vec2(14.0, 12.0),
            egui::Align2::LEFT_TOP,
            value.name,
            small.clone(),
            muted,
        );
        let number = text(
            ui,
            egui::pos2(rect.min.x + 14.0, rect.max.y - 12.0),
            egui::Align2::LEFT_BOTTOM,
            format_reading(value),
            theme.strong((cell_h * 0.36).clamp(20.0, 34.0)),
            color,
        );
        text(
            ui,
            egui::pos2(number.max.x + 6.0, rect.max.y - 16.0),
            egui::Align2::LEFT_BOTTOM,
            value.unit,
            small.clone(),
            muted,
        );
        if value.high {
            // Not by its colour alone: an out-of-band value carries a mark too.
            let at = egui::Rect::from_center_size(
                rect.right_top() + egui::vec2(-22.0, 22.0),
                egui::Vec2::splat(18.0),
            );
            let style = fairing::icons::IconStyle::sized(18.0)
                .color(fairing::icons::IconColor::Role(ColorRole::Danger));
            cx.icons.paint(
                ui.painter(),
                at,
                &icon::WARNING,
                &style,
                theme,
                cx.security(),
            );
        }
    }
}

/// The trends: two series over ten minutes.
fn trends(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    keep_time(ui, cx);
    let area = ui.max_rect().shrink(PAD);
    let theme = cx.theme;
    let (load, coolant) = cx
        .app::<Machine>()
        .map(|m| (m.trend(240, 97.0, 0.0), m.trend(240, 211.0, 0.4)))
        .unwrap_or_default();
    let small = egui::FontId::proportional(theme.metrics.type_scale.small);
    let muted = theme.color(ColorRole::Muted);
    text(
        ui,
        area.min,
        egui::Align2::LEFT_TOP,
        "Trends",
        theme.strong(theme.metrics.type_scale.heading),
        theme.color(ColorRole::OnSurface),
    );
    text(
        ui,
        area.right_top() + egui::vec2(0.0, 6.0),
        egui::Align2::RIGHT_TOP,
        "Last 4 min · 1 s samples",
        small.clone(),
        muted,
    );
    let chart = egui::Rect::from_min_max(
        area.min + egui::vec2(0.0, 44.0),
        area.max - egui::vec2(0.0, 36.0),
    );
    card(ui, cx, chart);
    let inner = chart.shrink2(egui::vec2(44.0, 18.0));
    grid(ui, cx, inner, 4);
    for (i, label) in ["100", "75", "50", "25", "0"].iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y = inner.min.y + inner.height() * i as f32 / 4.0;
        text(
            ui,
            egui::pos2(inner.min.x - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            label,
            small.clone(),
            muted,
        );
    }
    plot(ui, inner, &coolant, theme.color(ColorRole::Warning), 2.0);
    plot(ui, inner, &load, theme.color(ColorRole::Primary), 2.5);
    // The legend: each series by its name beside its line, not by its colour alone.
    let mut x = area.min.x;
    for (name, role) in [
        ("Spindle load %", ColorRole::Primary),
        ("Coolant temp °C (scaled)", ColorRole::Warning),
    ] {
        let y = area.max.y - 12.0;
        ui.painter()
            .hline(x..=x + 22.0, y, egui::Stroke::new(3.0, theme.color(role)));
        let drawn = text(
            ui,
            egui::pos2(x + 30.0, y),
            egui::Align2::LEFT_CENTER,
            name,
            small.clone(),
            theme.color(ColorRole::OnSurface),
        );
        x = drawn.max.x + 28.0;
    }
    let _ = ui.allocate_rect(area, egui::Sense::hover());
}

/// The recipes: a list; a row opens its detail over this destination.
fn recipes(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let loaded = cx.app::<Machine>().map_or(0, |m| m.recipe);
    ui.add_space(PAD);
    let mut open = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (i, (name, detail)) in RECIPES.iter().enumerate() {
            let row = fairing::widgets::show(
                ListRow::new(*name)
                    .subtitle(*detail)
                    .icon(icon::FOLDER)
                    .trailing(if i == loaded { "Loaded" } else { "" }),
                ui,
                &mut cx.widgets(),
            );
            if row.clicked() {
                open = Some(i);
            }
        }
    });
    if let Some(i) = open {
        if let Some(machine) = cx.app_mut::<Machine>() {
            machine.viewing = i;
        }
        cx.open("recipe");
    }
}

/// One recipe. Loading it is the operator's (`recipe.load`).
fn recipe(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    let (viewing, loaded) = cx
        .app::<Machine>()
        .map_or((0, 0), |m| (m.viewing, m.recipe));
    let (name, detail) = recipe_at(viewing);
    ui.add_space(PAD);
    let _ = fairing::widgets::show(
        ListRow::new(name)
            .subtitle(detail)
            .icon(icon::FOLDER)
            .chevron(false),
        ui,
        &mut cx.widgets(),
    );
    for (key, value) in [
        ("Spindle", "12 000 rpm"),
        ("Feed", "840 mm/min"),
        ("Coolant", "Flood, 40 °C"),
        ("Tool set", "T1 T4 T7"),
    ] {
        let _ = fairing::widgets::show(
            ListRow::new(key).trailing(value).chevron(false),
            ui,
            &mut cx.widgets(),
        );
    }
    ui.add_space(PAD);
    let may = cx.allows("recipe.load");
    let label = if viewing == loaded {
        "Loaded"
    } else if may {
        "Load this recipe"
    } else {
        "Load this recipe (operator)"
    };
    let pressed = ui
        .add_enabled_ui(viewing != loaded, |ui| {
            fairing::widgets::show(
                fairing::widgets::BigButton::new(label),
                ui,
                &mut cx.widgets(),
            )
            .clicked()
        })
        .inner;
    if pressed {
        if may {
            if let Some(machine) = cx.app_mut::<Machine>() {
                machine.recipe = viewing;
            }
        } else {
            // The shell's own prompt, docked beside the rail: nothing of the host's.
            cx.shell.request_unlock("recipe.load", None);
        }
    }
}

/// The alarm log: what is unacknowledged first, then what was.
fn alarms(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    ui.add_space(PAD);
    let lines: Vec<(AlarmSeverity, &'static str, &'static str, bool)> = cx
        .app::<Machine>()
        .map(|m| {
            m.log
                .iter()
                .map(|l| (l.severity, l.text, l.at, l.acknowledged))
                .collect()
        })
        .unwrap_or_default();
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (severity, what, at, acknowledged) in lines {
            let (mark, role, word) = if severity == AlarmSeverity::Critical {
                (icon::ERROR, ColorRole::Danger, "Critical")
            } else {
                (icon::WARNING, ColorRole::Warning, "Warning")
            };
            let _ = fairing::widgets::show(
                ListRow::new(what)
                    .subtitle(format!("{word} · {at}"))
                    .icon(mark)
                    .icon_color(if acknowledged { ColorRole::Muted } else { role })
                    .trailing(if acknowledged {
                        "Acknowledged"
                    } else {
                        "Unacknowledged"
                    })
                    .strong(!acknowledged)
                    .chevron(false),
                ui,
                &mut cx.widgets(),
            );
        }
    });
}

/// Service: the maintainer's, by the `service` gate on the destination itself.
fn service(ui: &mut egui::Ui, cx: &mut Cx<'_>) {
    ui.add_space(PAD);
    for (key, value) in [
        ("Spindle hours", "1 284 h"),
        ("Next lubrication", "in 16 h"),
        ("Axis calibration", "2026-11-30"),
        ("Controller firmware", "4.2.1"),
    ] {
        let _ = fairing::widgets::show(
            ListRow::new(key)
                .trailing(value)
                .icon(icon::WRENCH)
                .chevron(false),
            ui,
            &mut cx.widgets(),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The tour
// ---------------------------------------------------------------------------------------------

fn raise_coolant(shell: &mut Shell) {
    shell.handle().raise_alarm(coolant_alarm());
}

fn raise_hydraulic(shell: &mut Shell) {
    shell.handle().raise_alarm(hydraulic_alarm());
}

/// In a tour the driver polls the shell: the log hears of what was raised and acknowledged here.
fn tour_event(event: &ShellEvent, state: &mut dyn std::any::Any) {
    let Some(machine) = state.downcast_mut::<Machine>() else {
        return;
    };
    match event {
        ShellEvent::AlarmRaised { id } => {
            let (severity, text, at) = if *id == AlarmId(102) {
                (AlarmSeverity::Critical, HYDRAULIC, "14:03:27")
            } else {
                (AlarmSeverity::Warning, COOLANT, "14:02:11")
            };
            machine.log.insert(
                0,
                Logged {
                    id: *id,
                    severity,
                    text,
                    at,
                    acknowledged: false,
                },
            );
        }
        other => machine.on_event(other),
    }
}

/// The reference panel: the three motions, recorded, with stills between.
const TOUR: &[Act] = &[
    Act::Settle,
    Act::Wait(12),
    Act::Settle,
    Act::Expect(Expect::Screen("home")),
    Act::Expect(Expect::Text("RUNNING")),
    Act::Shot("01-home.png"),
    // (a) HOME → TRENDS: the main area swaps, the rail and the band stay.
    Act::Record("a-home-to-trends"),
    Act::Wait(20),
    Act::Tap(Spot::Text("Trends")),
    Act::Settle,
    Act::Wait(30),
    Act::Tap(Spot::Text("Home")),
    Act::Settle,
    Act::Wait(30),
    Act::Tap(Spot::Text("Trends")),
    Act::Settle,
    Act::Wait(20),
    Act::RecordEnd,
    Act::Expect(Expect::Screen("trends")),
    Act::Shot("02-trends.png"),
    // An operator signs in, so the alarms that follow can be acknowledged.
    // (c) The unlock panel: out from beside the rail, the PIN, the level on the button.
    Act::Record("c-unlock"),
    Act::Wait(20),
    Act::Tap(Spot::Text("viewer")),
    Act::WaitMs(500),
    Act::Shot("03-unlock-panel.png"),
    Act::Tap(Spot::Text("1")),
    Act::Wait(9),
    Act::Tap(Spot::Text("2")),
    Act::Wait(9),
    Act::Tap(Spot::Text("3")),
    Act::Wait(9),
    Act::Tap(Spot::Text("4")),
    Act::Settle,
    Act::WaitMs(700),
    Act::RecordEnd,
    Act::Expect(Expect::Text("operator")),
    Act::Shot("04-operator.png"),
    // (b) A warning is showing; a critical alarm arrives over it; both are acknowledged.
    Act::Tap(Spot::Text("Home")),
    Act::Settle,
    Act::Do(raise_coolant),
    Act::Settle,
    Act::WaitMs(600),
    Act::Expect(Expect::Text(COOLANT)),
    Act::Shot("05-warning.png"),
    Act::Record("b-critical-over-warning"),
    Act::Wait(30),
    Act::Do(raise_hydraulic),
    Act::Settle,
    Act::WaitMs(1200),
    Act::Shot("06-critical.png"),
    Act::Tap(Spot::Text("ACK")),
    Act::Settle,
    Act::WaitMs(900),
    Act::Tap(Spot::Text("ACK")),
    Act::Settle,
    Act::WaitMs(900),
    Act::RecordEnd,
    Act::Expect(Expect::NoText(COOLANT)),
    Act::Expect(Expect::Text("RUNNING")),
    Act::Shot("07-acknowledged.png"),
    // The alarm log, and a pushed screen with its back control.
    Act::Tap(Spot::Text("Alarms")),
    Act::Settle,
    Act::Shot("08-alarm-log.png"),
    Act::Tap(Spot::Text("Recipes")),
    Act::Settle,
    Act::Tap(Spot::Text("B-03 Bracket")),
    Act::Settle,
    Act::Wait(12),
    Act::Expect(Expect::Screen("recipe")),
    Act::Shot("09-recipe-detail.png"),
];

/// Any other shape: one picture with an alarm on the band, one with the unlock panel out.
const STILL: &[Act] = &[
    Act::Settle,
    Act::Wait(12),
    Act::Do(raise_coolant),
    Act::Do(raise_hydraulic),
    Act::Settle,
    Act::WaitMs(600),
    Act::Expect(Expect::Text(HYDRAULIC)),
    Act::Shot("shape.png"),
    Act::Tap(Spot::Text("viewer")),
    Act::Settle,
    Act::WaitMs(500),
    Act::Shot("shape-unlock.png"),
];

fn main() -> fairing::Result<()> {
    common::init_logger();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = {
        let mut config = Options::default();
        config.fullscreen = false;
        "fairing machine panel".clone_into(&mut config.title);
        config.size = Some(common::arg_size(&args).unwrap_or((1024.0, 600.0)));
        config
    };
    if let Some(dir) = common::arg_tour(&args) {
        common::on_tour_events(tour_event);
        let plan = if args.iter().any(|a| a == "--scene=still") {
            STILL
        } else {
            TOUR
        };
        return common::run_tour(options, dir, plan, build);
    }
    // Outside a tour the controller is played here: a warning after eight seconds, a critical
    // alarm after twenty, and every acknowledgement heard back.
    let mut panel: Option<(Shell, Machine)> = None;
    let mut raised = 0u8;
    runner::run(
        options,
        fairing::once(Box::new(move |ui: &mut egui::Ui| {
            let ctx = ui.ctx().clone();
            if panel.is_none() {
                match build(&ctx) {
                    Ok(built) => panel = Some(built),
                    Err(err) => {
                        ui.label(format!("{err}"));
                        return;
                    }
                }
            }
            let Some((shell, machine)) = panel.as_mut() else {
                return;
            };
            let t = ui.input(|i| i.time);
            if raised == 0 && t > 8.0 {
                raised = 1;
                machine.raise(shell, &coolant_alarm(), COOLANT, "14:02:11");
            } else if raised == 1 && t > 20.0 {
                raised = 2;
                machine.raise(shell, &hydraulic_alarm(), HYDRAULIC, "14:03:27");
            }
            shell.frame_with(ui, machine);
            for event in shell.poll_events() {
                machine.on_event(&event);
            }
            if raised < 2 {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        })),
    )
}
