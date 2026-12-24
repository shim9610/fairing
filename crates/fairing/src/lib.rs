//! `fairing` — a touchscreen shell for embedded devices, built on `egui`.
//!
//! Fairing provides a status bar, pull-down shade (feature `overlay`), desktop,
//! screen stack, navigation bar, on-screen keyboard (feature `osk`), notifications,
//! device settings screens and access gates in the host process.
//!
//! Applications register screen closures or [`Screen`] implementations and supply
//! business state, credential verification and device backends. Fairing coordinates
//! their lifecycle, shell layout, gesture routing, transitions and permission admission.
//! [egui `Ui`](https://docs.rs/egui/0.37.0/egui/struct.Ui.html) provides the underlying
//! layout and widget interaction; [egui `Painter`](https://docs.rs/egui/0.37.0/egui/struct.Painter.html)
//! submits shapes. The optional runner uses [eframe](https://docs.rs/eframe/0.37.0/eframe/).
//!
//! Theme, metrics, declarations and supported drawing hooks customize the shell.
//! Protected construction restricts untyped hooks, as described below. Physical-size
//! conversion ([`unit`](mod@unit)) depends on panel metadata and host scale.
//! [`testing::Harness`] drives egui with virtual input and time without a window
//! or GPU; it checks UI behavior, not device presentation.
//!
//! The [integrator guide](https://github.com/shim9610/fairing/tree/HEAD/docs/guide) in the
//! repository is the place to start. How the crate is put together is in
//! [architecture](https://github.com/shim9610/fairing/blob/HEAD/docs/architecture.md), and
//! what comes next is in the
//! [roadmap](https://github.com/shim9610/fairing/blob/HEAD/docs/roadmap.md).
//!
//! # Sessions and protected UI
//!
//! Credential verification belongs to [`access::Authenticator`]. In opt-in token mode,
//! the issuer retains a [`access::SessionController`] and Fairing reads its
//! [`access::SessionToken`] for explicit operation grants. When representing both web
//! and device logins with Fairing sessions, use separate controller/token pairs to
//! keep their authority and lifetime independent.
//!
//! [`ShellBuilder::build_protected`] requires token mode and returns [`ProtectedShell`].
//! Define an application-owned [`access::Permission`] value and register
//! [`access::Protected`] declarations. External [`Screen`] implementations also implement
//! [`access::PermissionBound`] and use [`ProtectedShell::add_screen`]. For nested UI,
//! [`elements::ElementTree`] filters denied children before measurement/layout and checks
//! live authority before paint through [`ProtectedShell::add_elements`].
//!
//! Protected construction rejects untyped global painter/layout hooks, image loaders and
//! procedural wallpapers; ordinary [`ShellBuilder::build`] retains those trusted hooks.
//! Admitted callbacks retain original UI/app/backend access. The
//! [common mediation contract](https://github.com/shim9610/fairing/blob/HEAD/docs/protected-contracts.md)
//! states the proved kernel and compiler-checked routing scope; the
//! [session guide](https://github.com/shim9610/fairing/blob/HEAD/docs/session-tokens.md)
//! shows issuance, typed registration, revocation and integration responsibilities.
//!
//! # Features
//!
//! | Feature | Default | What it adds |
//! |---|---|---|
//! | `overlay` | on | The shade: quick-settings tiles, the notification list, the scrim |
//! | `osk` | on | The on-screen keyboard |
//! | `settings` | on | The built-in settings screens |
//! | `brand` | on | The manta mark (a ribbon mesh) and the Abyss procedural background. The finished app-icon, splash and wallpaper images are files in `assets/brand/`, outside the crate |
//! | `mock` | on | Mock backends for Wi-Fi, Bluetooth, display and power, for development |
//! | `runner` | off | An eframe window bootstrap, `runner::run_shell` |
//! | `runner-x11` | off | The same, with X11 as well as Wayland on Linux |
//! | `chrono` | off | A clock that follows the system time zone and daylight saving |
//!
//! # Example
//!
//! This example uses ordinary [`Shell`] registration with legacy level gates. Typed
//! protected registration uses the APIs above. The optional `runner::run_shell*` and
//! `run_app*` helpers and [`testing::Harness::from_builder`] accept both shell modes.
//! Protected built-ins use `settings::add_all_protected`; [`ProtectedShell::observe`]
//! provides host state without a legacy-shell loan.
//!
//! ```no_run
//! use fairing::{screen, icon, Cx};
//!
//! let ctx = egui::Context::default();
//! let mut shell = fairing::Shell::new(
//!     fairing::ShellConfig::default(),
//!     fairing::Services::builder().build(), // SystemClock for the clock, Null for the rest (Services::null() is all-Null)
//!     &ctx,
//! )?;
//! shell.add(
//!     screen("dashboard", |ui: &mut egui::Ui, cx: &mut Cx| {
//!         ui.heading("Dashboard");
//!         if ui.button("Hello").clicked() {
//!             cx.shell.toast("Hello");
//!         }
//!     })
//!     .title("Dashboard")
//!     .icon(icon::GAUGE)
//!     .desktop()
//!     .dock(),
//! );
//! # Ok::<(), fairing::Error>(())
//! ```

