//! The Signal and Contrast presets, end to end through the public API: how they are chosen, the
//! one mode each is drawn in, and what a frame of each actually paints.

use fairing::notify::Level;
use fairing::settings::{keys, SettingValue};
use fairing::testing::{single_level_access, Harness};
use fairing::theme::{ElevationStyle, Palette, Preset};
use fairing::{ColorRole, Services, Shell, ShellConfig, Toast};

/// A shell built from `[theme] preset = <name>` and `[shell] theme = <mode>`.
fn from_config(preset: &str, mode: &str) -> fairing::Result<Harness> {
    let mut config: ShellConfig = single_level_access();
    config.motion.reduce = true;
    preset.clone_into(&mut config.theme.preset);
    mode.clone_into(&mut config.shell.theme);
    Harness::from_builder(move |ctx| Shell::builder(config).services(Services::null()).build(ctx))
}

/// The closed paths with `points` corners painted in exactly `fill`.
fn polygons(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32, points: usize) -> usize {
    fn walk(shape: &egui::Shape, fill: egui::Color32, points: usize) -> usize {
        match shape {
            egui::Shape::Vec(list) => list.iter().map(|s| walk(s, fill, points)).sum(),
            egui::Shape::Path(path) => {
                usize::from(path.closed && path.fill == fill && path.points.len() == points)
            }
            _ => 0,
        }
    }
    shapes.iter().map(|c| walk(&c.shape, fill, points)).sum()
}

/// `[theme] preset = "signal"` is dark and `"contrast"` light **whatever `[shell] theme` asks
/// for**, with the preset's own palette and tokens from the first frame.
#[test]
fn the_config_preset_fixes_the_mode_and_brings_its_tokens() -> fairing::Result<()> {
    for (name, preset, dark) in [
        ("signal", Preset::Signal, true),
        ("contrast", Preset::Contrast, false),
    ] {
        for asked in ["dark", "light"] {
            let mut h = from_config(name, asked)?;
            h.frames(2);
            let theme = h.shell.theme();
            assert_eq!(theme.dark, dark, "{name} asked {asked}");
            assert_eq!(
                theme.palette,
                Palette::preset(preset, dark),
                "{name} asked {asked}"
            );
            assert_eq!(
                theme.control.status_marks,
                preset == Preset::Contrast,
                "{name}: status marks"
            );
            assert_eq!(
                h.shell.settings().get(&keys::THEME_DARK.into()),
                Some(&SettingValue::Bool(dark)),
                "{name}: `theme.dark` reads as the mode on the glass"
            );
            assert_eq!(
                h.shell.settings().get(&keys::THEME_MODE_FIXED.into()),
                Some(&SettingValue::Bool(true)),
                "{name}: the fixed mode is reported"
            );
        }
    }
    Ok(())
}

/// Contrast's tokens reach the frame's theme: boundaries 2 du or wider, rules 2 du, outlines in
/// place of shadows.
#[test]
fn contrast_resolves_two_du_boundaries_and_outlined_elevation() -> fairing::Result<()> {
    let mut h = from_config("contrast", "light")?;
    h.frames(2);
    let theme = h.shell.theme();
    assert!(
        theme.control.stroke_hairline >= 2.0,
        "{}",
        theme.control.stroke_hairline
    );
    assert!(
        theme.control.stroke_edge >= 2.0,
        "{}",
        theme.control.stroke_edge
    );
    assert!((theme.control.stroke_rule - 2.0).abs() < 0.01);
    assert!(theme.control.surface_edge >= 2.0);
    assert_eq!(theme.elevation.style, ElevationStyle::Outline);
    assert_eq!(
        theme.color(ColorRole::Shadow).a(),
        0,
        "no shadow ink at all"
    );
    Ok(())
}

