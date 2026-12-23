//! The measured contrast audit of the two fixed-mode presets, and the proof that the three
//! earlier presets are drawn with the tokens they always had.
//!
//! Every pair below is one the crates actually draw: a text role on a ground it is laid on, or a
//! boundary on the surface it bounds. Composite grounds (a selection pill, a button's translucent
//! face, a status card's tint, a pressed row) are composited the way the paint code does it and
//! then measured, rather than assumed to be their base role.
//!
//! Run with `--nocapture` for the table.

use super::{contrast, ColorRole, ControlSpec, ElevationSpec, Palette, Preset, Theme};
use crate::unit::Scale;
use egui::Color32;

/// One line of the table on stdout (shown with `--nocapture`). Written through `io::Write`
/// rather than `println!`, which the workspace's lints keep out of the crates.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

/// The theme a preset resolves to at the identity scale, with its own tokens.
fn theme_of(preset: Preset) -> Theme {
    let dark = preset.fixed_mode().unwrap_or(true);
    Theme {
        palette: Palette::preset(preset, dark),
        dark,
        control: preset.control_spec().resolve(&Scale::identity()),
        elevation: preset.elevation_spec().resolve(&Scale::identity()),
        ..Theme::dark()
    }
}

/// Every ground text is laid on: the three surfaces, and each composite the widgets and the shell
/// build over them.
fn grounds(theme: &Theme) -> Vec<(String, Color32)> {
    let c = |role| theme.color(role);
    let a = theme.control.fill_alpha;
    let mut out = Vec::new();
    for (name, base) in [
        ("Background", c(ColorRole::Background)),
        ("Surface", c(ColorRole::Surface)),
        ("SurfaceVariant", c(ColorRole::SurfaceVariant)),
    ] {
        out.push((name.to_owned(), base));
        // `selection_shapes`: the accent at `fill_alpha` under a selected row.
        out.push((
            format!("selection pill on {name}"),
            base.blend(c(ColorRole::Primary).gamma_multiply(a)),
        ));
        // `ButtonKind::Normal` / `Danger`, a chip at rest, the wheel's window.
        out.push((
            format!("translucent face on {name}"),
            base.blend(c(ColorRole::OnSurface).gamma_multiply(a)),
        ));
        // A pressed row or key.
        out.push((
            format!("pressed on {name}"),
            base.blend(c(ColorRole::Pressed)),
        ));
    }
    // `layout::status_card`: the card's tone laid 22 % into `SurfaceVariant`.
    for role in [
        ColorRole::Primary,
        ColorRole::Success,
        ColorRole::Warning,
        ColorRole::Danger,
    ] {
        out.push((
            format!("status card tinted {role:?}"),
            c(ColorRole::SurfaceVariant).lerp_to_gamma(c(role), 0.22),
        ));
    }
    out
}

/// One measured row of the audit.
struct Row {
    what: String,
    on: String,
    ratio: f32,
    floor: f32,
}

