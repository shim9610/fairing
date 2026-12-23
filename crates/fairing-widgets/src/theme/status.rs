//! Status marks — the shape a status carries so that colour is never its only channel.
//!
//! One helper, [`paint_status_mark`], draws the four shapes, and one token,
//! [`ControlMetrics::status_marks`](super::ControlMetrics::status_marks), decides whether a theme
//! wants them. Every place the crates show a status asks the helper rather than drawing a shape of
//! its own, so the vocabulary is the same on a toast, a lamp, a badge and a validation line:
//!
//! | [`Status`] | Shape |
//! |---|---|
//! | [`Danger`](Status::Danger) | a filled diamond |
//! | [`Warning`](Status::Warning) | a filled triangle, point up |
//! | [`Ok`](Status::Ok) | a check in a filled circle |
//! | [`Inactive`](Status::Inactive) | a hollow ring |

use super::{ColorRole, Theme};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// What a status display says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Nominal, done, saved.
    Ok,
    /// Attention.
    Warning,
    /// A fault, a refusal, a failure.
    Danger,
    /// Not lit, no reading, switched off.
    Inactive,
}

impl Status {
    /// The colour role the status is drawn in.
    #[must_use]
    pub const fn role(self) -> ColorRole {
        match self {
            Self::Ok => ColorRole::Success,
            Self::Warning => ColorRole::Warning,
            Self::Danger => ColorRole::Danger,
            Self::Inactive => ColorRole::ControlEdge,
        }
    }

    /// The status a colour role stands for, or `None` for a role that is not a verdict
    /// (`Primary`, `OnSurface`, …).
    #[must_use]
    pub const fn of_role(role: ColorRole) -> Option<Self> {
        match role {
            ColorRole::Success => Some(Self::Ok),
            ColorRole::Warning => Some(Self::Warning),
            ColorRole::Danger => Some(Self::Danger),
            _ => None,
        }
    }
}

impl Theme {
    /// Whether this theme draws a status with a shape as well as a colour
    /// ([`ControlMetrics::status_marks`](super::ControlMetrics::status_marks)).
    ///
    /// A caller that has to make room for the mark asks this; one that only paints calls
    /// [`paint_status_mark`], which checks it itself.
    #[must_use]
    pub fn status_marks(&self) -> bool {
        self.control.status_marks
    }
}

impl Theme {
    /// The fill of a **quiet face that carries `ink`** — an off switch's track under its knob, an
    /// unfilled progress track beside its fill.
    ///
    /// That face is `Outline`, and stays `Outline` wherever `ink` reads on it. In a palette
    /// whose `Outline` is as strong as its inks — a high-contrast one draws outlines in the text
    /// colour — the ink would vanish into the face, so the face is `SurfaceVariant` instead and
    /// the control's own edge is what bounds it: hollow where it was quiet.
    ///
    /// `floor` is how well `ink` has to read on the face: 3 for a mark that is the control's
    /// state (a knob), less for a fill that only has to be told from its track.
    #[must_use]
    pub fn quiet_fill(&self, ink: Color32, floor: f32) -> Color32 {
        let outline = self.color(ColorRole::Outline);
        if super::contrast(ink, outline) >= floor {
            outline
        } else {
            self.color(ColorRole::SurfaceVariant)
        }
    }
}

impl Theme {
    /// The colour for words in a **quiet role laid on a composite ground** — `Muted` over a tinted
    /// card, over a pressed row.
    ///
    /// The role's own colour, unless the theme sets a
    /// [`text_floor`](super::ControlMetrics::text_floor) and the role measures under it against
    /// `ground`: then `OnSurface`. With the default floor of `0` this is `self.color(role)`.
    #[must_use]
    pub fn text_on(&self, role: ColorRole, ground: Color32) -> Color32 {
        let ink = self.color(role);
        let floor = self.control.text_floor;
        if floor > 0.0 && super::contrast(ink, ground) < floor {
            self.color(ColorRole::OnSurface)
        } else {
            ink
        }
    }

    /// The colour for the **boundary of a resting control lying on `ground`** — a field's frame.
    ///
    /// `Outline`, unless the theme sets an [`edge_floor`](super::ControlMetrics::edge_floor) and
    /// `Outline` measures under it against `ground`: then `ControlEdge`. With the default floor
    /// of `0` this is `self.color(ColorRole::Outline)`.
    #[must_use]
    pub fn boundary(&self, ground: Color32) -> Color32 {
        let outline = self.color(ColorRole::Outline);
        let floor = self.control.edge_floor;
        if floor > 0.0 && super::contrast(outline, ground) < floor {
            self.color(ColorRole::ControlEdge)
        } else {
            outline
        }
    }

