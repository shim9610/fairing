//! Drawing the rail and the alarm band.
//!
//! Both are painted on the shell's own ground, under the screens and under every overlay. Their
//! controls are plain rectangles at the geometry's coordinates: a press shows as a fill, never as
//! a move or a change of size, so nothing shifts under a finger.

// UI geometry: small counts and pixel values crossing to f32.
#![allow(clippy::cast_precision_loss)]

use super::geometry::BAND_PAD;
use super::{labels, LevelFace, RailAction, RailAlarmState, RailShape};
use crate::alarm::{Alarm, AlarmSeverity, StatusTone};
use crate::desktop::Badge;
use crate::icons::{IconColor, IconRef, IconStyle};
use crate::screen::{CxParts, Registry};
use crate::theme::{ColorRole, Theme};
use crate::time::ClockFormat;
use crate::widgets::{BadgeAnchor, BadgeTone, CountBadge};
use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind};

/// The escalation line's thickness, in points.
const FLASH_LINE: f32 = 4.0;
/// How opaque the acknowledge button is while it ignores presses.
const GUARDED: f32 = 0.5;

/// What the frame lends the rail and the band.
struct RailFrame {
    /// Nothing else owns the input: with a prompt or the lock screen up, no control is offered.
    live: bool,
    /// The unlock panel is out: the level button shows as held.
    panel_open: bool,
}

/// Draw the rail and the band, and note what was pressed in `state.action`. Nothing is drawn
/// in the default structure (`state` is `None`). With the unlock prompt or the lock screen up
/// both are drawn and offer nothing to press.
pub(in crate::shell) fn draw(
    ui: &egui::Ui,
    state: Option<&mut RailAlarmState>,
    prompt: &crate::access::prompt::Prompt,
    registry: &Registry,
    parts: &mut CxParts<'_>,
) {
    let Some(state) = state else {
        return;
    };
    let frame = &RailFrame {
        live: !prompt.is_open(),
        panel_open: prompt.is_open() && !prompt.is_lock_screen(),
    };
    let theme = parts.theme;
    let g = state.geometry;
    let painter = ui.painter().clone();
    // The ground the screens stand on, and the rail's own.
    painter.rect_filled(
        g.main.union(g.main_laid),
        0.0,
        theme.color(ColorRole::Background),
    );
    painter.rect_filled(g.rail, 0.0, theme.color(ColorRole::Surface));
    draw_rail(ui, state, registry, parts, frame);
    draw_band(ui, state, parts, frame);
}

/// A single line of `text`, cut with an ellipsis at `width`.
fn line(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    painter.layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_rows: 1,
            max_width: width.max(0.0),
            overflow_character: Some('…'),
            ..Default::default()
        },
        ..egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color)
    })
}

/// Up to `rows` lines of `text`, wrapped at `width`.
fn lines(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: Color32,
    (width, rows): (f32, usize),
) -> std::sync::Arc<egui::Galley> {
    painter.layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_rows: rows,
            max_width: width.max(0.0),
            overflow_character: Some('…'),
            ..Default::default()
        },
        ..egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(0.0))
    })
}

fn radius(theme: &Theme) -> CornerRadius {
    CornerRadius::same(crate::unit::round_u8(theme.metrics.corner_radius))
}

/// The ink that reads better on `fill`: near-black or white, whichever has the higher
/// contrast ratio (WCAG relative luminance).
fn ink_on(fill: Color32) -> Color32 {
    let linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b, _] = fill.to_array();
    let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    let dark = Color32::from_gray(16);
    let on_white = 1.05 / (luminance + 0.05);
    let on_dark = (luminance + 0.05) / (linear(16) + 0.05);
    if on_dark >= on_white {
        dark
    } else {
        Color32::WHITE
    }
}