/// Measure every text pair and every boundary pair `preset` draws.
#[expect(
    clippy::too_many_lines,
    reason = "one table: a row for every pair the crates draw"
)]
fn audit(preset: Preset, text_floor: f32) -> Vec<Row> {
    let theme = theme_of(preset);
    let c = |role| theme.color(role);
    let mut rows = Vec::new();
    let mut push = |what: &str, on: &str, fg: Color32, bg: Color32, floor: f32| {
        rows.push(Row {
            what: what.to_owned(),
            on: on.to_owned(),
            ratio: contrast(fg, bg),
            floor,
        });
    };
    let grounds = grounds(&theme);
    for (name, ground) in &grounds {
        push(
            "text OnSurface",
            name,
            c(ColorRole::OnSurface),
            *ground,
            text_floor,
        );
        // No `Muted` line is laid on a selection pill (a rail row is a title only). On a pressed
        // row and on a tinted status card the quiet line goes through `Theme::text_on`.
        if name.starts_with("selection pill") {
            continue;
        }
        let quiet = if name.starts_with("pressed") || name.starts_with("status card") {
            theme.text_on(ColorRole::Muted, *ground)
        } else {
            c(ColorRole::Muted)
        };
        push("text Muted", name, quiet, *ground, text_floor);
    }
    let plain = [
        ("Background", c(ColorRole::Background)),
        ("Surface", c(ColorRole::Surface)),
        ("SurfaceVariant", c(ColorRole::SurfaceVariant)),
    ];
    for (name, ground) in plain {
        // Words set in a verdict's role (a refusal, a meter's read-out, a danger button's label)
        // go through `Theme::status_text`.
        for role in [ColorRole::Danger, ColorRole::Warning, ColorRole::Success] {
            push(
                &format!("status words {role:?}"),
                name,
                theme.status_text(role),
                ground,
                text_floor,
            );
            // The same roles as a graphic: a status mark, a level icon, an accent bar, an edge.
            push(&format!("mark {role:?}"), name, c(role), ground, 3.0);
        }
        // The accent as words (the shade's "Clear all", a `Tint` rail row).
        push(
            "text Primary",
            name,
            c(ColorRole::Primary),
            ground,
            text_floor,
        );
        push(
            "edge ControlEdge",
            name,
            c(ColorRole::ControlEdge),
            ground,
            3.0,
        );
        push("focus ring", name, c(ColorRole::Focus), ground, 3.0);
        push(
            "selected fill Primary",
            name,
            c(ColorRole::Primary),
            ground,
            3.0,
        );
        // A resting field's frame, as `Theme::egui_style` and a widget ask for it.
        push("field frame", name, theme.boundary(ground), ground, 3.0);
        if theme.control.surface_edge > 0.0 {
            // Where a filled surface is outlined, the outline is a boundary and is held to one.
            push("outline Outline", name, c(ColorRole::Outline), ground, 3.0);
        }
    }
    // Text on a filled face.
    push(
        "text OnPrimary",
        "Primary",
        c(ColorRole::OnPrimary),
        c(ColorRole::Primary),
        text_floor,
    );
    // `CountBadge`: `Surface` digits on a `Danger` plate, `OnPrimary` on a `Primary` one; the
    // status bar's unread plate sets `OnPrimary` on `Danger`.
    push(
        "badge digits Surface",
        "Danger",
        c(ColorRole::Surface),
        c(ColorRole::Danger),
        4.5,
    );
    push(
        "unread digits OnPrimary",
        "Danger",
        c(ColorRole::OnPrimary),
        c(ColorRole::Danger),
        4.5,
    );
    // A lamp's mark: `Surface` knocked out of each lit fill.
    for role in [ColorRole::Success, ColorRole::Warning, ColorRole::Danger] {
        push(
            "lamp mark Surface",
            &format!("{role:?}"),
            c(ColorRole::Surface),
            c(role),
            3.0,
        );
    }
    // A keyboard key on the keyboard's ground: told by its face, or by the rim
    // `paint_control_edge` gives a face that does not stand off — then the rim is the boundary,
    // against the ground outside it and the face inside it.
    let (face, board) = (c(ColorRole::SurfaceVariant), c(ColorRole::Surface));
    let rimmed = theme.control.edge_floor > 0.0
        && contrast(face, board) < theme.control.edge_floor
        && !(theme.control.surface_edge > 0.0
            && contrast(c(ColorRole::Outline), board) >= theme.control.edge_floor);
    if rimmed {
        let rim = c(ColorRole::ControlEdge);
        push("key rim", "keyboard ground", rim, board, 3.0);
        push("key rim", "key face", rim, face, 3.0);
    } else if theme.control.surface_edge > 0.0 {
        push(
            "key outline",
            "keyboard ground",
            c(ColorRole::Outline),
            board,
            3.0,
        );
    } else {
        push("key face", "keyboard ground", face, board, 3.0);
    }
    // The off switch: its knob on the quiet face, and that face's edge on the card.
    let knob = c(ColorRole::Muted);
    push(
        "switch off knob",
        "quiet fill",
        knob,
        theme.quiet_fill(knob, 3.0),
        3.0,
    );
    rows
}

/// Print the table and return the rows under their floor.
fn report(preset: Preset, rows: &[Row]) -> Vec<String> {
    say!("\n{} — measured WCAG contrast", preset.as_str());
    say!("{:<28} {:<38} {:>7} {:>6}", "what", "on", "ratio", "floor");
    let mut failed = Vec::new();
    for row in rows {
        let ok = row.ratio >= row.floor;
        say!(
            "{:<28} {:<38} {:>7.2} {:>6.1}{}",
            row.what,
            row.on,
            row.ratio,
            row.floor,
            if ok { "" } else { "  FAIL" }
        );
        if !ok {
            failed.push(format!(
                "{} on {}: {:.2} < {}",
                row.what, row.on, row.ratio, row.floor
            ));
        }
    }
    failed
}