#![forbid(unsafe_code)]
// A single scoped loan-restoration helper propagates to the runtime catch boundary.
// All other disallowed methods remain denied, including abort and exit.
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
// Product builds reject explicit panic/termination paths; tests retain assertions.
#![cfg_attr(
    not(test),
    forbid(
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
// On docs.rs every feature-gated item carries its feature (`runner`, `osk`, `overlay`, …) as a
// badge; elsewhere the attribute is inert.
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod access;
pub mod alarm;
#[cfg(feature = "brand")]
pub mod brand;
pub mod bridge;
pub mod chrome;
pub mod config;
pub mod desktop;
pub mod elements;
pub mod gesture;
pub mod i18n;
pub mod inbox;
pub mod layout;
pub mod notify;
pub mod prelude;
pub mod recovery;
pub mod screen;
pub mod services;
pub mod settings;
pub mod shell;
pub mod testing;
pub mod time;
pub mod workspace;

#[cfg(feature = "osk")]
pub mod osk;
#[cfg(feature = "overlay")]
pub mod overlay;

#[cfg(feature = "runner")]
pub mod runner;

/// Re-export the egui dependency selected by Fairing.
/// Use `fairing::egui` for UI types that match Fairing callback signatures.
pub use egui;

/// **The element layer, re-exported verbatim.**
///
/// [`unit`](mod@unit), [`motion`], [`theme`], [`icons`], [`fonts`], [`widgets`] and [`drag`]
/// live in [`fairing_widgets`], so that the design of a control can be worked on without the
/// shell in the way. They are re-exported here under the names they have always
/// had, so integrator code does not change: `fairing::unit::Dim` is `fairing_widgets::unit::Dim`.
pub use fairing_widgets;

/// Bind a callback for checked execution by the receiving API.
/// This constructor never issues an approval.
pub const fn once<F>(operation: F) -> fairing_widgets::kernel::Callback<F> {
    fairing_widgets::kernel::Callback::new(operation)
}

/// Public shell infrastructure. A live callback scope always narrows it.
pub(crate) const SHELL_UI: fairing_widgets::kernel::SecurityContext<'static> =
    fairing_widgets::kernel::SecurityContext::public();
pub use fairing_widgets::{drag, error, fonts, icons, memory, motion, theme, unit, widgets};

pub use access::{AccessEvent, Gate, Level, LevelTable, Subject, Visibility};
pub use alarm::{Alarm, AlarmId, AlarmSeverity, MachineStatus, StatusTone};
pub use chrome::{
    nav_item, status_item, BarCx, BarItem, BarKind, NavLayoutCx, Slot, StatusLayoutCx,
};
pub use config::ShellConfig;
pub use desktop::{SlotCx, Wallpaper};
pub use error::{Error, Result};
pub use fonts::{FontSet, FontSource};
pub use icons::builtin as icon;
pub use icons::IconRef;
pub use notify::{Notification, NotificationId, Toast};
#[cfg(feature = "overlay")]
pub use overlay::{tile, tile_panel, Gauge, TileKind};
pub use screen::{
    action, screen, screen_of, screen_with, BackAction, BarMode, ChromePolicy, Cx, LaunchAction,
    LaunchMode, Lifecycle, OskMode, PaneInfo, Screen, ScreenDecl, ScreenValue, SplitSupport,
};
pub use services::{PowerRequest, Services};
pub use settings::{SettingKey, SettingValue};
pub use shell::{Layout, ProtectedShell, Shell, ShellBuilder, ShellEvent, ShellHandle};
pub use theme::{ColorRole, Theme};
pub use unit::{Dim, Scale, ScalePolicy, Span};
pub use workspace::InstanceId;

/// The version string from this crate's `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// The guide doctest gate compiles non-ignored Rust blocks in docs/guide and runs
// those not marked `no_run` as doctests of this module. The guide is written against the whole feature
// set (it shows the runner, chrono, the shade and the keyboard), so the gate needs every feature
// on. The audit sets `--cfg fairing_repo_docs` in RUSTDOCFLAGS; the published package
// excludes this repository-only module, so normal/all-feature package doctests omit it.
#[cfg(all(
    doctest,
    fairing_repo_docs,
    feature = "mock",
    feature = "overlay",
    feature = "osk",
    feature = "brand",
    feature = "settings",
    feature = "runner",
    feature = "chrono"
))]
mod guide_probe;

mod runtime;