fn draw_rail(
    ui: &egui::Ui,
    state: &mut RailAlarmState,
    registry: &Registry,
    parts: &mut CxParts<'_>,
    frame: &RailFrame,
) {
    let theme = parts.theme;
    let g = state.geometry;
    let painter = ui.painter().clone();
    let tabs = g.shape == RailShape::Tabs;
    // The edge the rail shares with the main area.
    let edge = Stroke::new(
        theme.control.stroke_hairline,
        theme.color(ColorRole::Outline),
    );
    if tabs {
        painter.hline(g.rail.x_range(), g.rail.min.y, edge);
    } else {
        painter.vline(g.rail.max.x, g.rail.y_range(), edge);
    }
    let buttons = g.destinations();
    // The selected mark: one fill that slides between the buttons.
    if state.selected.is_some() {
        let at = state
            .mark
            .value()
            .max(0.0)
            .min(buttons.len().saturating_sub(1) as f32);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
        if let (Some(a), Some(b)) = (buttons.get(lo), buttons.get(hi)) {
            let mark = a.lerp_towards(b, at - at.floor());
            painter.rect_filled(mark, radius(theme), theme.color(ColorRole::Primary));
        }
    }
    for index in 0..buttons.len() {
        destination_button(ui, state, registry, parts, (index, frame.live));
    }
    level_button(ui, state, parts, frame);
}

/// One destination: its icon and label, its badge, and a padlock where the session does not
/// pass its gate. Only the ink's colour changes with the selection; nothing moves.
fn destination_button(
    ui: &egui::Ui,
    state: &mut RailAlarmState,
    registry: &Registry,
    parts: &mut CxParts<'_>,
    (index, live): (usize, bool),
) {
    let theme = parts.theme;
    let painter = ui.painter().clone();
    let Some(rect) = state.geometry.destinations().get(index).copied() else {
        return;
    };
    let Some(id) = state.cfg.destinations.get(index).cloned() else {
        return;
    };
    let Some(decl) = registry.screen(&id) else {
        return;
    };
    let allowed = parts.access.allows(&decl.gate_name());
    let selected = state.selected == Some(index);
    let key = egui::Id::unique(("fairing.rail.destination", index));
    let pressed = live && {
        let response = ui.interact(rect, key, Sense::click());
        if response.clicked() {
            state.action = Some(RailAction::Open(id.clone()));
        }
        response.is_pointer_button_down_on()
    };
    if pressed && !selected {
        painter.rect_filled(rect, radius(theme), theme.color(ColorRole::Pressed));
    }
    // The ink crosses between the two colours; the icon and the label stay where they are.
    let t = parts.animations.animate(
        key.with("ink"),
        if selected { 1.0 } else { 0.0 },
        theme.motion.crossfade,
        parts.frame,
    );
    let idle = if allowed {
        ColorRole::OnSurface
    } else {
        ColorRole::Muted
    };
    let ink = theme
        .color(idle)
        .lerp_to_gamma(theme.color(ColorRole::OnPrimary), t);
    let icon = decl.icon_ref().cloned().unwrap_or(crate::icon::MENU);
    let label = parts.strings.get(decl.label());
    let icon_rect = face(&painter, parts, rect, (&icon, label), ink);
    if !allowed {
        // A locked destination says so with a padlock, not by its colour alone. At the
        // icon's top corner, clear of the label under it.
        let size = theme.metrics.status_icon_size;
        let at = Rect::from_center_size(
            icon_rect.right_top() + vec2(size * 0.35, 0.0),
            egui::Vec2::splat(size),
        );
        let style = IconStyle::sized(size).color(IconColor::Fixed(ink));
        parts.icons.paint(
            &painter,
            at,
            &crate::icon::LOCK,
            &style,
            theme,
            crate::SHELL_UI,
        );
    }
    // The alarms destination carries the unacknowledged count; any other, what the host set.
    let unacknowledged = u32::try_from(state.book.len()).unwrap_or(u32::MAX);
    let count = (state.alarms_id() == Some(id.as_str())).then_some(unacknowledged);
    let shown = parts.animations.animate(
        key.with("badge"),
        if count.is_some_and(|n| n > 0) {
            1.0
        } else {
            0.0
        },
        theme.motion.crossfade,
        parts.frame,
    );
    if let Some(n) = count.filter(|n| *n > 0) {
        let mut faded = painter.clone();
        faded.multiply_opacity(shown);
        let _ = CountBadge::count(n).tone(BadgeTone::Alert).paint_over(
            &faded,
            theme,
            icon_rect,
            BadgeAnchor::TopEnd,
            crate::SHELL_UI,
        );
    } else if let Some((_, badge)) = state.badges.iter().find(|(held, _)| *held == id) {
        let _ = CountBadge::new(Badge::as_value(badge))
            .tone(BadgeTone::Neutral)
            .paint_over(
                &painter,
                theme,
                icon_rect,
                BadgeAnchor::TopEnd,
                crate::SHELL_UI,
            );
    }
}