/// What the floors do not cover, measured and printed so the exemption is a number and not a
/// silence: disabled text (one `disabled_alpha` over every colour of a disabled control), and —
/// in Signal — `Outline` as a divider or a card's rim, which bounds no control there (a field's
/// frame and a key are held to 3:1 above).
fn exemptions(preset: Preset) {
    let theme = theme_of(preset);
    let c = |role| theme.color(role);
    let a = theme.control.disabled_alpha;
    say!("{} — exempt, listed", preset.as_str());
    for (name, ground) in [
        ("Surface", c(ColorRole::Surface)),
        ("SurfaceVariant", c(ColorRole::SurfaceVariant)),
    ] {
        for role in [ColorRole::OnSurface, ColorRole::Muted] {
            let ink = ground.blend(c(role).gamma_multiply(a));
            say!(
                "{:<28} {:<38} {:>7.2}",
                format!("disabled text {role:?}"),
                name,
                contrast(ink, ground)
            );
        }
        say!(
            "{:<28} {:<38} {:>7.2}",
            "divider Outline",
            name,
            contrast(c(ColorRole::Outline), ground)
        );
    }
}

/// **Contrast: 7:1 for every text role on every ground it is drawn on, 3:1 for every boundary,
/// focus ring and status graphic.**
#[test]
fn contrast_clears_seven_to_one_for_text_and_three_for_edges() {
    let rows = audit(Preset::Contrast, 7.0);
    let failed = report(Preset::Contrast, &rows);
    exemptions(Preset::Contrast);
    assert!(failed.is_empty(), "{failed:#?}");
}

/// **Signal: 4.5:1 for every text role on every ground it is drawn on, 3:1 for control edges,
/// the focus ring and status graphics.**
#[test]
fn signal_clears_four_and_a_half_for_text_and_three_for_edges() {
    let rows = audit(Preset::Signal, 4.5);
    let failed = report(Preset::Signal, &rows);
    exemptions(Preset::Signal);
    assert!(failed.is_empty(), "{failed:#?}");
}

/// **The three earlier presets are drawn with the tokens they always had.** Everything the two
/// new presets needed is a token whose default is the old constant, so for Base, Abyss and Linen
/// nothing may have moved: the specs are the defaults, no status mark and no surface edge is
/// drawn, a rule is 1 du, a drum fades to 0.15, and the quiet fill is `Outline` — the role an off
/// switch and an unfilled track always used.
#[test]
fn the_earlier_presets_keep_their_tokens() {
    let identity = Scale::identity();
    let default_control = ControlSpec::default().resolve(&identity);
    let default_elevation = ElevationSpec::default().resolve(&identity);
    for preset in [Preset::Base, Preset::Abyss, Preset::Linen] {
        let name = preset.as_str();
        assert_eq!(preset.fixed_mode(), None, "{name}");
        assert_eq!(
            preset.control_spec().resolve(&identity),
            default_control,
            "{name}"
        );
        assert_eq!(
            preset.elevation_spec().resolve(&identity),
            default_elevation,
            "{name}"
        );
        assert!(!default_control.status_marks, "{name}");
        assert!(default_control.surface_edge.abs() < f32::EPSILON, "{name}");
        assert!(
            (default_control.stroke_rule - 1.0).abs() < f32::EPSILON,
            "{name}"
        );
        assert!(
            (default_control.fade_floor - 0.15).abs() < f32::EPSILON,
            "{name}"
        );
        for dark in [true, false] {
            let theme = Theme {
                palette: Palette::preset(preset, dark),
                dark,
                ..Theme::dark()
            };
            let outline = theme.color(ColorRole::Outline);
            for (ink, floor) in [(ColorRole::Muted, 3.0), (ColorRole::Primary, 1.5)] {
                assert_eq!(
                    theme.quiet_fill(theme.color(ink), floor),
                    outline,
                    "{name} dark={dark}: the quiet fill under {ink:?} moved off `Outline`"
                );
            }
            // Words in a verdict's role keep the role's colour.
            for role in [ColorRole::Danger, ColorRole::Warning, ColorRole::Success] {
                assert_eq!(
                    theme.status_text(role),
                    theme.color(role),
                    "{name} {role:?}"
                );
            }
        }
    }
}

