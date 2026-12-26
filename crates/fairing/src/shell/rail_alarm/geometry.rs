//! Where the rail, the alarm band, the main area and the unlock panel go.
//!
//! One pure function of the panel's size: the same on the first frame as on the thousandth, so
//! nothing in this structure moves except what a tween moves.

use crate::config::MAX_RAIL_DESTINATIONS;
use egui::{pos2, vec2, Rect};

/// The panel's width the lengths in `[rail_alarm]` are stated at.
const REFERENCE_WIDTH: f32 = 1024.0;
/// A panel taller than this many times its width gets the tab row.
const TABS_ASPECT: f32 = 1.2;
/// A panel wider than this many times its height gets the band as a column.
const COLUMN_ASPECT: f32 = 2.5;
/// A rail button at its largest, in points.
const BUTTON: egui::Vec2 = vec2(96.0, 88.0);
/// The gap between rail buttons at its largest.
const BUTTON_GAP: f32 = 12.0;
/// The acknowledge button at its largest.
const ACK: egui::Vec2 = vec2(96.0, 56.0);
/// The band's inner margin.
pub(super) const BAND_PAD: f32 = 14.0;
/// The tab row's height over the touch target.
const TAB_ROW: f32 = 1.5;
/// A panel rising from the bottom, in touch targets.
const RISING_PANEL: f32 = 11.25;
/// The header strip of a screen pushed over a destination, and its back control.
pub(crate) const BACK: egui::Vec2 = vec2(64.0, 56.0);

/// Which of the three arrangements a panel's proportions call for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RailShape {
    /// The rail down the left, the band along the bottom beside it. The landscape default.
    Side,
    /// A tall panel: the rail is a tab row along the bottom with the band directly above it,
    /// and the unlock panel rises from the bottom.
    Tabs,
    /// A very wide panel: the band is a column down the right, the main area in the middle.
    Column,
}

/// The structure's regions on the glass, in egui points.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RailAlarmGeometry {
    /// The arrangement.
    pub shape: RailShape,
    /// The destination rail (or tab row).
    pub rail: Rect,
    /// The alarm band as it is drawn now: at full height with an alarm unacknowledged, the
    /// one-line status strip without, and between the two while its height tweens.
    pub band: Rect,
    /// The band at its full height.
    pub band_full: Rect,
    /// The main area in sight now: everything the rail and the band leave.
    pub main: Rect,
    /// The rectangle the screens are laid out in. It only changes when the band's height has
    /// settled, so a screen is cut by a moving band rather than laid out again every frame.
    pub main_laid: Rect,
    /// The unlock panel at rest: inside the main area, never over the band or the rail.
    pub panel: Rect,
    /// The level button.
    pub level: Rect,
    /// The acknowledge button. Fixed: it does not move with the band's height.
    pub ack: Rect,
    /// The back control of a screen pushed over a destination.
    pub back: Rect,
    destinations: [Rect; MAX_RAIL_DESTINATIONS],
    count: usize,
}

impl Default for RailAlarmGeometry {
    fn default() -> Self {
        Self {
            shape: RailShape::Side,
            rail: Rect::NOTHING,
            band: Rect::NOTHING,
            band_full: Rect::NOTHING,
            main: Rect::NOTHING,
            main_laid: Rect::NOTHING,
            panel: Rect::NOTHING,
            level: Rect::NOTHING,
            ack: Rect::NOTHING,
            back: Rect::NOTHING,
            destinations: [Rect::NOTHING; MAX_RAIL_DESTINATIONS],
            count: 0,
        }
    }
}

impl RailAlarmGeometry {
    /// The destination buttons, in rail order.
    #[must_use]
    pub fn destinations(&self) -> &[Rect] {
        self.destinations.get(..self.count).unwrap_or(&[])
    }
}

/// What the geometry is worked out from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GeometryInput {
    /// The whole screen.
    pub(crate) screen: Rect,
    /// How many destinations the rail has.
    pub(crate) destinations: usize,
    /// The theme's minimum touch target.
    pub(crate) target: f32,
    /// `[rail_alarm] rail_width`.
    pub(crate) rail_width: f32,
    /// `[rail_alarm] band_height`.
    pub(crate) band_full: f32,
    /// The band's height this frame.
    pub(crate) band_now: f32,
    /// The band height the screens are laid out against.
    pub(crate) band_laid: f32,
    /// `[rail_alarm] panel_width`.
    pub(crate) panel_width: f32,
    /// `[rail_alarm] column_ratio`.
    pub(crate) column_ratio: f32,
}

/// The arrangement `screen`'s proportions call for.
#[must_use]
pub(crate) fn shape_of(screen: Rect) -> RailShape {
    let (w, h) = (screen.width(), screen.height());
    if h > w * TABS_ASPECT {
        RailShape::Tabs
    } else if w >= h * COLUMN_ASPECT {
        RailShape::Column
    } else {
        RailShape::Side
    }
}