/// An icon over a label, centred in `rect`. Returns where the icon went.
fn face(
    painter: &egui::Painter,
    parts: &mut CxParts<'_>,
    rect: Rect,
    (icon, label): (&IconRef, &str),
    ink: Color32,
) -> Rect {
    let theme = parts.theme;
    let text = line(
        painter,
        label,
        theme.strong(theme.metrics.status_label_size),
        ink,
        rect.width() - 4.0,
    );
    let gap = 4.0;
    let size = theme
        .metrics
        .nav_icon_size
        .min(rect.height() - text.size().y - gap - 8.0)
        .max(12.0);
    let top = rect.center().y - (size + gap + text.size().y) / 2.0;
    let icon_rect = Rect::from_center_size(
        pos2(rect.center().x, top + size / 2.0),
        egui::Vec2::splat(size),
    );
    let style = IconStyle::sized(size).color(IconColor::Fixed(ink));
    parts
        .icons
        .paint(painter, icon_rect, icon, &style, theme, crate::SHELL_UI);
    painter.galley(
        pos2(rect.center().x - text.size().x / 2.0, top + size + gap),
        text,
        ink,
    );
    icon_rect
}

/// The level button: a padlock and the session's level. Always drawn; pressing it asks the
/// existing unlock path for the next level.
fn level_button(
    ui: &egui::Ui,
    state: &mut RailAlarmState,
    parts: &mut CxParts<'_>,
    frame: &RailFrame,
) {
    let theme = parts.theme;
    let rect = state.geometry.level;
    let painter = ui.painter().clone();
    let key = egui::Id::unique("fairing.rail.level");
    let pressed = frame.live && {
        let response = ui.interact(rect, key, Sense::click());
        if response.clicked() {
            state.action = Some(RailAction::Level);
        }
        response.is_pointer_button_down_on()
    };
    let held = pressed || frame.panel_open;
    painter.rect_filled(
        rect,
        radius(theme),
        theme.color(if held {
            ColorRole::Pressed
        } else {
            ColorRole::SurfaceVariant
        }),
    );
    let border = if frame.panel_open {
        Stroke::new(theme.control.stroke_mark, theme.color(ColorRole::Primary))
    } else {
        Stroke::new(
            theme.control.stroke_hairline,
            theme.color(ColorRole::Outline),
        )
    };
    painter.rect_stroke(rect, radius(theme), border, StrokeKind::Inside);
    let t = state.level_fade.value();
    if let Some(was) = state.level_was.as_ref() {
        level_face(&painter, parts, rect, was, 1.0 - t);
    }
    let opacity = if state.level_was.is_some() { t } else { 1.0 };
    level_face(&painter, parts, rect, &state.level, opacity);
}

/// One face of the level button at `opacity`: an open padlock away from the starting level, a
/// closed one at it, and the level's name.
fn level_face(
    painter: &egui::Painter,
    parts: &mut CxParts<'_>,
    rect: Rect,
    face_of: &LevelFace,
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    let mut faded = painter.clone();
    faded.multiply_opacity(opacity);
    let icon = if face_of.away {
        crate::icon::UNLOCK
    } else {
        crate::icon::LOCK
    };
    let ink = parts.theme.color(ColorRole::OnSurface);
    let _ = face(&faded, parts, rect, (&icon, &face_of.name), ink);
}

fn severity_look(severity: AlarmSeverity) -> (ColorRole, IconRef, &'static str) {
    // `AlarmSeverity` may grow: anything short of critical reads as a warning.
    if severity == AlarmSeverity::Critical {
        (ColorRole::Danger, crate::icon::ERROR, labels::CRITICAL)
    } else {
        (ColorRole::Warning, crate::icon::WARNING, labels::WARNING)
    }
}