/// **Selected and unselected differ in lightness, not only in hue**, in every preset: the filled
/// face of a selected control (`Primary`) against each face an unselected one can have, measured
/// as luminance contrast — which is what is left after a greyscale mapping.
#[test]
fn selected_and_unselected_faces_differ_in_greyscale() {
    for &preset in Preset::ALL {
        for dark in [true, false] {
            let theme = Theme {
                palette: Palette::preset(preset, dark),
                dark,
                control: preset.control_spec().resolve(&Scale::identity()),
                ..Theme::dark()
            };
            let on = theme.color(ColorRole::Primary);
            for (what, off, floor) in [
                // A filled control (checkbox, radio, chip, segment, key) against the face an
                // unfilled one shows: the fill is the whole carrier, so it is held to 3:1.
                ("card", theme.color(ColorRole::SurfaceVariant), 3.0),
                ("page", theme.color(ColorRole::Surface), 3.0),
                // A switch also moves its knob across the track and drops its edge, so its two
                // faces only have to be a lightness step apart, not a boundary.
                (
                    "off switch",
                    theme.quiet_fill(theme.color(ColorRole::Muted), 3.0),
                    1.5,
                ),
            ] {
                // WCAG contrast is a ratio of relative luminances: the greyscale measure.
                let got = contrast(on, off);
                assert!(
                    got >= floor,
                    "{} dark={dark}: selected vs {what} measures {got:.2} in greyscale",
                    preset.as_str()
                );
            }
        }
    }
}

/// The two fixed-mode presets are the same palette whichever mode is asked for, and name their
/// one mode.
#[test]
fn a_fixed_mode_preset_has_one_palette() {
    for (preset, dark) in [(Preset::Signal, true), (Preset::Contrast, false)] {
        assert_eq!(preset.fixed_mode(), Some(dark));
        assert_eq!(
            Palette::preset(preset, true),
            Palette::preset(preset, false)
        );
        assert_eq!(Preset::parse(preset.as_str()), Some(preset));
    }
    // Contrast's boundaries are at least 2 du and its statuses carry a shape; Signal's differ in three ratios.
    let contrast_control = Preset::Contrast.control_spec().resolve(&Scale::identity());
    assert!(contrast_control.stroke_hairline >= 2.0);
    assert!(contrast_control.stroke_edge >= 2.0);
    assert!((contrast_control.stroke_rule - 2.0).abs() < f32::EPSILON);
    assert!(contrast_control.status_marks);
    assert!(contrast_control.surface_edge >= 2.0);
    // Signal differs from the default tokens in three ratios and nothing else.
    let signal = Preset::Signal.control_spec().resolve(&Scale::identity());
    let default = ControlSpec::default().resolve(&Scale::identity());
    assert!((signal.fill_alpha - 0.06).abs() < f32::EPSILON);
    assert!((signal.text_floor - 4.5).abs() < f32::EPSILON);
    assert!((signal.edge_floor - 3.0).abs() < f32::EPSILON);
    assert!((contrast_control.edge_floor - 3.0).abs() < f32::EPSILON);
    assert_eq!(
        super::ControlMetrics {
            fill_alpha: default.fill_alpha,
            text_floor: default.text_floor,
            edge_floor: default.edge_floor,
            ..signal
        },
        default
    );
    // Contrast separates nothing with a shadow: every level is an outline and no cast.
    let theme = theme_of(Preset::Contrast);
    for level in [super::Elevation::Raised, super::Elevation::Floating] {
        let ink = theme.elevate(level);
        assert_eq!(ink.shadow, egui::epaint::Shadow::NONE, "{level:?}");
        assert!(ink.rim.width >= 2.0, "{level:?}");
        assert_eq!(ink.rim.color, theme.color(ColorRole::Outline), "{level:?}");
    }
}

/// What `paint_control_edge` lays over a key's face on the keyboard's ground: how many strokes,
/// and in which colour.
fn key_rims(preset: Preset) -> Vec<Color32> {
    fn walk(shape: &egui::Shape, out: &mut Vec<Color32>) {
        match shape {
            egui::Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
            egui::Shape::Rect(rect) if rect.stroke.width > 0.0 => out.push(rect.stroke.color),
            _ => {}
        }
    }
    let theme = theme_of(preset);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(egui::LayerId::background());
        super::paint_control_edge(
            &painter,
            &theme,
            egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(60.0, 40.0)),
            4.0,
            (
                theme.color(ColorRole::SurfaceVariant),
                theme.color(ColorRole::Surface),
            ),
            crate::kernel::SecurityContext::public(),
        );
    });
    let mut rims = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut rims);
    }
    output.textures_delta.clear();
    rims
}