    /// The colour for **words** set in `role`.
    ///
    /// That is the role's own colour — a refusal is red, a warning amber — except in a theme with
    /// status marks ([`Theme::status_marks`]), where a verdict's role (`Success`, `Warning`,
    /// `Danger`) gives `OnSurface`: there the hue is on the shape beside the words, which is held
    /// to the 3:1 of a graphic, and the words themselves stay at the contrast of body text, which
    /// a saturated hue cannot reach on a pale ground.
    #[must_use]
    pub fn status_text(&self, role: ColorRole) -> Color32 {
        if self.status_marks() && Status::of_role(role).is_some() {
            self.color(ColorRole::OnSurface)
        } else {
            self.color(role)
        }
    }
}

/// How far the triangle's and the diamond's corners are pulled in from the box, as a fraction of
/// its side, so the three filled shapes carry about the same ink as the circle.
const SHAPE_INSET: f32 = 0.02;
/// The tick's extent inside the circle, as a fraction of the box's side.
const TICK_SPAN: f32 = 0.50;
/// The tick's stroke, as a fraction of the box's side.
const TICK_STROKE: f32 = 0.13;
/// The hollow ring's stroke is the control edge, but never more than this fraction of the side.
const RING_MAX: f32 = 0.2;

/// Paint `status`'s shape inside the square `rect`, in the status's own role colour faded by
/// `alpha`. **Paints nothing and returns `false` unless the theme asks for status marks**
/// ([`Theme::status_marks`]), so a caller can route every status through this without a branch of
/// its own and an existing theme draws exactly what it drew.
///
/// `rect` is the mark's outer extent; a non-square rect uses its shorter side, centred.
#[expect(
    clippy::must_use_candidate,
    reason = "a caller with nothing else to draw in its place ignores the answer"
)]
pub fn paint_status_mark(
    painter: &Painter,
    theme: &Theme,
    rect: Rect,
    status: Status,
    alpha: f32,
    security: crate::kernel::SecurityContext<'_>,
) -> bool {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        paint_status_mark_approved(painter, theme, rect, status, alpha)
    })
    .unwrap_or_default()
}

/// The painting of [`paint_status_mark`], once the kernel has approved the call.
fn paint_status_mark_approved(
    painter: &Painter,
    theme: &Theme,
    rect: Rect,
    status: Status,
    alpha: f32,
) -> bool {
    if !theme.status_marks() {
        return false;
    }
    let side = rect.width().min(rect.height());
    if side <= 0.0 {
        return false;
    }
    let c = rect.center();
    let r = side * (0.5 - SHAPE_INSET);
    let ink = theme.color(status.role()).gamma_multiply(alpha);
    match status {
        Status::Danger => {
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x, c.y - r),
                    Pos2::new(c.x + r, c.y),
                    Pos2::new(c.x, c.y + r),
                    Pos2::new(c.x - r, c.y),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        Status::Warning => {
            // An equilateral triangle is shorter than it is wide; this one fills the box top to
            // bottom so it reads at the same size as its neighbours.
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x, c.y - r),
                    Pos2::new(c.x + r, c.y + r),
                    Pos2::new(c.x - r, c.y + r),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        Status::Ok => {
            painter.circle_filled(c, r, ink);
            let knocked = theme.color(ColorRole::Surface).gamma_multiply(alpha);
            paint_check(painter, c, side, knocked);
        }
        Status::Inactive => {
            let w = theme.control.stroke_edge.min(side * RING_MAX);
            // epaint strokes a circle outside its path, so the radius is pulled in by the whole
            // width and the ring's outer extent lands on the box.
            painter.circle_stroke(c, (r - w).max(0.0), Stroke::new(w, ink));
        }
    }
    true
}

/// Paint the **plate** a status's count or caption sits on — a badge — in the status's role
/// colour faded by `alpha`, shaped by the same vocabulary as [`paint_status_mark`]: a danger plate
/// has pointed ends (the diamond, stretched to hold its text), a warning plate is cut to a point
/// at the top, and any other plate is the round-ended pill.
///
/// **Returns `false` and paints nothing unless the theme asks for status marks**, so the caller
/// paints the pill it always painted.
#[expect(
    clippy::must_use_candidate,
    reason = "a caller with nothing else to draw in its place ignores the answer"
)]
pub fn paint_status_plate(
    painter: &Painter,
    theme: &Theme,
    rect: Rect,
    status: Status,
    alpha: f32,
    security: crate::kernel::SecurityContext<'_>,
) -> bool {
    crate::kernel::dispatch(security, crate::kernel::Primitive, |_| {
        paint_status_plate_approved(painter, theme, rect, status, alpha)
    })
    .unwrap_or_default()
}