fn draw_band(
    ui: &egui::Ui,
    state: &mut RailAlarmState,
    parts: &mut CxParts<'_>,
    frame: &RailFrame,
) {
    let theme = parts.theme;
    let g = state.geometry;
    let band = g.band;
    if !band.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(band);
    let Some(alarm) = state.shown_alarm().cloned() else {
        status_strip(&painter, state, parts);
        return;
    };
    let total = state.book.len();
    // The text: the old alarm's leaving first where an acknowledgement brought this one up.
    let (text_of, opacity) = match state.swap.as_ref() {
        Some(swap) if swap.t.value() < 1.0 => (
            swap.old.clone(),
            1.0 - egui::emath::easing::cubic_out(swap.t.value()),
        ),
        Some(swap) => (
            alarm.clone(),
            egui::emath::easing::cubic_out(swap.t.value() - 1.0),
        ),
        None => (alarm.clone(), 1.0),
    };
    // The fill, the icon and the severity word are those of the alarm whose text is on the
    // band this frame, so a leaving alarm never sits on the next one's colour. An arriving
    // alarm has no swap: its fill, text and count are whole on the frame it arrives, and only
    // the band's height is on its way.
    let (role, icon, word) = severity_look(text_of.severity);
    let fill = theme.color(role);
    let ink = ink_on(fill);
    painter.rect_filled(band, 0.0, fill);

    // The body: a press anywhere but the button goes to the alarms destination.
    let ack = g.ack;
    if frame.live {
        let body = ui.interact(band, egui::Id::unique("fairing.band.body"), Sense::click());
        if body.clicked() && state.alarms_id().is_some() {
            state.action = Some(RailAction::BandBody);
        }
        if body.is_pointer_button_down_on() {
            painter.rect_filled(band, 0.0, Color32::from_black_alpha(24));
        }
    }

    ack_button(ui, state, parts, (&painter, alarm.id, frame.live));

    // "1 of N": the band shows the one at the front of N unacknowledged. N counts up at once
    // when another arrives, also while a finger on the band keeps the alarm under it in place.
    let count = parts
        .strings
        .get(labels::COUNT)
        .replace("{i}", "1")
        .replace("{n}", &total.to_string());

    let mut text = painter.clone();
    text.multiply_opacity(opacity);
    let content = BandText {
        alarm: &text_of,
        icon: &icon,
        word: parts.strings.get(word),
        count: &count,
        ink,
    };
    match g.shape {
        RailShape::Column => column_text(&text, &painter, parts, band, ack, &content),
        // One row where the alarm is whole on it; two lines before anything is cut short.
        RailShape::Side if row_holds(&text, parts, band, ack, &content) => {
            row_text(&text, &painter, parts, band, ack, &content);
        }
        RailShape::Side | RailShape::Tabs => {
            stacked_text(&text, &painter, parts, band, ack, &content);
        }
    }

    // An escalation: one line on the edge the band shares with the main area, fading out.
    let flash = state.flash.value();
    if flash > 0.0 {
        let edge = if g.shape == RailShape::Column {
            Rect::from_min_size(band.min, vec2(FLASH_LINE, band.height()))
        } else {
            Rect::from_min_size(band.min, vec2(band.width(), FLASH_LINE))
        };
        painter.rect_filled(edge, 0.0, ink.gamma_multiply(flash));
    }
}