/// **Signal draws a resting control's boundary where it can be seen.** A field's frame is
/// `ControlEdge` rather than the 1.4:1 `Outline`, and a key whose face is 1.19:1 off the
/// keyboard gets a `ControlEdge` rim. The earlier presets draw what they always did, and
/// Contrast, whose black outline already bounds every face, adds nothing.
#[test]
fn a_resting_controls_boundary_clears_the_edge_floor() {
    let signal = theme_of(Preset::Signal);
    let edge = signal.color(ColorRole::ControlEdge);
    assert_eq!(
        signal.egui_style().visuals.widgets.inactive.bg_stroke.color,
        edge
    );
    assert_eq!(key_rims(Preset::Signal), vec![edge]);
    for preset in [Preset::Base, Preset::Abyss, Preset::Linen] {
        for dark in [false, true] {
            let mut theme = theme_of(preset);
            theme.dark = dark;
            theme.palette = Palette::preset(preset, dark);
            assert_eq!(
                theme.egui_style().visuals.widgets.inactive.bg_stroke.color,
                theme.color(ColorRole::Outline),
                "{preset:?} keeps its field frame"
            );
        }
        assert_eq!(key_rims(preset), Vec::new(), "{preset:?} rims no key");
    }
    let contrast = theme_of(Preset::Contrast);
    assert_eq!(
        contrast
            .egui_style()
            .visuals
            .widgets
            .inactive
            .bg_stroke
            .color,
        contrast.color(ColorRole::Outline)
    );
    assert_eq!(key_rims(Preset::Contrast), Vec::new());
}

/// **The four theme painters go through the kernel on every call.** Under a policy that is
/// revoked after its callback has begun they add no shape and the status painters answer `false`; under a live one, with the
/// same arguments, each paints. A caller cannot reach the painter's body with a context the
/// live policy does not admit.
#[test]
fn the_theme_painters_draw_nothing_under_a_revoked_policy() {
    use crate::kernel::{restrict, Callback, Policy, SecurityContext};
    use std::cell::Cell;

    let theme = theme_of(Preset::Contrast);
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(60.0, 40.0));
    let faces = (
        theme.color(ColorRole::SurfaceVariant),
        theme.color(ColorRole::Surface),
    );
    // Signal's key rim is the case in which `paint_control_edge` paints.
    let signal = theme_of(Preset::Signal);
    let signal_faces = (
        signal.color(ColorRole::SurfaceVariant),
        signal.color(ColorRole::Surface),
    );
    let live = Cell::new(true);
    // The policy is live when its callback is entered; `revoke` withdraws it before the painters
    // are called, so only their own check stands between the call and the paint.
    let run = |revoke: bool| {
        live.set(true);
        let ctx = egui::Context::default();
        let mut answers = (false, false);
        let entered = Cell::new(false);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            let check = || live.get();
            restrict(
                &Policy::new(&check),
                (),
                Callback::new(|()| {
                    entered.set(true);
                    live.set(!revoke);
                    let public = SecurityContext::public();
                    answers.0 = super::paint_status_mark(
                        &painter,
                        &theme,
                        rect,
                        super::Status::Danger,
                        1.0,
                        public,
                    );
                    answers.1 = super::paint_status_plate(
                        &painter,
                        &theme,
                        rect,
                        super::Status::Warning,
                        1.0,
                        public,
                    );
                    super::paint_surface_edge(&painter, &theme, rect, 4.0, 1.0, public);
                    super::paint_control_edge(&painter, &signal, rect, 4.0, signal_faces, public);
                    super::paint_control_edge(&painter, &theme, rect, 4.0, faces, public);
                }),
            );
        });
        output.textures_delta.clear();
        assert!(entered.get(), "the callback ran");
        (answers, output.shapes.len())
    };
    let (answers, shapes) = run(false);
    assert_eq!(answers, (true, true));
    assert_eq!(shapes, 4, "mark, plate, surface edge and Signal's key rim");
    let (answers, shapes) = run(true);
    assert_eq!(answers, (false, false));
    assert_eq!(shapes, 0, "a revoked policy admits no painter");
}