/// Lay the structure out.
#[must_use]
pub(crate) fn compute(input: &GeometryInput) -> RailAlarmGeometry {
    let screen = input.screen;
    let target = input.target.max(1.0);
    let shape = shape_of(screen);
    // A band is never thinner than a touch target with its margins, nor taller than a third.
    let full = input
        .band_full
        .max(target + BAND_PAD)
        .min((screen.height() / 3.0).max(target));
    let heights = BandHeights {
        full,
        now: input.band_now.max(0.0).min(full),
        laid: input.band_laid.max(0.0).min(full),
    };
    let mut out = RailAlarmGeometry {
        shape,
        count: input.destinations.min(MAX_RAIL_DESTINATIONS),
        ..RailAlarmGeometry::default()
    };
    match shape {
        RailShape::Side => side(&mut out, input, target, heights),
        RailShape::Column => column(&mut out, input, target),
        RailShape::Tabs => tabs(&mut out, input, target, heights),
    }
    place_buttons(&mut out, target);
    out.back = Rect::from_min_size(
        out.main_laid.min,
        vec2(BACK.x.max(target), BACK.y.max(target)),
    );
    out
}

/// The band's three heights: at its fullest, this frame, and the one the screens are laid
/// out against.
#[derive(Clone, Copy)]
struct BandHeights {
    full: f32,
    now: f32,
    laid: f32,
}

/// A panel docked at the main area's leading edge, as tall as the main area.
fn side_panel(main: Rect, width: f32, target: f32) -> Rect {
    let width = width.min(main.width() - target).max(target * 4.0);
    Rect::from_min_max(
        main.min,
        pos2((main.min.x + width).min(main.max.x), main.max.y),
    )
}

/// The rail down the left, the band along the bottom beside it.
fn side(out: &mut RailAlarmGeometry, input: &GeometryInput, target: f32, band: BandHeights) {
    let screen = input.screen;
    let w = screen.width();
    // The rail narrows with the panel, down to a button and its margins.
    let rail_w = (input.rail_width * (w / REFERENCE_WIDTH).min(1.0))
        .max(target + 16.0)
        .min(w * 0.25);
    let rail = Rect::from_min_max(screen.min, pos2(screen.min.x + rail_w, screen.max.y));
    let band_at =
        |height: f32| Rect::from_min_max(pos2(rail.max.x, screen.max.y - height), screen.max);
    let main_above = |height: f32| {
        Rect::from_min_max(
            pos2(rail.max.x, screen.min.y),
            pos2(screen.max.x, screen.max.y - height),
        )
    };
    out.rail = rail;
    out.band = band_at(band.now);
    out.band_full = band_at(band.full);
    out.main = main_above(band.now);
    out.main_laid = main_above(band.laid);
    out.panel = side_panel(out.main, input.panel_width, target);
    out.ack = side_ack(out.band_full, target);
}

/// The band as a column down the right, the main area in the middle.
fn column(out: &mut RailAlarmGeometry, input: &GeometryInput, target: f32) {
    let screen = input.screen;
    let w = screen.width();
    let rail_w = input.rail_width.min(w * 0.1).max(target + 16.0);
    let width = (w * input.column_ratio).max(target * 5.0).min(w * 0.4);
    out.rail = Rect::from_min_max(screen.min, pos2(screen.min.x + rail_w, screen.max.y));
    out.band = Rect::from_min_max(pos2(screen.max.x - width, screen.min.y), screen.max);
    out.band_full = out.band;
    out.main = Rect::from_min_max(
        pos2(out.rail.max.x, screen.min.y),
        pos2(out.band.min.x, screen.max.y),
    );
    out.main_laid = out.main;
    out.panel = side_panel(out.main, input.panel_width, target);
    let ack_h = ACK.y.max(target);
    out.ack = Rect::from_min_max(
        pos2(out.band.min.x + BAND_PAD, out.band.max.y - BAND_PAD - ack_h),
        pos2(out.band.max.x - BAND_PAD, out.band.max.y - BAND_PAD),
    );
}

/// The rail as a tab row along the bottom, the band directly above it, the panel rising
/// from the main area's foot.
fn tabs(out: &mut RailAlarmGeometry, input: &GeometryInput, target: f32, band: BandHeights) {
    let screen = input.screen;
    let row = (target * TAB_ROW).min(screen.height() / 4.0).max(target);
    let rail = Rect::from_min_max(pos2(screen.min.x, screen.max.y - row), screen.max);
    let band_at = |height: f32| {
        Rect::from_min_max(
            pos2(screen.min.x, rail.min.y - height),
            pos2(screen.max.x, rail.min.y),
        )
    };
    let main_above =
        |height: f32| Rect::from_min_max(screen.min, pos2(screen.max.x, rail.min.y - height));
    out.rail = rail;
    out.band = band_at(band.now);
    out.band_full = band_at(band.full);
    out.main = main_above(band.now);
    out.main_laid = main_above(band.laid);
    let panel_h = (target * RISING_PANEL).min(out.main.height());
    out.panel = Rect::from_min_max(pos2(out.main.min.x, out.main.max.y - panel_h), out.main.max);
    out.ack = side_ack(out.band_full, target);
}

