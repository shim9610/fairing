//! `StatusLamp` displays a named status without editing it.
//!
//! States select a fill and mark shape; `Off` and `Unknown` use hollow silhouettes.
//! The mark and fill use separate theme roles. This provides shape differences in
//! addition to colour differences. The application supplies the state; the lamp
//! does not query hardware or enforce an interlock.

use super::LampLook;
use crate::cx::WidgetCx as Cx;
use crate::theme::{lamp_size, paint_status_mark, ColorRole, Status};
use egui::{Color32, Pos2, Rect, Response, Sense, Stroke, Vec2};

/// What a lamp says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LampState {
    /// Nominal.
    Ok,
    /// Attention, but running.
    Warn,
    /// Stopped, or refusing to start.
    Fault,
    /// Live — the plain "this is on" with no verdict attached.
    #[default]
    Active,
    /// Not lit, and known not to be.
    Off,
    /// No reading. **Not** the same as [`Self::Off`], and not
    /// [`StatusLamp::enabled(false)`](StatusLamp::enabled) either.
    Unknown,
}

/// The silhouette a state carries, so that colour is never the only channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LampMark {
    /// [`LampState::Ok`] — the checkbox's own tick.
    Tick,
    /// [`LampState::Warn`].
    Bang,
    /// [`LampState::Fault`].
    Cross,
    /// [`LampState::Active`] — the radio's own dot.
    Bullseye,
    /// [`LampState::Unknown`] — the indeterminate checkbox's own bar.
    Bar,
    /// [`LampState::Off`] — an empty socket.
    None,
}

impl LampState {
    /// The fill's role, or `None` for the two hollow states.
    #[must_use]
    pub fn role(self) -> Option<ColorRole> {
        match self {
            Self::Ok => Some(ColorRole::Success),
            Self::Warn => Some(ColorRole::Warning),
            Self::Fault => Some(ColorRole::Danger),
            Self::Active => Some(ColorRole::Primary),
            Self::Off | Self::Unknown => None,
        }
    }

    /// The mark drawn inside it.
    #[must_use]
    pub fn mark(self) -> LampMark {
        match self {
            Self::Ok => LampMark::Tick,
            Self::Warn => LampMark::Bang,
            Self::Fault => LampMark::Cross,
            Self::Active => LampMark::Bullseye,
            Self::Unknown => LampMark::Bar,
            Self::Off => LampMark::None,
        }
    }

    /// Whether the lamp is lit.
    #[must_use]
    pub fn lit(self) -> bool {
        self.role().is_some()
    }
}

/// A status lamp.
#[derive(Debug)]
pub struct StatusLamp<'a> {
    state: LampState,
    /// Borrowed label text.
    label: &'a str,
    enabled: bool,
}

impl<'a> StatusLamp<'a> {
    /// Construct a labelled lamp in `state`.
    #[must_use]
    pub fn new(state: LampState, label: &'a str) -> Self {
        Self {
            state,
            label,
            enabled: true,
        }
    }

    /// Enabled. See the module doc — a reading you do not have is [`LampState::Unknown`].
    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The size this lamp will take, without drawing it — what a strip needs to lay equal cells out.
    #[must_use]
    pub fn measure(&self, ui: &egui::Ui, cx: &Cx<'_>) -> Vec2 {
        crate::kernel::dispatch(cx.security, self, |widget| {
            let d = lamp_size(&cx.theme.metrics, &cx.theme.control);
            let galley = widget.galley(ui, cx, Color32::PLACEHOLDER);
            Vec2::new(
                d + cx.theme.control.gap + galley.rect.width(),
                d.max(galley.rect.height()),
            )
        })
        .unwrap_or(Vec2::ZERO)
    }

    /// The label, laid out.
    fn galley(&self, ui: &egui::Ui, cx: &Cx<'_>, color: Color32) -> std::sync::Arc<egui::Galley> {
        let font = egui::FontId::proportional(cx.theme.metrics.type_scale.body);
        ui.painter()
            .layout_no_wrap(self.label.to_owned(), font, color)
    }
}

impl crate::kernel::Control for StatusLamp<'_> {
    type Output = Response;

    fn render(
        approval: crate::kernel::Approved<Self, crate::kernel::Frame<'_, '_, '_>>,
    ) -> Self::Output {
        let (widget, ui, cx) = approval.into_frame();
        let ink = Ink::of(cx, widget.state, widget.enabled);
        let d = lamp_size(&cx.theme.metrics, &cx.theme.control);
        let gap = cx.theme.control.gap;
        let galley = widget.galley(ui, cx, ink.label);
        let size = Vec2::new(d + gap + galley.rect.width(), d.max(galley.rect.height()));
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());

        let centre = Pos2::new(rect.min.x + d * 0.5, rect.center().y);
        let at = egui::pos2(
            rect.min.x + d + gap,
            rect.center().y - galley.rect.height() * 0.5,
        );
        if let Some(custom) = cx.painters.as_deref_mut().and_then(|p| p.lamp.as_mut()) {
            custom.invoke(
                ui.painter(),
                &mut LampLook {
                    rect,
                    lens: Rect::from_center_size(centre, Vec2::splat(d)),
                    word: Rect::from_min_size(at, galley.rect.size()),
                    label: widget.label,
                    state: widget.state,
                    enabled: widget.enabled,
                    theme: cx.theme,
                    icons: &mut *cx.icons,
                },
                cx.security,
            );
            return response;
        }
        paint_lens(ui.painter(), cx, centre, d, ink, widget.state);
        ui.painter().galley(at, galley, ink.label);
        response
    }
}