/// The acknowledge button, at its fixed place whatever the band's height. For a while after a
/// press it took it is dimmed and takes none; a session that does not pass the gate sees a
/// padlock on it before pressing.
fn ack_button(
    ui: &egui::Ui,
    state: &mut RailAlarmState,
    parts: &mut CxParts<'_>,
    (painter, shown, live): (&egui::Painter, crate::alarm::AlarmId, bool),
) {
    let theme = parts.theme;
    let ack = state.geometry.ack;
    let guarded = state.ack_guarded(parts.now);
    let seen = ack.intersect(state.geometry.band);
    let mut pressed = false;
    if live && !guarded && seen.is_positive() {
        let key = egui::Id::unique("fairing.band.ack");
        let response = ui.interact(seen, key, Sense::click());
        if response.clicked() {
            state.action = Some(RailAction::Ack(shown));
        }
        pressed = response.is_pointer_button_down_on();
    }
    let allowed = state
        .ack_gate
        .as_ref()
        .is_none_or(|gate| parts.access.allows(gate));
    let mut button = painter.clone();
    if guarded {
        button.multiply_opacity(GUARDED);
    }
    // The press shows as a lighter fill: the button itself never moves or changes size.
    let dark = Color32::from_gray(if pressed { 56 } else { 20 });
    button.rect_filled(ack, radius(theme), dark);
    let label = line(
        &button,
        parts.strings.get(labels::ACK),
        theme.strong(theme.metrics.type_scale.button),
        Color32::WHITE,
        ack.width() - 8.0,
    );
    let lock = theme.metrics.status_icon_size;
    let lock_w = if allowed { 0.0 } else { lock + 6.0 };
    let left = ack.center().x - f32::midpoint(label.size().x, lock_w);
    if !allowed {
        let at = Rect::from_center_size(
            pos2(left + lock / 2.0, ack.center().y),
            egui::Vec2::splat(lock),
        );
        let style = IconStyle::sized(lock).color(IconColor::Fixed(Color32::WHITE));
        parts.icons.paint(
            &button,
            at,
            &crate::icon::LOCK,
            &style,
            theme,
            crate::SHELL_UI,
        );
    }
    button.galley(
        pos2(left + lock_w, ack.center().y - label.size().y / 2.0),
        label,
        Color32::WHITE,
    );
}

/// What the band says about one alarm.
struct BandText<'a> {
    alarm: &'a Alarm,
    icon: &'a IconRef,
    word: &'a str,
    count: &'a str,
    ink: Color32,
}

fn time_of(alarm: &Alarm) -> String {
    alarm
        .raised
        .map(|at| at.format(ClockFormat::Hms))
        .unwrap_or_default()
}