/// **The dark/light switch is inert under a one-mode preset**: neither the API, nor the setting,
/// nor a restored value swaps the palette for one the preset does not have.
#[test]
fn the_mode_switch_is_inert_under_a_fixed_mode_preset() -> fairing::Result<()> {
    for (name, preset, dark) in [
        ("signal", Preset::Signal, true),
        ("contrast", Preset::Contrast, false),
    ] {
        let mut h = from_config(name, "dark")?;
        h.frames(2);
        h.shell.set_theme_dark(!dark);
        h.frames(3);
        assert_eq!(h.shell.theme().dark, dark, "{name}: set_theme_dark");
        h.shell
            .set_setting(keys::THEME_DARK.into(), SettingValue::Bool(!dark));
        h.frames(3);
        assert_eq!(h.shell.theme().dark, dark, "{name}: the setting");
        assert_eq!(
            h.shell.settings().get(&keys::THEME_DARK.into()),
            Some(&SettingValue::Bool(dark)),
            "{name}: the stored value did not move either"
        );
        assert_eq!(
            h.shell.theme().palette,
            Palette::preset(preset, dark),
            "{name}"
        );
    }
    Ok(())
}

/// The earlier presets still switch, and still report no fixed mode.
#[test]
fn a_two_mode_preset_still_switches() -> fairing::Result<()> {
    for name in ["base", "abyss", "linen"] {
        let mut h = from_config(name, "dark")?;
        h.frames(2);
        assert_eq!(
            h.shell.settings().get(&keys::THEME_MODE_FIXED.into()),
            None,
            "{name}"
        );
        for dark in [false, true] {
            h.shell.set_theme_dark(dark);
            h.frames(3);
            assert_eq!(h.shell.theme().dark, dark, "{name}");
            let preset = Preset::parse(name).ok_or_else(|| fairing::Error::Config(name.into()))?;
            assert_eq!(
                h.shell.theme().palette,
                Palette::preset(preset, dark),
                "{name}"
            );
        }
    }
    Ok(())
}

/// `ShellBuilder::preset` with a one-mode preset starts in that preset's palette, mode and
/// tokens, though the config still says `base` and `dark`.
#[test]
fn a_fixed_mode_preset_chosen_in_code_is_on_the_first_frame() -> fairing::Result<()> {
    let mut config = single_level_access();
    config.motion.reduce = true;
    let mut h = Harness::from_builder(move |ctx| {
        Shell::builder(config)
            .preset(Preset::Contrast)
            .services(Services::null())
            .build(ctx)
    })?;
    assert!(!h.shell.theme().dark, "before the first frame");
    assert_eq!(
        h.shell.theme().palette,
        Palette::preset(Preset::Contrast, false)
    );
    h.frames(2);
    let theme = h.shell.theme();
    assert_eq!(theme.palette, Palette::preset(Preset::Contrast, false));
    assert!(theme.control.status_marks);
    assert_eq!(theme.elevation.style, ElevationStyle::Outline);
    h.shell.set_theme_dark(true);
    h.frames(2);
    assert!(!h.shell.theme().dark);
    Ok(())
}

/// **A status carries a shape in Contrast and not elsewhere.** An error toast leads with the
/// danger diamond (a filled four-cornered path in `Danger`) and a warning toast with the warning
/// triangle; in Base the same toasts paint neither, because there the level's icon is the shape.
#[test]
fn a_toasts_level_is_a_status_mark_in_contrast_only() -> fairing::Result<()> {
    for (name, expect) in [("contrast", 1), ("base", 0), ("signal", 0)] {
        for (level, role, corners) in [
            (Level::Error, ColorRole::Danger, 4),
            (Level::Warning, ColorRole::Warning, 3),
        ] {
            let mut h = from_config(name, "light")?;
            h.frames(2);
            h.shell.toast(Toast::new("Sensor offline").level(level));
            h.frames(3);
            let fill = h.shell.theme().color(role);
            let shapes = h.frame_shapes();
            assert_eq!(
                polygons(&shapes, fill, corners),
                expect,
                "{name}: {level:?} toast, {corners}-cornered marks in {role:?}"
            );
        }
    }
    Ok(())
}