/// The colours one frame paints with, dimmed once at the end.
#[derive(Debug, Clone, Copy)]
struct Ink {
    /// The lit disc, or transparent.
    fill: Color32,
    /// The ring.
    bezel: Color32,
    /// The mark inside.
    mark: Color32,
    /// The word.
    label: Color32,
    /// The one dimming every colour above already carries — 1 enabled, `disabled_alpha` not.
    alpha: f32,
}

impl Ink {
    fn of(cx: &Cx<'_>, state: LampState, enabled: bool) -> Self {
        let ink = Self {
            fill: state
                .role()
                .map_or(Color32::TRANSPARENT, |role| cx.theme.color(role)),
            bezel: cx.theme.color(ColorRole::ControlEdge),
            // `Surface`, not `OnPrimary` — see the module doc. The lit fills flip with the theme
            // exactly as `Surface` does, so the mark tracks them in both directions.
            mark: cx.theme.color(ColorRole::Surface),
            label: cx.theme.color(if state.lit() {
                ColorRole::OnSurface
            } else {
                ColorRole::Muted
            }),
            alpha: 1.0,
        };
        if enabled {
            ink
        } else {
            let a = cx.theme.control.disabled_alpha;
            Self {
                fill: ink.fill.gamma_multiply(a),
                bezel: ink.bezel.gamma_multiply(a),
                mark: ink.mark.gamma_multiply(a),
                label: ink.label.gamma_multiply(a),
                alpha: a,
            }
        }
    }
}

/// The disc, its ring and the mark inside it.
fn paint_lens(
    painter: &egui::Painter,
    cx: &Cx<'_>,
    centre: Pos2,
    d: f32,
    ink: Ink,
    state: LampState,
) {
    let lit = state.lit();
    // A hollow lamp gets the heavier ring: a thick circle around nothing reads as an empty socket,
    // which is the silhouette that carries "not lit" without leaning on hue.
    let w = if lit {
        cx.theme.control.stroke_edge
    } else {
        cx.theme.control.stroke_mark
    };
    // R11: epaint strokes a circle **outside** its path, so the radius is pulled in by the whole
    // stroke and the outer extent lands exactly on `d`.
    let r = (d * 0.5 - w).max(0.0);
    // A theme with status marks gives a warning and a fault the shared silhouette — a triangle,
    // a diamond — instead of the round lens, and the bang or the cross rides inside it, smaller.
    // (Ok is already the mark's check in a disc and an unlit lamp its hollow ring.)
    let shaped = match state {
        LampState::Warn => Some((Status::Warning, 0.62, 0.14)),
        LampState::Fault => Some((Status::Danger, 0.62, 0.0)),
        _ => None,
    };
    if let Some((status, scale, drop)) = shaped {
        let lens = Rect::from_center_size(centre, Vec2::splat(d));
        if paint_status_mark(painter, cx.theme, lens, status, ink.alpha, cx.security) {
            let side = d * cx.theme.control.tick_ratio * scale;
            let at = Rect::from_center_size(centre + Vec2::new(0.0, d * drop), Vec2::splat(side));
            let mark_w = cx.theme.control.stroke_mark * scale.max(0.75);
            match status {
                Status::Warning => paint_bang(painter, at, mark_w, ink.mark),
                _ => paint_cross(painter, at, mark_w, ink.mark),
            }
            return;
        }
    }
    painter.circle(centre, r, ink.fill, Stroke::new(w, ink.bezel));
    if !lit && state == LampState::Off {
        return;
    }
    let fill_d = (d - 2.0 * w).max(0.0);
    let at = Rect::from_center_size(centre, Vec2::splat(fill_d * cx.theme.control.tick_ratio));
    let mark_w = cx.theme.control.stroke_mark;
    // An unknown lamp is hollow, so its bar takes the ring's colour rather than the ground's.
    let color = if lit { ink.mark } else { ink.bezel };
    match state.mark() {
        LampMark::Tick => super::checkbox::paint_tick(painter, at, mark_w, color),
        LampMark::Bar => super::checkbox::paint_mixed(painter, at, mark_w, color),
        LampMark::Bullseye => {
            painter.circle_filled(centre, fill_d * cx.theme.control.dot_ratio * 0.5, color);
        }
        LampMark::Bang => paint_bang(painter, at, mark_w, color),
        LampMark::Cross => paint_cross(painter, at, mark_w, color),
        LampMark::None => {}
    }
}