/// The acknowledge button at the trailing end of a band lying along the bottom.
fn side_ack(band_full: Rect, target: f32) -> Rect {
    let height = (band_full.height() - BAND_PAD * 2.0)
        .max(target)
        .min(ACK.y.max(target));
    let width = ACK
        .x
        .max(target * 2.0)
        .min(band_full.width() / 3.0)
        .max(target);
    Rect::from_center_size(
        pos2(
            band_full.max.x - BAND_PAD - width / 2.0,
            band_full.center().y,
        ),
        vec2(width, height),
    )
}

/// The destination buttons and the level button, inside `out.rail`.
fn place_buttons(out: &mut RailAlarmGeometry, target: f32) {
    let rail = out.rail;
    let count = out.count;
    // The destinations and the level button share the rail.
    #[allow(clippy::cast_precision_loss)] // At most seven buttons.
    let slots = count.saturating_add(1) as f32;
    if out.shape == RailShape::Tabs {
        let cell = rail.width() / slots;
        let inset = vec2(
            ((cell - target) / 2.0).clamp(0.0, 3.0),
            ((rail.height() - target) / 2.0).clamp(0.0, 6.0),
        );
        for (i, slot) in out.destinations.iter_mut().take(count).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let x = rail.min.x + cell * i as f32;
            *slot =
                Rect::from_min_size(pos2(x, rail.min.y), vec2(cell, rail.height())).shrink2(inset);
        }
        out.level = Rect::from_min_size(
            pos2(rail.max.x - cell, rail.min.y),
            vec2(cell, rail.height()),
        )
        .shrink2(inset);
        return;
    }
    let width = BUTTON
        .x
        .min(rail.width() - 8.0)
        .max(target.min(rail.width()));
    let gap = BUTTON_GAP
        .min((rail.height() - slots * target) / (slots + 1.0))
        .max(2.0);
    let height = BUTTON
        .y
        .min((rail.height() - (slots + 1.0) * gap) / slots)
        .max(target);
    let x = rail.center().x - width / 2.0;
    for (i, slot) in out.destinations.iter_mut().take(count).enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y = rail.min.y + gap + (height + gap) * i as f32;
        *slot = Rect::from_min_size(pos2(x, y), vec2(width, height));
    }
    out.level = Rect::from_min_size(pos2(x, rail.max.y - gap - height), vec2(width, height));
}

#[cfg(test)]
mod tests {
    use super::{compute, GeometryInput, RailAlarmGeometry, RailShape};
    use egui::{pos2, Rect};

    fn at(w: f32, h: f32, band: f32) -> RailAlarmGeometry {
        compute(&GeometryInput {
            screen: Rect::from_min_max(pos2(0.0, 0.0), pos2(w, h)),
            destinations: 5,
            target: 48.0,
            rail_width: 120.0,
            band_full: 84.0,
            band_now: band,
            band_laid: band,
            panel_width: 300.0,
            column_ratio: 0.2,
        })
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn the_reference_panel_matches_the_stated_numbers() {
        let g = at(1024.0, 600.0, 84.0);
        assert_eq!(g.shape, RailShape::Side);
        assert!(close(g.rail.width(), 120.0) && close(g.rail.height(), 600.0));
        assert!(close(g.band.min.x, 120.0) && close(g.band.height(), 84.0));
        assert!(close(g.main.width(), 904.0) && close(g.main.height(), 516.0));
        assert!(close(g.panel.width(), 300.0) && close(g.panel.height(), 516.0));
        assert!(close(g.panel.min.x, 120.0));
        assert!(close(g.ack.height(), 56.0));
        let strip = at(1024.0, 600.0, 40.0);
        assert!(close(strip.main.height(), 560.0));
        // The acknowledge button is where it was: only the band's height moved.
        assert_eq!(strip.ack, g.ack);
    }

    #[test]
    fn each_proportion_gets_its_shape() {
        assert_eq!(at(480.0, 800.0, 84.0).shape, RailShape::Tabs);
        assert_eq!(at(720.0, 720.0, 84.0).shape, RailShape::Side);
        assert_eq!(at(1920.0, 480.0, 84.0).shape, RailShape::Column);
        // Narrower on the square panel, but still a rail.
        let square = at(720.0, 720.0, 84.0);
        assert!(square.rail.width() < 120.0 && square.rail.width() >= 64.0);
        // The column is a fifth of the very wide panel.
        let wide = at(1920.0, 480.0, 84.0);
        assert!(close(wide.band.width(), 384.0) && close(wide.band.height(), 480.0));
        assert!(wide.main.min.x >= wide.rail.max.x && wide.main.max.x <= wide.band.min.x);
        // The tab row is at the bottom with the band directly above it.
        let tall = at(480.0, 800.0, 84.0);
        assert!(close(tall.rail.max.y, 800.0) && close(tall.band.max.y, tall.rail.min.y));
        assert!(close(tall.panel.max.y, tall.main.max.y));
    }
}
