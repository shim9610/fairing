//! Touch widgets, theme tokens and size conversion for egui.
//!
//! This crate is the widget layer used by the
//! [fairing](https://github.com/shim9610/fairing) touchscreen shell and can also be
//! used without that shell. [egui `Ui`](https://docs.rs/egui/0.37.0/egui/struct.Ui.html)
//! supplies layout and interaction; [egui `Painter`](https://docs.rs/egui/0.37.0/egui/struct.Painter.html)
//! supplies shape submission. Fairing adds widget appearance, theme conventions,
//! animation state and configurable size conversion ([`unit`](mod@unit)).
//! Physical size depends on panel metadata and host scale.
//!
//! # Using a widget
//!
//! A widget is drawn with a [`WidgetCx`]: the theme, the icon set and the animation store,
//! which your app keeps between frames.
//!
//! ```
//! use fairing_widgets::icons::IconSet;
//! use fairing_widgets::motion::AnimationStore;
//! use fairing_widgets::theme::Theme;
//! use fairing_widgets::widgets::{Stepper, Switch};
//! use fairing_widgets::WidgetCx;
//!
//! let theme = Theme::light();
//! let mut icons = IconSet::new();
//! let mut anims = AnimationStore::new();
//! let (mut on, mut count) = (true, 3);
//!
//! # let ctx = egui::Context::default();
//! # let output = ctx.run_ui(egui::RawInput::default(), |ui| {
//! // Inside your egui update, where you have a `ui`:
//! let mut cx = WidgetCx {
//!     security: fairing_widgets::kernel::SecurityContext::public(),
//!     theme: &theme,
//!     icons: &mut icons,
//!     anims: &mut anims,
//!     anim_scope: egui::Id::unique("my-app"),
//!     frame: 0,
//!     inset_bottom: 0.0,
//!     painters: None,
//! };
//! if fairing_widgets::widgets::show(Switch::new(&mut on), ui, &mut cx).changed() {
//!     // `on` was flipped.
//! }
//! let _ = fairing_widgets::widgets::show(Stepper::new(&mut count), ui, &mut cx);
//! # });
//! # output.drop_without_applying_deltas();
//! ```
//!
//! # Why this is a crate of its own
//!
//! The widget crate does not depend on the shell crate. Applications can use its
//! controls, tokens and size conversion independently of shell registration,
//! navigation, authentication and device backends.
//!
//! # What is in here
//!
//! - [`unit`](mod@unit) — the `du` / `mm` / finger unit system and the [`Scale`](unit::Scale) that resolves it.
//! - [`motion`] — tweens, springs and drag arithmetic.
//! - [`drag`] — whose drag it is: a control that follows the finger says so, and a gesture read
//!   off the raw pointer leaves that drag alone.
//! - [`theme`] — the palette roles, the metric tokens and their physical spec.
//! - [`icons`] — the built-in icon set and the polyline cache.
//! - [`fonts`] — font installation, including the bold face the weight axis needs.
//! - [`widgets`] — the touch controls.
//!
//! The shell re-exports these modules, so shell applications can use `fairing::widgets`,
//! `fairing::theme` and the other module paths without a direct widget-crate dependency.
//! Standalone widgets do not enforce shell session permissions. For library-managed
//! protected measurement and paint, use `fairing::elements::ElementTree` through
//! `fairing::ProtectedShell::add_elements`.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    forbid(
        clippy::disallowed_methods,
        clippy::disallowed_macros,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented
    )
)]
// A `pub` item has to be reachable from the crate root — anything else is `pub(crate)`.
// The audit's clippy stage denies warnings, so this keeps the public surface to what is meant.
// It sits here rather than in the workspace lints because the examples, tests and xtask are
// binaries, where nothing is reachable and the lint would only flag their helpers.
#![warn(unreachable_pub)]

pub mod config;
mod cx;
pub mod drag;
pub mod error;
pub mod fit;
pub mod fonts;
pub mod icons;
mod interaction;
pub mod kernel;
pub mod memory;
pub mod motion;
pub mod theme;
pub mod unit;
pub mod widgets;

pub use cx::WidgetCx;
pub use error::{Error, Result};