/// The warning mark: a stem and a dot under it.
///
/// Two filled shapes and no path, for the reason the tick gives — epaint miters a path join, and a
/// bang drawn as a tapering triangle grows a spike at its apex.
fn paint_bang(painter: &egui::Painter, at: Rect, width: f32, color: Color32) {
    let r = width * 0.5;
    let stem = Rect::from_min_max(
        egui::pos2(at.center().x - r, at.min.y),
        egui::pos2(at.center().x + r, at.min.y + at.height() * 0.60),
    );
    painter.rect_filled(
        stem,
        egui::CornerRadius::same(crate::unit::round_u8(r)),
        color,
    );
    painter.circle_filled(egui::pos2(at.center().x, at.max.y - r), r, color);
}

/// The fault mark: two segments across the box with a disc at each end and at the crossing.
///
/// The identical construction the tick uses, for the identical reason: epaint's line joins are
/// mitered, and two crossed segments would spike at four corners without the caps.
fn paint_cross(painter: &egui::Painter, at: Rect, width: f32, color: Color32) {
    let stroke = Stroke::new(width, color);
    let down = [at.left_top(), at.right_bottom()];
    let up = [at.right_top(), at.left_bottom()];
    painter.line_segment(down, stroke);
    painter.line_segment(up, stroke);
    for end in down.into_iter().chain(up).chain([at.center()]) {
        painter.circle_filled(end, width * 0.5, color);
    }
}

#[cfg(test)]
mod tests {
    use super::{LampMark, LampState};
    use crate::theme::{contrast, ColorRole, Palette, Preset};

    /// **Every state is told apart by shape as well as by colour**, and no two share a mark — the
    /// rule the notifications were given severity shapes for.
    #[test]
    fn each_state_has_a_mark_of_its_own() {
        let states = [
            LampState::Ok,
            LampState::Warn,
            LampState::Fault,
            LampState::Active,
            LampState::Off,
            LampState::Unknown,
        ];
        let mut marks: Vec<LampMark> = states.iter().map(|s| s.mark()).collect();
        let before = marks.len();
        marks.dedup_by(|a, b| a == b);
        marks.sort_by_key(|m| format!("{m:?}"));
        marks.dedup();
        assert_eq!(marks.len(), before, "two states draw the same mark");
    }

    /// The two hollow states are the two unlit ones, and nothing else is.
    #[test]
    fn only_off_and_unknown_are_hollow() {
        for state in [
            LampState::Ok,
            LampState::Warn,
            LampState::Fault,
            LampState::Active,
        ] {
            assert!(state.lit(), "{state:?} should be lit");
        }
        for state in [LampState::Off, LampState::Unknown] {
            assert!(!state.lit(), "{state:?} should be hollow");
            assert!(state.role().is_none());
        }
    }

    /// Check lit-fill/background and mark/fill contrast in the tested palette pairs.
    #[test]
    fn a_lit_lamp_and_its_mark_clear_the_floor_in_every_palette() {
        for &preset in Preset::ALL {
            for dark in [true, false] {
                let p = Palette::preset(preset, dark);
                let (name, mode) = (preset.as_str(), if dark { "dark" } else { "light" });
                for state in [
                    LampState::Ok,
                    LampState::Warn,
                    LampState::Fault,
                    LampState::Active,
                ] {
                    let Some(role) = state.role() else { continue };
                    let fill = p.get(role);
                    for (label, ground) in [("page", p.surface), ("card", p.surface_variant)] {
                        let got = contrast(fill, ground);
                        assert!(
                            got >= 3.0,
                            "{name} {mode}: a {state:?} lamp measures {got:.2} on the {label}"
                        );
                    }
                    let mark = contrast(p.get(ColorRole::Surface), fill);
                    assert!(
                        mark >= 3.0,
                        "{name} {mode}: a {state:?} lamp's mark measures {mark:.2} on its own lens"
                    );
                }
            }
        }
    }

    /// The colour the switch chose for its knob would **fail** here, and the one this element chose
    /// would fail there. Both are recorded, so neither can be "tidied" into the other later.
    #[test]
    fn the_switchs_knob_colour_would_not_survive_on_a_lamp() {
        let p = Palette::preset(Preset::Base, true);
        let worst = [LampState::Ok, LampState::Warn, LampState::Fault]
            .into_iter()
            .filter_map(LampState::role)
            .map(|role| contrast(p.on_primary, p.get(role)))
            .fold(f32::INFINITY, f32::min);
        assert!(
            worst < 3.0,
            "`OnPrimary` now measures {worst:.2} on the severities in base dark — if that has \
             changed, the module doc's reason for choosing `Surface` needs rewriting"
        );
    }
}