/// The painting of [`paint_status_plate`], once the kernel has approved the call.
fn paint_status_plate_approved(
    painter: &Painter,
    theme: &Theme,
    rect: Rect,
    status: Status,
    alpha: f32,
) -> bool {
    if !theme.status_marks() {
        return false;
    }
    let ink = theme.color(status.role()).gamma_multiply(alpha);
    let (c, half) = (rect.center(), rect.height() * 0.5);
    match status {
        Status::Danger => {
            // The points stand proud of the rect by a third of its height, so the text box inside
            // keeps the width the pill gave it.
            let reach = half * PLATE_POINT;
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(rect.min.x - reach, c.y),
                    Pos2::new(rect.min.x + half * 0.5, rect.min.y - reach * 0.5),
                    Pos2::new(rect.max.x - half * 0.5, rect.min.y - reach * 0.5),
                    Pos2::new(rect.max.x + reach, c.y),
                    Pos2::new(rect.max.x - half * 0.5, rect.max.y + reach * 0.5),
                    Pos2::new(rect.min.x + half * 0.5, rect.max.y + reach * 0.5),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        Status::Warning => {
            let reach = half * PLATE_POINT;
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x, rect.min.y - reach * 2.0),
                    Pos2::new(rect.max.x + reach, rect.max.y),
                    Pos2::new(rect.min.x - reach, rect.max.y),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        Status::Ok | Status::Inactive => {
            painter.rect_filled(rect, half, ink);
        }
    }
    true
}

/// How far a danger plate's points reach past its rect, as a fraction of half its height.
const PLATE_POINT: f32 = 0.7;

/// The check inside the circle, in `color`, sized off the box's `side`.
fn paint_check(painter: &Painter, centre: Pos2, side: f32, color: Color32) {
    let span = side * TICK_SPAN;
    let at = Rect::from_center_size(centre, Vec2::splat(span));
    let point = |u: f32, v: f32| Pos2::new(at.min.x + span * u, at.min.y + span * v);
    let (start, elbow, end) = (point(0.0, 0.55), point(0.36, 0.95), point(1.0, 0.1));
    let width = side * TICK_STROKE;
    let stroke = Stroke::new(width, color);
    painter.line_segment([start, elbow], stroke);
    painter.line_segment([elbow, end], stroke);
    for joint in [start, elbow, end] {
        painter.circle_filled(joint, width * 0.5, color);
    }
}

#[cfg(test)]
mod tests {
    use super::{paint_status_mark, Status};
    use crate::theme::{ColorRole, ControlSpec, Theme};
    use crate::unit::Scale;

    /// The shapes one mark added to the painter's layer.
    fn shapes(theme: &Theme, status: Status) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(20.0, 20.0));
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("marks"));
            let painter = ui.ctx().layer_painter(layer);
            let drawn = paint_status_mark(
                &painter,
                theme,
                rect,
                status,
                1.0,
                crate::kernel::SecurityContext::public(),
            );
            assert_eq!(drawn, theme.status_marks());
            out = ui
                .ctx()
                .graphics(|g| {
                    g.get(layer)
                        .map(|list| list.all_entries().map(|e| e.shape.clone()).collect())
                })
                .unwrap_or_default();
        });
        output.textures_delta.clear();
        out
    }

    /// With the token off — every shipped theme but Contrast — the helper paints nothing, which
    /// is what lets every status display call it unconditionally.
    #[test]
    fn nothing_is_painted_unless_the_theme_asks_for_marks() {
        for status in [
            Status::Ok,
            Status::Warning,
            Status::Danger,
            Status::Inactive,
        ] {
            assert!(shapes(&Theme::light(), status).is_empty(), "{status:?}");
        }
    }

    /// Each status has a silhouette of its own: the number of corners of its outline differs, so
    /// the four are told apart with the colour taken away.
    #[test]
    fn the_four_shapes_differ_in_outline_not_only_in_colour() {
        let mut theme = Theme::light();
        theme.control = ControlSpec::high_contrast().resolve(&Scale::identity());
        let outline = |status| -> String {
            shapes(&theme, status)
                .iter()
                .map(|shape| match shape {
                    egui::Shape::Path(path) => format!("path{}", path.points.len()),
                    egui::Shape::Circle(circle) if circle.fill == egui::Color32::TRANSPARENT => {
                        "ring".to_owned()
                    }
                    egui::Shape::Circle(_) => "disc".to_owned(),
                    egui::Shape::LineSegment { .. } => "line".to_owned(),
                    other => format!("{other:?}"),
                })
                .next()
                .unwrap_or_default()
        };
        let got = [
            Status::Danger,
            Status::Warning,
            Status::Ok,
            Status::Inactive,
        ]
        .map(outline);
        assert_eq!(got, ["path4", "path3", "disc", "ring"].map(str::to_owned));
    }

    /// A role that is a verdict maps to its status and back; one that is not maps to nothing.
    #[test]
    fn a_role_round_trips_through_its_status() {
        for status in [Status::Ok, Status::Warning, Status::Danger] {
            assert_eq!(Status::of_role(status.role()), Some(status));
        }
        assert_eq!(Status::of_role(ColorRole::Primary), None);
        assert_eq!(Status::of_role(ColorRole::ControlEdge), None);
    }
}