/// The count's pill. Returns its width.
fn pill(painter: &egui::Painter, theme: &Theme, right_centre: egui::Pos2, count: &str) -> f32 {
    let galley = line(
        painter,
        count,
        theme.strong(theme.metrics.type_scale.small),
        Color32::WHITE,
        f32::INFINITY,
    );
    let size = galley.size() + vec2(20.0, 10.0);
    let rect = Rect::from_min_size(
        pos2(right_centre.x - size.x, right_centre.y - size.y / 2.0),
        size,
    );
    painter.rect_filled(
        rect,
        CornerRadius::same(255),
        Color32::from_black_alpha(150),
    );
    painter.galley(
        pos2(rect.min.x + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        Color32::WHITE,
    );
    size.x
}

/// Whether the landscape band's one row holds the severity, the time and the whole text beside
/// the count and the button.
fn row_holds(
    text: &egui::Painter,
    parts: &CxParts<'_>,
    band: Rect,
    ack: Rect,
    content: &BandText<'_>,
) -> bool {
    let theme = parts.theme;
    let small = theme.strong(theme.metrics.type_scale.small);
    let wide = |words: &str, font: egui::FontId| {
        line(text, words, font, content.ink, f32::INFINITY).size().x
    };
    let stamp = format!("{} · {}", content.word, time_of(content.alarm));
    let needed = theme.metrics.nav_icon_size
        + 10.0
        + wide(&stamp, small.clone())
        + 12.0
        + wide(
            parts.strings.get(&content.alarm.text),
            theme.strong(theme.metrics.type_scale.heading),
        )
        + 12.0
        + wide(content.count, small)
        + 24.0;
    needed <= ack.min.x - BAND_PAD - (band.min.x + BAND_PAD)
}

/// The landscape band: icon, severity and time, the text, the count, the button — one row,
/// centred on the band as it stands so that it reads at any height.
fn row_text(
    text: &egui::Painter,
    fixed: &egui::Painter,
    parts: &mut CxParts<'_>,
    band: Rect,
    ack: Rect,
    content: &BandText<'_>,
) {
    let theme = parts.theme;
    let y = band.center().y;
    let size = theme
        .metrics
        .nav_icon_size
        .min(band.height() - 8.0)
        .max(12.0);
    let icon_rect = Rect::from_center_size(
        pos2(band.min.x + BAND_PAD + size / 2.0, y),
        egui::Vec2::splat(size),
    );
    let style = IconStyle::sized(size).color(IconColor::Fixed(content.ink));
    parts.icons.paint(
        text,
        icon_rect,
        content.icon,
        &style,
        theme,
        crate::SHELL_UI,
    );
    let pill_w = pill(fixed, theme, pos2(ack.min.x - BAND_PAD, y), content.count);
    let mut x = icon_rect.max.x + 10.0;
    let right = ack.min.x - BAND_PAD - pill_w - 12.0;
    let stamp = format!("{} · {}", content.word, time_of(content.alarm));
    let stamp = line(
        text,
        stamp.trim_end_matches([' ', '·']),
        theme.strong(theme.metrics.type_scale.small),
        content.ink,
        (right - x) * 0.4,
    );
    let stamp_w = stamp.size().x;
    text.galley(pos2(x, y - stamp.size().y / 2.0), stamp, content.ink);
    x += stamp_w + 12.0;
    let words = line(
        text,
        parts.strings.get(&content.alarm.text),
        theme.strong(theme.metrics.type_scale.heading),
        content.ink,
        right - x,
    );
    text.galley(pos2(x, y - words.size().y / 2.0), words, content.ink);
}

/// The tall panel's band: severity, time and count on one line, the text under them.
fn stacked_text(
    text: &egui::Painter,
    fixed: &egui::Painter,
    parts: &mut CxParts<'_>,
    band: Rect,
    ack: Rect,
    content: &BandText<'_>,
) {
    let theme = parts.theme;
    let right = ack.min.x - BAND_PAD;
    let small = theme.metrics.type_scale.small;
    let body = theme.metrics.type_scale.button;
    let block = small * 1.4 + 4.0 + body * 1.3;
    // One line where the band is still too low for two.
    let two = band.height() >= block + 8.0;
    let top = band.center().y - if two { block / 2.0 } else { small * 0.7 };
    let size = (small * 1.4).max(12.0);
    let icon_rect = Rect::from_min_size(pos2(band.min.x + BAND_PAD, top), egui::Vec2::splat(size));
    let style = IconStyle::sized(size).color(IconColor::Fixed(content.ink));
    parts.icons.paint(
        text,
        icon_rect,
        content.icon,
        &style,
        theme,
        crate::SHELL_UI,
    );
    let pill_w = pill(
        fixed,
        theme,
        pos2(right, icon_rect.center().y),
        content.count,
    );
    let x = icon_rect.max.x + 8.0;
    let head = if two {
        format!("{} · {}", content.word, time_of(content.alarm))
    } else {
        parts.strings.get(&content.alarm.text).to_owned()
    };
    let stamp = line(
        text,
        head.trim_end_matches([' ', '·']),
        theme.strong(small),
        content.ink,
        right - pill_w - 8.0 - x,
    );
    text.galley(
        pos2(x, icon_rect.center().y - stamp.size().y / 2.0),
        stamp,
        content.ink,
    );
    if two {
        let words = line(
            text,
            parts.strings.get(&content.alarm.text),
            theme.strong(body),
            content.ink,
            right - band.min.x - BAND_PAD,
        );
        text.galley(
            pos2(band.min.x + BAND_PAD, top + small * 1.4 + 4.0),
            words,
            content.ink,
        );
    }
}

/// The very wide panel's column: everything stacked, the text wrapped, the button at the foot.
fn column_text(
    text: &egui::Painter,
    fixed: &egui::Painter,
    parts: &mut CxParts<'_>,
    band: Rect,
    ack: Rect,
    content: &BandText<'_>,
) {
    let theme = parts.theme;
    let width = band.width() - BAND_PAD * 2.0;
    let x = band.min.x + BAND_PAD;
    let mut y = band.min.y + BAND_PAD;
    let size = theme.metrics.nav_icon_size;
    let icon_rect = Rect::from_min_size(pos2(x, y), egui::Vec2::splat(size));
    let style = IconStyle::sized(size).color(IconColor::Fixed(content.ink));
    parts.icons.paint(
        text,
        icon_rect,
        content.icon,
        &style,
        theme,
        crate::SHELL_UI,
    );
    let _ = pill(
        fixed,
        theme,
        pos2(band.max.x - BAND_PAD, icon_rect.center().y),
        content.count,
    );
    let word = line(
        text,
        content.word,
        theme.strong(theme.metrics.type_scale.small),
        content.ink,
        width - size - 8.0,
    );
    text.galley(
        pos2(
            icon_rect.max.x + 8.0,
            icon_rect.center().y - word.size().y / 2.0,
        ),
        word,
        content.ink,
    );
    y = icon_rect.max.y + 10.0;
    let stamp = line(
        text,
        &time_of(content.alarm),
        theme.strong(theme.metrics.type_scale.small),
        content.ink,
        width,
    );
    let stamp_h = stamp.size().y;
    text.galley(pos2(x, y), stamp, content.ink);
    y += stamp_h + 6.0;
    let font = theme.strong(theme.metrics.type_scale.heading);
    let room = ((ack.min.y - BAND_PAD - y) / (font.size * 1.3))
        .floor()
        .max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let words = lines(
        text,
        parts.strings.get(&content.alarm.text),
        font,
        content.ink,
        (width, room as usize),
    );
    text.galley(pos2(x, y), words, content.ink);
}

/// With nothing unacknowledged: the machine's status on one line.
fn status_strip(painter: &egui::Painter, state: &RailAlarmState, parts: &mut CxParts<'_>) {
    let theme = parts.theme;
    let g = state.geometry;
    let band = g.band;
    painter.rect_filled(band, 0.0, theme.color(ColorRole::Surface));
    let edge = Stroke::new(
        theme.control.stroke_hairline,
        theme.color(ColorRole::Outline),
    );
    let column = g.shape == RailShape::Column;
    if column {
        painter.vline(band.min.x, band.y_range(), edge);
    } else {
        painter.hline(band.x_range(), band.min.y, edge);
    }
    let status = &state.status;
    let (role, icon) = match status.tone {
        StatusTone::Good => (ColorRole::Success, crate::icon::CHECK),
        StatusTone::Caution => (ColorRole::Warning, crate::icon::WARNING),
        StatusTone::Stopped => (ColorRole::Danger, crate::icon::ERROR),
        // `StatusTone` may grow: anything else reads as neutral.
        _ => (ColorRole::Muted, crate::icon::INFO),
    };
    let size = theme.metrics.status_icon_size;
    let (x0, y) = if column {
        (band.min.x + BAND_PAD, band.min.y + BAND_PAD + size / 2.0)
    } else {
        (band.min.x + BAND_PAD, band.center().y)
    };
    let icon_rect = Rect::from_center_size(pos2(x0 + size / 2.0, y), egui::Vec2::splat(size));
    let style = IconStyle::sized(size).color(IconColor::Role(role));
    parts
        .icons
        .paint(painter, icon_rect, &icon, &style, theme, crate::SHELL_UI);
    let right = band.max.x - BAND_PAD;
    let mut x = icon_rect.max.x + 8.0;
    let state_text = if status.state.is_empty() {
        parts.strings.get(labels::NO_ALARMS)
    } else {
        parts.strings.get(&status.state)
    };
    let word = line(
        painter,
        state_text,
        theme.strong(theme.metrics.type_scale.body),
        theme.color(ColorRole::OnSurface),
        right - x,
    );
    let word_size = word.size();
    painter.galley(
        pos2(x, y - word_size.y / 2.0),
        word,
        theme.color(ColorRole::OnSurface),
    );
    let muted = theme.color(ColorRole::Muted);
    let font = egui::FontId::proportional(theme.metrics.type_scale.body);
    let detail = parts.strings.get(&status.detail);
    if column {
        let top = y + size / 2.0 + 8.0;
        let words = lines(
            painter,
            detail,
            font,
            muted,
            (band.width() - BAND_PAD * 2.0, 6),
        );
        painter.galley(pos2(x0, top), words, muted);
    } else {
        x += word_size.x + 12.0;
        let words = line(painter, detail, font, muted, right - x);
        painter.galley(pos2(x, y - words.size().y / 2.0), words, muted);
    }
}
