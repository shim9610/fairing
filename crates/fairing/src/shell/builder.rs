//! [`ShellBuilder`] configures shell construction and registers extension hooks.
//!
//! Builder methods select services, theme inputs and drawing/layout hooks. Untyped
//! hooks below apply to ordinary `Shell`; [`build_protected`](ShellBuilder::build_protected)
//! rejects them and uses typed application declarations instead.
//!
//! | Method | What it changes |
//! |---|---|
//! | [`theme`](ShellBuilder::theme) | Every palette, metric and motion token (`[shell] theme` ignored) |
//! | [`services`](ShellBuilder::services) | The backend bundle |
//! | [`status_bar_painter`](ShellBuilder::status_bar_painter) | The status bar, whole |
//! | [`status_bar_layout`](ShellBuilder::status_bar_layout) | Where the status bar's items go — the drawing stays the shell's |
//! | [`nav_bar_painter`](ShellBuilder::nav_bar_painter) | The nav bar, whole |
//! | [`nav_bar_layout`](ShellBuilder::nav_bar_layout) | Where the nav bar's items go — the drawing stays the shell's |
//! | [`toast_painter`](ShellBuilder::toast_painter) · [`toast_layout`](ShellBuilder::toast_layout) | Each toast's card · where the stack goes |
//! | [`heads_up_painter`](ShellBuilder::heads_up_painter) · [`heads_up_layout`](ShellBuilder::heads_up_layout) | The heads-up banner · where it goes |
//! | `osk_key_painter` · `osk_key_layout` (feature `osk`) | Each keyboard key · where the keys go |
//! | `shade_tile_layout` (feature `overlay`) | Where the shade's tiles go — the drawing stays the shell's |
//! | `shade_tile_painter` · `shade_panel_painter` (feature `overlay`) | Each quick-settings tile · the panel's ground |
//! | [`lock_screen_painter`](ShellBuilder::lock_screen_painter) · [`unlock_prompt_painter`](ShellBuilder::unlock_prompt_painter) | The lock screen's ground and clock · the unlock prompt's backdrop and card |
//! | [`recents_card_painter`](ShellBuilder::recents_card_painter) · [`recents_ground_painter`](ShellBuilder::recents_ground_painter) | Each recent screen's card · the ground under them |
//! | [`widget_painters`](ShellBuilder::widget_painters) | Painter-enabled Fairing controls using the supplied widget context |
//! | [`gesture_handle_painter`](ShellBuilder::gesture_handle_painter) | Each gesture handle's strip, and the arrow while it is swiped |
//! | [`slot_painter`](ShellBuilder::slot_painter) | Each desktop cell |
//! | [`authenticator`](ShellBuilder::authenticator) | Who may unlock what — the shell draws whatever it asks for |
//!
//! Narrower hooks than those are already open through the declarations
//! (`screen` / `action` / `status_item` / `nav_item`), `Wallpaper::Painter` and
//! `register_icon_painter`. There is a real example in `examples/custom_chrome.rs`.

use super::{Shell, ShellHandle};
use crate::access::{Access, Authenticator};
use crate::chrome::{BarPainter, NavLayout};
use crate::chrome::{NavBar, PolicyDriver, StatusBar};
use crate::config::ShellConfig;
use crate::desktop::{DesktopView, SlotPainter};
use crate::error::Result;
use crate::fonts::{FontSet, FontSource};
use crate::gesture::{GestureEngine, GestureTuning};
use crate::i18n::{Strings, Translations};
use crate::icons::IconSet;
use crate::motion::AnimationStore;
use crate::notify::{
    HeadsUp, HeadsUpLayout, HeadsUpPainter, NotificationCenter, ToastLayout, ToastPainter,
    ToastQueue,
};
use crate::screen::Registry;
use crate::services::{Services, Waker};
use crate::settings::SettingsView;
use crate::shell::slots::{OskSlot, OverlaySlot};
use crate::shell::Layout;
use crate::theme::Palette;
use crate::theme::Theme;
use crate::theme::{ComponentSpec, ControlSpec, ElevationSpec, MetricsSpec};
use crate::theme::{Preset, ThemeFade};
use crate::unit::{Dim, ScalePolicy, Span};
use crate::workspace::Workspace;
use std::time::{Duration, Instant};

/// The shell builder. Made with [`Shell::builder`].
pub struct ShellBuilder {
    config: ShellConfig,
    recovery_ui: Option<crate::recovery::RecoveryUi>,
    command_capacity: usize,
    commands_per_update: usize,
    toast_capacity: usize,
    toast_overflow: crate::notify::OverflowPolicy,
    services: Option<Services>,
    theme: Option<Theme>,
    palettes: Option<(Palette, Palette)>,
    /// The preset [`ShellBuilder::preset`] chose, kept for its tokens and its fixed mode.
    preset: Option<crate::theme::Preset>,
    fonts: FontSet,
    translations: Vec<Translations>,
    scale_policy: ScalePolicy,
    metrics_spec: Option<MetricsSpec>,
    component_spec: Option<ComponentSpec>,
    control_spec: Option<ControlSpec>,
    elevation_spec: Option<ElevationSpec>,
    physical_mm: Option<(f32, f32)>,
    status_bar_painter: Option<BarPainter>,
    status_bar_layout: Option<crate::chrome::StatusLayout>,
    nav_bar_painter: Option<BarPainter>,
    nav_bar_layout: Option<NavLayout>,
    notify_hooks: NotifyHooks,
    #[cfg(feature = "osk")]
    osk_hooks: OskHooks,
    #[cfg(feature = "overlay")]
    shade_hooks: ShadeHooks,
    slot_painter: Option<SlotPainter>,
    image_loader: Option<crate::desktop::ImageLoader>,
    wallpaper: Option<crate::desktop::Wallpaper>,
    authenticator: Option<Box<dyn Authenticator>>,
    lock_screen_painter: Option<crate::access::LockScreenPainter>,
    unlock_prompt_painter: Option<crate::access::UnlockPromptPainter>,
    recents: crate::workspace::RecentsPainters,
    widget_painters: Option<crate::widgets::WidgetPainters>,
    gesture_handle_painter: Option<crate::gesture::HandlePainter>,
}

/// The toasts' and the heads-up banner's rungs 4 and 5, handed to their owners in
/// `build`.
#[derive(Default)]
struct NotifyHooks {
    toast_painter: Option<ToastPainter>,
    toast_layout: Option<ToastLayout>,
    heads_up_painter: Option<HeadsUpPainter>,
    heads_up_layout: Option<HeadsUpLayout>,
}

impl NotifyHooks {
    /// Give each hook to the queue or the banner that draws with it.
    fn install(self, toasts: &mut ToastQueue, heads_up: &mut HeadsUp) {
        if let Some(painter) = self.toast_painter {
            toasts.set_painter(painter);
        }
        if let Some(layout) = self.toast_layout {
            toasts.set_layout(layout);
        }
        if let Some(painter) = self.heads_up_painter {
            heads_up.set_painter(painter);
        }
        if let Some(layout) = self.heads_up_layout {
            heads_up.set_layout(layout);
        }
    }
}

/// The keyboard's rungs 4 and 5, handed to it in `build`.
#[cfg(feature = "osk")]
#[derive(Default)]
struct OskHooks {
    key_layout: Option<crate::osk::OskKeyLayout>,
    key_painter: Option<crate::osk::OskKeyPainter>,
}

#[cfg(feature = "osk")]
impl OskHooks {
    /// Give each hook to the keyboard.
    fn install(self, osk: &mut crate::osk::Osk) {
        if let Some(layout) = self.key_layout {
            osk.set_key_layout(layout);
        }
        if let Some(painter) = self.key_painter {
            osk.set_key_painter(painter);
        }
    }
}

/// The shade's rungs 4 and 5, handed to it in `build`.
#[cfg(feature = "overlay")]
#[derive(Default)]
struct ShadeHooks {
    tile_layout: Option<crate::overlay::ShadeTileLayout>,
    tile_painter: Option<crate::overlay::ShadeTilePainter>,
    panel_painter: Option<crate::overlay::ShadePanelPainter>,
}

#[cfg(feature = "overlay")]
impl ShadeHooks {
    /// Give each hook to the shade.
    fn install(self, overlay: &mut crate::overlay::Overlay) {
        if let Some(layout) = self.tile_layout {
            overlay.set_tile_layout(layout);
        }
        if let Some(painter) = self.tile_painter {
            overlay.set_tile_painter(painter);
        }
        if let Some(painter) = self.panel_painter {
            overlay.set_panel_painter(painter);
        }
    }
}

// Themed wallpapers may nest; check both branches, including the inactive theme.
fn wallpaper_has_callback(wallpaper: &crate::desktop::Wallpaper) -> bool {
    use crate::desktop::Wallpaper;
    match wallpaper {
        Wallpaper::Painter(_) | Wallpaper::ThemedPainter(_) => true,
        Wallpaper::Themed { dark, light } => {
            wallpaper_has_callback(dark) || wallpaper_has_callback(light)
        }
        Wallpaper::Solid(_)
        | Wallpaper::Fixed(_)
        | Wallpaper::Gradient { .. }
        | Wallpaper::Texture { .. }
        | Wallpaper::TextureFit { .. }
        | Wallpaper::Owned { .. } => false,
    }
}

impl std::fmt::Debug for ShellBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut f = f.debug_struct("ShellBuilder");
        f.field("theme", &self.theme.is_some())
            .field("palettes", &self.palettes.is_some())
            .field("fonts", &self.fonts.len())
            .field("translations", &self.translations.len())
            .field("physical_mm", &self.physical_mm)
            .field("services", &self.services.is_some())
            .field("status_bar_painter", &self.status_bar_painter.is_some())
            .field("status_bar_layout", &self.status_bar_layout.is_some())
            .field("nav_bar_painter", &self.nav_bar_painter.is_some())
            .field("nav_bar_layout", &self.nav_bar_layout.is_some())
            .field("toast_painter", &self.notify_hooks.toast_painter.is_some())
            .field("toast_layout", &self.notify_hooks.toast_layout.is_some())
            .field(
                "heads_up_painter",
                &self.notify_hooks.heads_up_painter.is_some(),
            )
            .field(
                "heads_up_layout",
                &self.notify_hooks.heads_up_layout.is_some(),
            );
        #[cfg(feature = "osk")]
        f.field("osk_key_painter", &self.osk_hooks.key_painter.is_some())
            .field("osk_key_layout", &self.osk_hooks.key_layout.is_some());
        #[cfg(feature = "overlay")]
        f.field("shade_tile_layout", &self.shade_hooks.tile_layout.is_some())
            .field(
                "shade_tile_painter",
                &self.shade_hooks.tile_painter.is_some(),
            )
            .field(
                "shade_panel_painter",
                &self.shade_hooks.panel_painter.is_some(),
            );
        f.field("slot_painter", &self.slot_painter.is_some())
            .field("image_loader", &self.image_loader.is_some())
            .field("wallpaper", &self.wallpaper)
            .field("authenticator", &self.authenticator.is_some())
            .field("lock_screen_painter", &self.lock_screen_painter.is_some())
            .field(
                "unlock_prompt_painter",
                &self.unlock_prompt_painter.is_some(),
            )
            .field("recents", &self.recents)
            .field("widget_painters", &self.widget_painters)
            .field(
                "gesture_handle_painter",
                &self.gesture_handle_painter.is_some(),
            )
            .finish_non_exhaustive()
    }
}

impl ShellBuilder {
    /// Build a token-mode shell with mandatory typed application declarations.
    /// Original UI/app/backend references remain available inside admitted callbacks.
    ///
    /// # Errors
    /// Requires `access.session_tokens = true`. Untyped custom painters, layouts,
    /// image loaders and procedural wallpapers are rejected before any backend/authenticator
    /// attachment or user hook execution. Use typed declarations for application UI;
    /// use `build` when unmediated host customization is intentional.
    pub fn build_protected(self, ctx: &egui::Context) -> crate::Result<super::ProtectedShell> {
        if !self.config.access.session_tokens {
            return Err(crate::Error::Config(
                "build_protected requires access.session_tokens = true".to_owned(),
            ));
        }
        self.validate_protected_hooks()?;
        self.build(ctx).map(super::ProtectedShell::new)
    }

    /// Opt in to fault guidance and an optional request button. No restart policy is installed.
    #[must_use]
    pub fn recovery_ui(mut self, view: crate::recovery::RecoveryUi) -> Self {
        self.recovery_ui = Some(view);
        self
    }

    // Exhaustive matching makes every future builder field a security review point.
    fn validate_protected_hooks(&self) -> crate::Result<()> {
        // Keep the old alphabetical diagnostic order. A straight-line
        // rejection chain lets the compiler check each field on the only
        // successful path, without building or sorting a temporary list.
        fn rejected(name: &str) -> crate::Error {
            crate::Error::Config(format!(
                "build_protected rejects untyped hook `{name}`; register UI with Protected<Permission, _> or use build for trusted host customization"
            ))
        }
        macro_rules! reject {
            ($field:ident, $name:literal) => {
                if $field.is_some() {
                    return Err(rejected($name));
                }
            };
        }

        let Self {
            config: _,
            recovery_ui: _,
            command_capacity: _,
            commands_per_update: _,
            toast_capacity: _,
            toast_overflow: _,
            services: _,
            theme: _,
            palettes: _,
            preset: _,
            fonts: _,
            translations: _,
            scale_policy: _,
            metrics_spec: _,
            component_spec: _,
            control_spec: _,
            elevation_spec: _,
            physical_mm: _,
            status_bar_painter,
            status_bar_layout,
            nav_bar_painter,
            nav_bar_layout,
            notify_hooks,
            #[cfg(feature = "osk")]
            osk_hooks,
            #[cfg(feature = "overlay")]
            shade_hooks,
            slot_painter,
            image_loader,
            wallpaper,
            authenticator: _,
            lock_screen_painter,
            unlock_prompt_painter,
            recents,
            widget_painters,
            gesture_handle_painter,
        } = self;
        let NotifyHooks {
            toast_painter,
            toast_layout,
            heads_up_painter,
            heads_up_layout,
        } = notify_hooks;
        let crate::workspace::RecentsPainters { card, ground } = recents;
        reject!(gesture_handle_painter, "gesture_handle_painter");
        reject!(heads_up_layout, "heads_up_layout");
        reject!(heads_up_painter, "heads_up_painter");
        reject!(image_loader, "image_loader");
        reject!(lock_screen_painter, "lock_screen_painter");
        reject!(nav_bar_layout, "nav_bar_layout");
        reject!(nav_bar_painter, "nav_bar_painter");
        #[cfg(feature = "osk")]
        {
            let OskHooks {
                key_layout,
                key_painter,
            } = osk_hooks;
            reject!(key_layout, "osk_key_layout");
            reject!(key_painter, "osk_key_painter");
        }
        reject!(card, "recents_card_painter");
        reject!(ground, "recents_ground_painter");
        #[cfg(feature = "overlay")]
        {
            let ShadeHooks {
                tile_layout,
                tile_painter,
                panel_painter,
            } = shade_hooks;
            reject!(panel_painter, "shade_panel_painter");
            reject!(tile_layout, "shade_tile_layout");
            reject!(tile_painter, "shade_tile_painter");
        }
        reject!(slot_painter, "slot_painter");
        reject!(status_bar_layout, "status_bar_layout");
        reject!(status_bar_painter, "status_bar_painter");
        reject!(toast_layout, "toast_layout");
        reject!(toast_painter, "toast_painter");
        reject!(unlock_prompt_painter, "unlock_prompt_painter");
        if wallpaper.as_ref().is_some_and(wallpaper_has_callback) {
            return Err(rejected("wallpaper"));
        }
        reject!(widget_painters, "widget_painters");
        Ok(())
    }

    pub(crate) fn new(config: ShellConfig) -> Self {
        Self {
            config,
            recovery_ui: None,
            command_capacity: 1024,
            commands_per_update: 256,
            toast_capacity: crate::notify::DEFAULT_MAX_PENDING_TOASTS,
            toast_overflow: crate::notify::OverflowPolicy::KeepLatest,
            services: None,
            theme: None,
            palettes: None,
            preset: None,
            fonts: FontSet::new(),
            translations: Vec::new(),
            scale_policy: ScalePolicy::default(),
            metrics_spec: None,
            component_spec: None,
            control_spec: None,
            elevation_spec: None,
            physical_mm: None,
            status_bar_painter: None,
            status_bar_layout: None,
            nav_bar_painter: None,
            nav_bar_layout: None,
            notify_hooks: NotifyHooks::default(),
            #[cfg(feature = "osk")]
            osk_hooks: OskHooks::default(),
            #[cfg(feature = "overlay")]
            shade_hooks: ShadeHooks::default(),
            slot_painter: None,
            image_loader: None,
            wallpaper: None,
            authenticator: None,
            lock_screen_painter: None,
            unlock_prompt_painter: None,
            recents: crate::workspace::RecentsPainters::default(),
            widget_painters: None,
            gesture_handle_painter: None,
        }
    }

    /// Pending toast overflow. Default `KeepLatest` discards only older display items.
    /// Accepted commands, notification records and persistent alerts are unaffected.
    #[must_use]
    pub fn toast_overflow_policy(mut self, policy: crate::notify::OverflowPolicy) -> Self {
        self.toast_overflow = policy;
        self
    }

    /// Fixed command slots shared by all handles; default 1,024.
    /// Build rejects zero or capacities above `inbox::MAX_BOUNDED_CAPACITY`.
    /// Payload allocations are separate from the transport's slot storage.
    #[must_use]
    pub fn command_queue_capacity(mut self, capacity: usize) -> Self {
        self.command_capacity = capacity;
        self
    }

    /// Maximum commands executed in one UI/logic update; default 256.
    /// This is a work-count budget, not a hard real-time guarantee.
    #[must_use]
    pub fn max_commands_per_update(mut self, count: usize) -> Self {
        self.commands_per_update = count;
        self
    }

    /// Maximum waiting toasts (default 64); zero disables new toasts.
    #[must_use]
    pub fn toast_queue_capacity(mut self, capacity: usize) -> Self {
        self.toast_capacity = capacity;
        self
    }

    /// **The authenticator** the unlock prompt and the lock screen ask.
    ///
    /// It replaces the reference [`PinTable`](crate::access::PinTable) that
    /// `[access.pin_table]` would build. The shell draws whatever
    /// [`Authenticator::methods`] returns and applies the answer; how a credential is stored and
    /// checked stays yours.
    ///
    /// Built-in prompting requires `mode = "prompt"` and supported authentication
    /// methods. The multiple-level requirement applies to legacy level mode; token
    /// mode still requires authentication with a single configured level. Routing
    /// mode delegates authentication presentation to the host.
    ///
    /// ```no_run
    /// # use fairing::access::{AuthMethod, AuthOutcome, Authenticator, Credential};
    /// # struct Badges;
    /// # impl Authenticator for Badges {
    /// #     fn methods(&self) -> Vec<AuthMethod> { Vec::new() }
    /// #     fn submit(&mut self, _request: fairing::access::AuthRequestId, _: Credential, _: std::time::Instant) -> AuthOutcome { AuthOutcome::Pending }
    /// # }
    /// # let ctx = egui::Context::default();
    /// let shell = fairing::Shell::builder(fairing::ShellConfig::default())
    ///     .authenticator(Badges)
    ///     .build(&ctx)?;
    /// # let _ = shell;
    /// # Ok::<(), fairing::Error>(())
    /// ```
    #[must_use]
    pub fn authenticator(mut self, authenticator: impl Authenticator + 'static) -> Self {
        self.authenticator = Some(Box::new(authenticator));
        self
    }

    /// **Draw the lock screen yourself** (rung 5). `painter` draws what
    /// the built-in lock screen draws under the way in — the ground over the whole screen, and the
    /// time and the date. The shell draws the way in over it as before — the top line, the method
    /// tabs, the keypad or the dots, Continue where it is allowed — and keeps what is typed, the
    /// answer, the lockout, the shake and the motion. See
    /// [`LockScreenCx`](crate::access::LockScreenCx).
    #[must_use]
    pub fn lock_screen_painter(mut self, painter: crate::access::LockScreenPainter) -> Self {
        self.lock_screen_painter = Some(painter);
        self
    }

    /// **Draw the unlock prompt's backdrop and card yourself** (rung 5).
    /// `painter` is called for the backdrop over the screen and for the card under the way
    /// in — [`PromptPiece`](crate::access::PromptPiece) says which. The shell draws the way in on
    /// the card as before, and keeps what is typed, the answer, the lockout, the shake and the
    /// motion. See [`UnlockPromptCx`](crate::access::UnlockPromptCx).
    #[must_use]
    pub fn unlock_prompt_painter(mut self, painter: crate::access::UnlockPromptPainter) -> Self {
        self.unlock_prompt_painter = Some(painter);
        self
    }

    /// **Draw the recent screens' cards yourself** (rung 5). `painter`
    /// draws each card whole — what the built-in card draws as its plate, the task's icon, title,
    /// when it was used and the level it needs. The shell keeps where the cards go and the
    /// carousel's drag, the tap that brings a task forward, the throw that closes one and the
    /// screen shrinking into its card, and draws a card's split button and "Close all" over them.
    /// See [`RecentCardCx`](crate::workspace::RecentCardCx).
    #[must_use]
    pub fn recents_card_painter(mut self, painter: crate::workspace::RecentCardPainter) -> Self {
        self.recents.card = Some(painter);
        self
    }

    /// **Draw the ground under the recent screens yourself** (rung 5).
    /// `painter` draws what the built-in recent screens draw under the cards: a plain ground over
    /// the content area — fading in over the desktop, or whole behind a task's screen as it
    /// shrinks into its card. See [`RecentsGroundCx`](crate::workspace::RecentsGroundCx).
    #[must_use]
    pub fn recents_ground_painter(
        mut self,
        painter: crate::workspace::RecentsGroundPainter,
    ) -> Self {
        self.recents.ground = Some(painter);
        self
    }

    /// **Draw the widgets yourself** (rung 5) — a painter per kind,
    /// each optional ([`WidgetPainters`](crate::widgets::WidgetPainters)). Painter-enabled Fairing
    /// controls receive them through `cx.widgets()`, including the built-in settings, prompt
    /// and recent-screen buttons. A widget keeps
    /// its press, its value and its motion; the painter is told its look and draws it.
    #[must_use]
    pub fn widget_painters(mut self, painters: crate::widgets::WidgetPainters) -> Self {
        self.widget_painters = Some(painters);
        self
    }

    /// **Draw the gesture handles yourself** (rung 5) — each handle's strip, and the
    /// swipe from it while there is one. The shell keeps the strips, the recognition, the gestures
    /// and what they run. See [`HandleLook`](crate::gesture::HandleLook).
    #[must_use]
    pub fn gesture_handle_painter(mut self, painter: crate::gesture::HandlePainter) -> Self {
        self.gesture_handle_painter = Some(painter);
        self
    }

    /// How the shell is arranged (`[shell] structure`): the default desktop structure, or the
    /// rail-and-alarm-band one, which reads `[rail_alarm]`.
    #[must_use]
    pub fn structure(mut self, structure: crate::config::ShellStructure) -> Self {
        self.config.shell.structure = structure;
        self
    }

    /// Build the **rail-and-alarm-band** structure with this `[rail_alarm]` section: the same as
    /// `[shell] structure = "rail_alarm"` and the section in the config.
    #[must_use]
    pub fn rail_alarm(mut self, rail_alarm: crate::config::RailAlarmConfig) -> Self {
        self.config.shell.structure = crate::config::ShellStructure::RailAlarm;
        self.config.rail_alarm = rail_alarm;
        self
    }

    /// Inject a theme **whole**. `[shell] theme` (dark|light) and `[theme.palette]` are then
    /// ignored (with a warning logged at startup). This supplies the initial theme;
    /// explicit metric/component/control/elevation specs can override its resolved values.
    /// An explicit palette pair determines later dark/light toggles.
    ///
    /// The bar heights have a single source in `theme.metrics.{status_bar_height,
    /// nav_bar_height}`: [`build`](Self::build) puts those values into `StatusBar::height` and
    /// `NavBar::height` (in a theme built from the config, those two already equal `[status_bar]
    /// height` and `[nav_bar] height`).
    #[must_use]
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Hand over a **dark/light palette pair**. `[theme] preset` and `[theme.palette]`
    /// are ignored (with a warning at startup) and these two become the pair.
    ///
    /// A different axis from [`theme`](Self::theme) — `theme` is the one theme on screen right
    /// now, and this is **both sides** for
    /// [`Shell::set_theme_dark`](crate::Shell::set_theme_dark) to choose from. Given both, `theme`
    /// decides the first screen and this pair decides every toggle after it.
    ///
    /// ```no_run
    /// # fn main() -> fairing::Result<()> {
    /// use fairing::theme::{Palette, Preset};
    ///
    /// let builder = fairing::Shell::builder(fairing::ShellConfig::default())
    ///     .palettes(Palette::preset(Preset::Abyss, true), Palette::preset(Preset::Abyss, false));
    /// # let _ = builder;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn palettes(mut self, dark: Palette, light: Palette) -> Self {
        self.palettes = Some((dark, light));
        self
    }

    /// The fonts to load. egui's `default_fonts` has no CJK glyphs, so Hangul
    /// comes out as □ — to use it, hand a font over here. The crate embeds no font of its own.
    ///
    /// Configured font definitions are installed in [`ShellBuilder::build`]. Startup
    /// passes may rebind Fairing family names if the host replaces those definitions.
    /// Avoid repeated definition changes during normal rendering, which can rebuild the atlas.
    ///
    /// ```no_run
    /// # fn main() -> fairing::Result<()> {
    /// use fairing::fonts::{FontSet, FontSource};
    ///
    /// let mut fonts = FontSet::new();
    /// if let Some(path) = fairing::fonts::korean_font() {
    ///     fonts.push(FontSource::from_path("ko", &path)?);
    /// }
    /// # let _ = fonts;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn fonts(mut self, fonts: FontSet) -> Self {
        self.fonts = fonts;
        self
    }

    /// Add one font (the single-item version of [`ShellBuilder::fonts`]).
    #[must_use]
    pub fn font(mut self, source: FontSource) -> Self {
        self.fonts.push(source);
        self
    }

    /// **A language's table**: a language the crate has none for, or entries for
    /// one it has — they join the built-in table and win over its own. Your screens' own strings
    /// go here too, looked up with `cx.strings.get(..)`. Call it once a language; a second call
    /// for the same one adds to the first.
    ///
    /// Korean is built in; a language written in another script needs a font that has it
    /// ([`ShellBuilder::fonts`]) — the shell warns when the loaded fonts do not.
    ///
    /// ```no_run
    /// # fn build(ctx: &egui::Context) -> fairing::Result<fairing::Shell> {
    /// use fairing::i18n::Translations;
    ///
    /// let shell = fairing::Shell::builder(fairing::ShellConfig::default())
    ///     .translations(
    ///         Translations::new("de", "Deutsch")
    ///             .entry("Settings", "Einstellungen")
    ///             .entry("Pump pressure", "Pumpendruck"),
    ///     )
    ///     .build(ctx)?;
    /// # Ok(shell)
    /// # }
    /// ```
    #[must_use]
    pub fn translations(mut self, translations: Translations) -> Self {
        self.translations.push(translations);
        self
    }

    /// The physical scale policy. Finger size, viewing magnification, the density fallback
    /// and the `ppp` range.
    ///
    /// Defaults use `finger_mm = 9.0` and a 360 mm viewing-distance parameter.
    /// [`ScalePolicy::gloved`](crate::unit::ScalePolicy::gloved) selects 13 mm finger
    /// sizing. Only dimensions that use finger terms follow that change; text and
    /// fixed-size content have separate inputs. Check size on the target panel.
    ///
    /// ```no_run
    /// use fairing::unit::ScalePolicy;
    /// # let cfg = fairing::ShellConfig::default();
    /// let b = fairing::Shell::builder(cfg).scale_policy(ScalePolicy::gloved());
    /// ```
    #[must_use]
    pub fn scale_policy(mut self, policy: ScalePolicy) -> Self {
        self.scale_policy = policy;
        self
    }

    /// The physical-unit metrics spec. [`MetricsSpec::default`] if not given.
    ///
    /// To keep the pre-M2b rendering as it was, hand over [`MetricsSpec::legacy_du`].
    #[must_use]
    pub fn metrics_spec(mut self, spec: MetricsSpec) -> Self {
        self.metrics_spec = Some(spec);
        self
    }

    /// The component metrics spec — a score of values like the button padding, the toast
    /// spacing and the switch height. [`ComponentSpec::default`] if not given, which is today's
    /// rendering as it stands.
    ///
    /// This is the widget's share of rung 2 of the override ladder. Without this rung,
    /// changing component spacing would require a custom painter.
    ///
    /// ```no_run
    /// # fn build(ctx: &egui::Context) -> fairing::Result<()> {
    /// use fairing::theme::ComponentSpec;
    /// use fairing::unit::{Dim, Span};
    ///
    /// let mut spec = ComponentSpec::default();
    /// spec.toast[3] = Span::fixed(Dim::mm(4.0)); // toast side padding at a physical 4 mm
    /// spec.slider_label_gap = Span::fixed(Dim::du(12.0));
    /// # let _ = spec;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn component_spec(mut self, spec: ComponentSpec) -> Self {
        self.component_spec = Some(spec);
        self
    }

    /// The control vocabulary spec — the lengths every drawn control shares: the mark size
    /// a switch, checkbox and radio are built from, the stroke ladder, the focus gap, the gaps.
    /// [`ControlSpec::default`] if not given.
    ///
    /// **It belongs here for the same reason the other two do.** Until it was, `theme.control` was
    /// filled once from `ControlMetrics::default()` - which resolves against `Scale::identity()`,
    /// one fixed finger at 1 px per du - and never resolved again. So every control drew at that
    /// size on every panel: a switch measured the same whatever finger the device declared, while
    /// the row around it followed the real scale. The
    /// shell now resolves this each frame beside `metrics_spec` and `component_spec`.
    #[must_use]
    pub fn control_spec(mut self, spec: ControlSpec) -> Self {
        self.control_spec = Some(spec);
        self
    }

    /// The **elevation** tokens — how high a container sits, and by what mechanism.
    ///
    /// Resolved every frame beside the other three, for the same reason: both of its lengths are
    /// millimetres with a device-pixel floor, and a spec frozen at `Scale::identity()` would cast
    /// the same penumbra on a 4 px/mm panel as on a 20 px/mm one.
    ///
    /// [`ElevationSpec::flat`](crate::theme::ElevationSpec::flat) disables elevation
    /// painting. For a rim instead of a shadow, set `ratios.style` to
    /// [`ElevationStyle::Rim`](crate::theme::ElevationStyle::Rim). Choose after
    /// checking gradients and boundaries on the target display.
    #[must_use]
    pub fn elevation_spec(mut self, spec: ElevationSpec) -> Self {
        self.elevation_spec = Some(spec);
        self
    }

    /// Pin the panel's physical size (in mm). It wins over the backend's `DisplayInfo::physical_mm`.
    ///
    /// Supply the visible panel width and height when backend metadata is missing
    /// or inaccurate; physical-size accuracy depends on these values and host scale.
    #[must_use]
    pub fn physical_mm(mut self, width_mm: f32, height_mm: f32) -> Self {
        self.physical_mm = Some((width_mm, height_mm));
        self
    }

    /// The backend bundle. Not given, it is [`Services::builder`]'s default (`SystemClock` for the
    /// clock, `Null` for the rest).
    #[must_use]
    pub fn services(mut self, services: Services) -> Self {
        self.services = Some(services);
        self
    }

    /// Draw the status bar whole. The shell keeps only the Rect, the gate decisions,
    /// the item list and taps on the bar itself, and does not call the built-in rendering — the
    /// background is the painter's too.
    #[must_use]
    pub fn status_bar_painter(mut self, painter: crate::chrome::BarPainter) -> Self {
        self.status_bar_painter = Some(painter);
        self
    }

    /// **Place the status bar's items yourself** (rung 4). `layout` gets
    /// the bar and the rects as the shell would lay them out — one per item it would draw, in left,
    /// centre, right order, the ones the collapse left out empty — and changes the ones it wants;
    /// the shell draws and presses the items where the rects are, and keeps the measuring, the gates,
    /// the taps and [`StatusBar::item_rect`](crate::chrome::StatusBar::item_rect). See
    /// [`StatusLayoutCx`](crate::StatusLayoutCx).
    ///
    /// A [`status_bar_painter`](Self::status_bar_painter) draws the whole bar, items and all, so
    /// with one there is nothing for a layout to place: the layout is never called, and `build`
    /// says so once in the log.
    #[must_use]
    pub fn status_bar_layout(mut self, layout: crate::chrome::StatusLayout) -> Self {
        self.status_bar_layout = Some(layout);
        self
    }

    /// Draw the nav bar whole. Back and home are asked for by the painter through
    /// `cx.shell.back()` and `cx.shell.home()`.
    #[must_use]
    pub fn nav_bar_painter(mut self, painter: crate::chrome::BarPainter) -> Self {
        self.nav_bar_painter = Some(painter);
        self
    }

    /// **Place the nav bar's items yourself** (rung 4). `layout` gets
    /// the bar and the cells as the shell would lay them out — one per item, in `[nav_bar] items`
    /// order — and changes the ones it wants; the shell draws the items where the cells are, and
    /// keeps the gates, the presses, the taps and [`NavBar::item_rect`](crate::chrome::NavBar::item_rect).
    /// See [`NavLayoutCx`](crate::NavLayoutCx).
    ///
    /// A [`nav_bar_painter`](Self::nav_bar_painter) draws the whole bar, items and all, so with
    /// one there is nothing for a layout to place: the layout is never called, and `build` says so
    /// once in the log.
    #[must_use]
    pub fn nav_bar_layout(mut self, layout: crate::chrome::NavLayout) -> Self {
        self.nav_bar_layout = Some(layout);
        self
    }

    /// **Draw each toast yourself** (rung 5). The card is the
    /// painter's whole, background included; the shell keeps the queue, the hold, the fade and
    /// rise, and the tap that puts a toast away. See [`ToastCx`](crate::notify::ToastCx) — a card
    /// that needs more height than the floor says so with `set_height`.
    #[must_use]
    pub fn toast_painter(mut self, painter: crate::notify::ToastPainter) -> Self {
        self.notify_hooks.toast_painter = Some(painter);
        self
    }

    /// **Place the toasts yourself** (rung 4). `layout` gets the stack placed the
    /// built-in way — at rest, the oldest first — and moves what it wants; the shell adds the
    /// entry's rise on top and draws there. See [`ToastLayoutCx`](crate::notify::ToastLayoutCx).
    #[must_use]
    pub fn toast_layout(mut self, layout: crate::notify::ToastLayout) -> Self {
        self.notify_hooks.toast_layout = Some(layout);
        self
    }

    /// **Draw the heads-up banner yourself** (rung 5). The banner is the painter's whole;
    /// the shell keeps its slide in and out, its hold, its tap (which opens the notification) and
    /// its swipe up. See [`HeadsUpCx`](crate::notify::HeadsUpCx).
    #[must_use]
    pub fn heads_up_painter(mut self, painter: crate::notify::HeadsUpPainter) -> Self {
        self.notify_hooks.heads_up_painter = Some(painter);
        self
    }

    /// **Place the heads-up banner yourself** (rung 4). `layout` gets the banner's rect
    /// placed the built-in way, at rest, and moves or widens it; the height stays the banner's own.
    /// See [`HeadsUpLayoutCx`](crate::notify::HeadsUpLayoutCx).
    #[must_use]
    pub fn heads_up_layout(mut self, layout: crate::notify::HeadsUpLayout) -> Self {
        self.notify_hooks.heads_up_layout = Some(layout);
        self
    }

    /// **Place the keyboard's keys yourself** (rung 4; feature `osk`).
    /// `layout` gets the face on show and its keys placed the built-in way — one rect per key, in
    /// reading order — and moves what it wants; a key's hit area goes with its rect. What the keys
    /// are stays the [`OskLayout`](crate::osk::OskLayout)'s. See
    /// [`OskKeyLayoutCx`](crate::osk::OskKeyLayoutCx).
    #[cfg(feature = "osk")]
    #[must_use]
    pub fn osk_key_layout(mut self, layout: crate::osk::OskKeyLayout) -> Self {
        self.osk_hooks.key_layout = Some(layout);
        self
    }

    /// **Draw each keyboard key yourself** (rung 5, feature `osk`). The key is the
    /// painter's whole, its face and its label; the panel behind the keys, the press and what the
    /// key types stay the shell's. See [`OskKeyCx`](crate::osk::OskKeyCx).
    #[cfg(feature = "osk")]
    #[must_use]
    pub fn osk_key_painter(mut self, painter: crate::osk::OskKeyPainter) -> Self {
        self.osk_hooks.key_painter = Some(painter);
        self
    }

    /// **Place the shade's tiles yourself** (rung 4; feature
    /// `overlay`). `layout` gets the quick-settings tiles placed the built-in way, at rest — one
    /// rect per tile, in `[overlay] tiles` order — and moves what it wants; the shell draws each
    /// tile where its rect is and keeps the pull, the stop, the taps, the long presses, the gates
    /// and the row a tile opens below them. See
    /// [`ShadeTileLayoutCx`](crate::overlay::ShadeTileLayoutCx).
    #[cfg(feature = "overlay")]
    #[must_use]
    pub fn shade_tile_layout(mut self, layout: crate::overlay::ShadeTileLayout) -> Self {
        self.shade_hooks.tile_layout = Some(layout);
        self
    }

    /// **Draw each quick-settings tile yourself** (rung 5; feature
    /// `overlay`). `painter` is called once for every tile drawn, with its rect, label, icon,
    /// kind, state and whether it is lit, live, allowed and pressed, and draws the whole tile; the
    /// shell keeps where it goes (the built-in rows or a
    /// [`shade_tile_layout`](Self::shade_tile_layout)), its tap and long press, what a tap does
    /// and who may do it, and the row a tile opens. See
    /// [`ShadeTileCx`](crate::overlay::ShadeTileCx).
    #[cfg(feature = "overlay")]
    #[must_use]
    pub fn shade_tile_painter(mut self, painter: crate::overlay::ShadeTilePainter) -> Self {
        self.shade_hooks.tile_painter = Some(painter);
        self
    }

    /// **Draw the shade panel's ground yourself** (rung 5; feature
    /// `overlay`). `painter` draws what the built-in panel draws under its content — the plate,
    /// and a card's shadow, frosted backdrop and relief — and may set the colour the
    /// notification list fades into. The shell draws the content over it as before, and keeps the
    /// pull, the reveal, the stops and every press. See
    /// [`ShadePanelCx`](crate::overlay::ShadePanelCx).
    #[cfg(feature = "overlay")]
    #[must_use]
    pub fn shade_panel_painter(mut self, painter: crate::overlay::ShadePanelPainter) -> Self {
        self.shade_hooks.panel_painter = Some(painter);
        self
    }

    /// Draw one desktop cell. The hit testing, the press decision and the gate
    /// filtering stay the shell's, and [`crate::desktop::SlotCx`] hands over the cell Rect, the
    /// [`IconSlot`](crate::desktop::IconSlot), the press scale and whether the gate passed.
    #[must_use]
    pub fn slot_painter(mut self, painter: crate::desktop::SlotPainter) -> Self {
        self.slot_painter = Some(painter);
        self
    }

    /// The loader that makes a texture from a file path. **The crate does not decode
    /// images** — this hook is where an integrator's decoder is wired into the shell.
    ///
    /// Registering one brings `[desktop] wallpaper = "file:<path>"` to life. It is the way to put a
    /// different background in each shop without rebuilding the device, so on kiosks and signage
    /// this is usually the one. Replacing it at runtime is
    /// [`Shell::load_wallpaper`](crate::Shell::load_wallpaper).
    ///
    /// ```no_run
    /// # fn main() -> fairing::Result<()> {
    /// # let (ctx, config): (egui::Context, fairing::config::ShellConfig) = todo!();
    /// let shell = fairing::Shell::builder(config)
    ///     .image_loader(fairing::once(Box::new(|ctx: &egui::Context, path: &std::path::Path| {
    ///         // `image` is an **integrator** dependency. Any decoder will do.
    ///         let bytes = std::fs::read(path).map_err(|e| fairing::Error::Io {
    ///             path: path.display().to_string(),
    ///             message: e.to_string(),
    ///         })?;
    ///         let rgba = image::load_from_memory(&bytes)
    ///             .map_err(|e| fairing::Error::Image(e.to_string()))?
    ///             .to_rgba8();
    ///         let size = [rgba.width() as usize, rgba.height() as usize];
    ///         let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    ///         Ok(ctx.load_texture(path.to_string_lossy(), image, egui::TextureOptions::LINEAR))
    ///     })))
    ///     .build(&ctx)?;
    /// # let _ = shell;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn image_loader(mut self, loader: crate::desktop::ImageLoader) -> Self {
        self.image_loader = Some(loader);
        self
    }

    /// Set the wallpaper from code, taking precedence over `[desktop] wallpaper`.
    ///
    /// The config file is the default for when an integrator has not decided in code, and this hook
    /// covers it. To read one from a file, wire up [`ShellBuilder::image_loader`] and write
    /// `wallpaper = "file:…"` in the config, or wrap a texture you already hold in
    /// [`Wallpaper::owned`](crate::desktop::Wallpaper::owned) and hand it over here.
    ///
    /// ```no_run
    /// # fn main() -> fairing::Result<()> {
    /// use fairing::desktop::Wallpaper;
    /// # let (ctx, config): (egui::Context, fairing::config::ShellConfig) = todo!();
    /// let shell = fairing::Shell::builder(config)
    ///     .wallpaper(Wallpaper::Gradient {
    ///         top: egui::Color32::from_rgb(0x10, 0x18, 0x28),
    ///         bottom: egui::Color32::from_rgb(0x04, 0x06, 0x0A),
    ///     })
    ///     .build(&ctx)?;
    /// # let _ = shell;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn wallpaper(mut self, wallpaper: crate::desktop::Wallpaper) -> Self {
        self.wallpaper = Some(wallpaper);
        self
    }

    /// **Turn one set of the crate's default assets on in a single line**.
    ///
    /// It sets the palette pair and the wallpaper together — all it does is shorten two lines to
    /// one.
    ///
    /// | | Palette | Wallpaper |
    /// |---|---|---|
    /// | [`Preset::Base`](crate::theme::Preset::Base) | Neutral dark/light | A flat `Background` role |
    /// | [`Preset::Abyss`](crate::theme::Preset::Abyss) | The deep sea drawn from the manta art | The procedural deep sea (feature `brand`) |
    /// | [`Preset::Linen`](crate::theme::Preset::Linen) | Warm neutral surfaces with a sage accent | A flat `Background` role |
    /// | [`Preset::Signal`](crate::theme::Preset::Signal) | Achromatic dark chrome; colour only for status. **Dark only** | A flat `Background` role |
    /// | [`Preset::Contrast`](crate::theme::Preset::Contrast) | Black on white, 2 du outlines, no shadows, statuses with a shape. **Light only** | A flat `Background` role |
    ///
    /// A preset is its tokens as well as its colours: the shell resolves
    /// [`Preset::control_spec`](crate::theme::Preset::control_spec) and
    /// [`Preset::elevation_spec`](crate::theme::Preset::elevation_spec) unless
    /// [`ShellBuilder::control_spec`] / [`ShellBuilder::elevation_spec`] gave others. Under a
    /// one-mode preset the dark/light switch is inert ([`Shell::set_theme_dark`]).
    ///
    /// Without a configured or builder-selected art preset, the default uses a
    /// neutral palette and flat background rather than the manta and deep-sea art.
    ///
    /// To override a piece at a time, call [`ShellBuilder::palettes`] or
    /// [`ShellBuilder::wallpaper`] **after** this. The later call wins. Guide 09 §8 has a table of
    /// supported branding customization points and protected-shell restrictions.
    ///
    /// ```no_run
    /// # fn main() -> fairing::Result<()> {
    /// use fairing::theme::Preset;
    /// # let (ctx, config): (egui::Context, fairing::config::ShellConfig) = todo!();
    /// # let (my_dark, my_light) =
    /// #     (fairing::theme::Palette::dark(), fairing::theme::Palette::light());
    /// let shell = fairing::Shell::builder(config)
    ///     .preset(Preset::Abyss)          // one set of the crate's defaults
    ///     .palettes(my_dark, my_light)    // only the colours ours (the deep sea stays)
    ///     .build(&ctx)?;
    /// # let _ = shell;
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn preset(mut self, preset: crate::theme::Preset) -> Self {
        use crate::theme::{Palette, Preset};
        self.palettes = Some((
            Palette::preset(preset, true),
            Palette::preset(preset, false),
        ));
        // A preset is its tokens and its mode as well as its colours: `build` resolves the
        // preset's control and elevation specs (unless `control_spec` / `elevation_spec` gave
        // others) and, for a preset drawn in one mode only, starts in that mode with its palette.
        self.preset = Some(preset);
        // **Inside** the crate `#[non_exhaustive]` does not apply, so this is an exhaustive match —
        // adding a preset has the compiler catch this place.
        self.wallpaper = Some(match preset {
            Preset::Abyss => abyss_wallpaper(),
            // **Flat, for two different reasons.** Base is neutral and has no picture to draw;
            // Linen has one available and declines it, because an image behind an appliance's
            // controls competes with the room the appliance is standing in.
            // Signal and Contrast are flat for a third: a picture is colour, and in both a colour
            // on the glass has to mean something.
            Preset::Base | Preset::Linen | Preset::Signal | Preset::Contrast => {
                crate::desktop::Wallpaper::Solid(crate::theme::ColorRole::Background)
            }
        });
        self
    }

    /// Build the shell. `ctx` is the context [`Waker`] will wrap.
    ///
    /// # Errors
    /// Config validation failure ([`crate::Error::Config`]) — a value out of range, legacy
    /// multi-level mode with no `default_gate`, or a bad role name or colour format in
    /// `[theme.palette]`.
    // Every part of the shell is assembled in one place — split up, the order between the parts (fonts →
    // theme → services → the handle) is scattered across several functions and reads worse.
    #[expect(clippy::too_many_lines, reason = "as long as the part count")]
    pub fn build(self, ctx: &egui::Context) -> Result<Shell> {
        let Self {
            mut config,
            recovery_ui,
            command_capacity,
            commands_per_update,
            toast_capacity,
            toast_overflow,
            services,
            theme,
            palettes,
            preset,
            fonts,
            translations,
            scale_policy,
            metrics_spec,
            component_spec,
            control_spec,
            elevation_spec,
            physical_mm,
            status_bar_painter,
            status_bar_layout,
            nav_bar_painter,
            nav_bar_layout,
            notify_hooks,
            #[cfg(feature = "osk")]
            osk_hooks,
            #[cfg(feature = "overlay")]
            shade_hooks,
            slot_painter,
            image_loader,
            wallpaper,
            authenticator,
            lock_screen_painter,
            unlock_prompt_painter,
            recents,
            widget_painters,
            gesture_handle_painter,
        } = self;
        config.validate()?;
        let rail_alarm = config.shell.structure == crate::config::ShellStructure::RailAlarm;
        if rail_alarm {
            // The structure is the rail, the band and the main area, and nothing else: the two
            // bars, the icon rail, the overview and the split are off whatever the rest of the
            // config says, so `Shell::config` reports what is in force.
            config.status_bar.enabled = false;
            config.nav_bar.enabled = false;
            config.workspace.split = false;
            config.workspace.overview = false;
            "none".clone_into(&mut config.desktop.rail);
        }
        if !(1..=crate::inbox::MAX_BOUNDED_CAPACITY).contains(&command_capacity) {
            return Err(crate::Error::Config(
                "command_queue_capacity must be 1..=65536".into(),
            ));
        }
        if commands_per_update == 0 || commands_per_update > crate::inbox::MAX_BOUNDED_CAPACITY {
            return Err(crate::Error::Config(
                "max_commands_per_update must be 1..=65536".into(),
            ));
        }
        if toast_capacity > crate::inbox::MAX_BOUNDED_CAPACITY {
            return Err(crate::Error::Config(
                "toast_queue_capacity must be 0..=65536".into(),
            ));
        }
        if status_bar_painter.is_some() && status_bar_layout.is_some() {
            log::warn!("status_bar_layout is never called: status_bar_painter draws the whole bar");
        }
        // Rung 5 beats rung 4: a painter draws the items wherever it likes.
        let nav_bar_layout = if nav_bar_painter.is_some() && nav_bar_layout.is_some() {
            log::warn!("nav_bar_layout is never called: nav_bar_painter draws the whole bar");
            None
        } else {
            nav_bar_layout
        };
        // **The environment is read here and nowhere else** — once, before anything is sized.
        // IO inside a frame is banned, and an environment that changed mid-run would move every
        // dimension in the shell at once.
        let env_scale = super::env_scale::EnvScale::from_env(&scale_policy);
        let scale_policy = env_scale.apply(scale_policy);
        if let Some(win) = env_scale.win {
            // Always warned, never silent: a device whose scale came from the environment rather
            // than from its own configuration is a device someone has changed by hand.
            log::warn!(
                "[scale] {} overrides the configured density (ScalePolicy::allow_env forbids it)",
                win.var()
            );
        }
        let mut access = Access::from_config(&access_config(&config))?;
        let theme_injected = theme.is_some();
        let metrics_spec = resolve_metrics_spec(metrics_spec, theme_injected, &config);
        let preset = active_preset(preset, theme_injected, palettes.is_some(), &config);
        let chosen_in_code = preset.is_some_and(|(_, in_code)| in_code);
        let preset = preset.map(|(preset, _)| preset);
        let (mut theme, palettes) = resolve_theme(theme, palettes, &config)?;
        start_in_fixed_mode(&mut theme, &palettes, preset, chosen_in_code);
        // Install configured definitions before applying the style, including regular-face
        // fallbacks for the strong family even when the supplied font set is empty.
        // Startup frame checks can restore family names after host definition replacement.
        fonts.install(ctx, crate::SHELL_UI);
        if !fonts.has_bold() {
            // egui's own face has one weight, so the titles come out flat and nothing on the
            // screen says why.
            log::warn!(
                "[fonts] no bold face is registered, so screen titles and other strong text draw in the regular weight. Add one with ShellBuilder::font(FontSource::from_path(\"bold\", path)?.families(FontFamilies::Strong).priority(FontPriority::First)) - fairing::fonts::strong_font() finds a system bold (guide 01 §4.2)"
            );
        }
        theme.apply(ctx, crate::SHELL_UI);
        let mut services = services.unwrap_or_else(|| Services::builder().build());
        let waker = Waker::new(ctx);
        services.attach(&waker);
        if let Some(mut authenticator) = authenticator {
            authenticator.attach(waker.clone());
            access.install_authenticator(authenticator);
        } else if let Some(table) = access.authenticator_mut() {
            table.attach(waker.clone());
        }
        // Every session timer is measured on the shell's clock, which starts here.
        let mono = Instant::now();
        access.start_clock(mono);
        let (handle, rx) = ShellHandle::pair(waker, command_capacity)
            .map_err(|error| crate::Error::Config(error.to_string()))?;
        let mut desktop = DesktopView::from_config(&config.desktop);
        load_file_wallpaper(ctx, &config.desktop, &mut desktop, image_loader.as_ref());
        // A wallpaper given in code is stronger than the config — `[desktop] wallpaper` is the default for
        // when the integrator did not decide.
        if let Some(wallpaper) = wallpaper {
            desktop.set_wallpaper(wallpaper);
        }
        if let Some(painter) = slot_painter {
            desktop.set_slot_painter(painter);
        }
        let mut status_bar = StatusBar::from_config(&config.status_bar);
        if let Some(layout) = status_bar_layout {
            status_bar.set_layout(layout);
        }
        // `[status_bar] clock_format` names the clock's **shape**, and the hour convention
        // that comes with it is the device's starting point. The `ui.clock_12h` setting is what the
        // owner turns afterwards, so it is seeded from the config here rather than defaulting to
        // 24-hour — otherwise `clock_format = "hm12"` would be quietly overruled on the first frame
        // by a setting nobody had written.
        let mut settings = SettingsView::default();
        settings.set(
            crate::settings::keys::UI_CLOCK_12H,
            crate::settings::SettingValue::Bool(
                status_bar
                    .configured_clock()
                    .is_some_and(crate::time::ClockFormat::hour12),
            ),
        );
        // A one-mode preset reports itself, so a screen offering the dark/light choice can show
        // it as unavailable, and `theme.dark` reads as the mode on the glass from the first frame.
        if let Some(fixed) = preset.and_then(Preset::fixed_mode) {
            use crate::settings::{keys, SettingValue};
            settings.set(keys::THEME_MODE_FIXED, SettingValue::Bool(true));
            settings.set(keys::THEME_DARK, SettingValue::Bool(fixed));
        }
        let mut nav_bar = NavBar::from_config(&config.nav_bar);
        // The single source of the bar heights is the theme tokens (with a theme built from the config, the values are the same).
        status_bar.height = theme.metrics.status_bar_height;
        nav_bar.height = theme.metrics.nav_bar_height;
        let tokens = theme.motion;
        let gestures = gesture_engine(&config, &tokens);
        // The corner zone is never smaller than the finger: `[gesture] emergency_corner_px` is a
        // du floor, and a gloved finger's target is larger than its default.
        let guard = PolicyDriver::new(
            Duration::from_millis(config.gesture.emergency_ms),
            config
                .gesture
                .emergency_corner_px
                .max(theme.metrics.touch_target),
        );
        #[cfg_attr(not(feature = "overlay"), allow(unused_mut))]
        let mut overlay =
            OverlaySlot::from_config(&config.overlay, config.notify.dismiss_button, &tokens);
        #[cfg(feature = "overlay")]
        shade_hooks.install(&mut overlay.0);
        #[cfg_attr(not(feature = "osk"), allow(unused_mut))]
        let mut osk = OskSlot::from_config(&config.osk);
        #[cfg(feature = "osk")]
        osk_hooks.install(&mut osk.0);
        let notifications = NotificationCenter::new(usize::from(config.notify.max_items));
        let mut toasts = ToastQueue::new(
            usize::from(config.notify.max_visible),
            Duration::from_millis(config.notify.toast_ms),
        )
        .with_pending_capacity(toast_capacity)
        .with_overflow_policy(toast_overflow);
        let mut heads_up = HeadsUp::new(theme.metrics.heads_up_height);
        notify_hooks.install(&mut toasts, &mut heads_up);
        let theme_fade = ThemeFade::idle(theme.palette);
        // The config was validated above, so the axis reads; `auto` where it somehow does not.
        let mut workspace = Workspace::new();
        workspace.set_split_axis(config.workspace.axis().ok().flatten());
        if rail_alarm {
            workspace.set_bare(true);
            workspace.set_deep_header(super::rail_alarm::BACK.y);
        }
        let rail_alarm = rail_alarm
            .then(|| Box::new(super::rail_alarm::RailAlarmState::new(&config.rail_alarm)));
        let back_edges = config
            .nav_bar
            .back_edges
            .iter()
            .filter_map(|e| crate::gesture::Edge::parse(e))
            .fold(
                crate::gesture::EdgeMask::NONE,
                crate::gesture::EdgeMask::with,
            );
        let strings = strings_for(&config.shell.locale, translations);
        let mut prompt = crate::access::prompt::Prompt::default();
        if let Some(painter) = lock_screen_painter {
            prompt.set_lock_screen_painter(painter);
        }
        if let Some(painter) = unlock_prompt_painter {
            prompt.set_unlock_prompt_painter(painter);
        }
        Ok(Shell {
            desktop,
            status_bar,
            nav_bar,
            strings,
            script_checked: None,
            config,
            theme,
            // The builder just called `theme.apply(ctx)`, so egui is already in step.
            theme_dirty: false,
            palettes,
            hidden: Vec::new(),
            hidden_remaining: std::collections::BTreeMap::new(),
            tap_press: None,
            gesture_regions: Vec::new(),
            region_zones: crate::gesture::RegionZones::NONE,
            region_frame_deferred: false,
            region_track: None,
            region_out: crate::gesture::RegionOut::default(),
            last_screen: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 480.0)),
            services,
            access,
            registry: Registry::new(),
            workspace,
            animations: AnimationStore::new(),
            icons: IconSet::new(),
            settings,
            pending_bools: std::collections::BTreeMap::new(),
            handle,
            rx,
            commands_per_update,
            events: Vec::new(),
            requests: Vec::new(),
            layout: Layout::default(),
            faulted: false,
            recovery_ui,
            restart_requested: false,
            boundary_active: false,
            frame_no: 0,
            last_dt: 0.0,
            mono,
            session_clock: crate::access::SessionClock::new()
                .map_err(|error| crate::Error::Config(error.to_string()))?,
            clock_wall: mono,
            logic_state: None,
            stale_wake_frames: 0,
            font_waits: 0,
            status_bar_painter,
            nav_bar_painter,
            nav_bar_layout,
            recents_painters: recents,
            widget_painters: widget_painters.unwrap_or_default(),
            handle_painter: gesture_handle_painter,
            image_loader,
            nav_item_checks: Vec::new(),
            rail_alarm,
            last_touch: None,
            mouse_active: false,
            bar_rows: Vec::new(),
            scale_policy,
            metrics_spec,
            component_spec: component_spec
                .or_else(|| (!theme_injected).then(ComponentSpec::default)),
            // The active preset's tokens, where the integrator gave none of their own: a preset
            // chosen in code brings them even over an injected theme, and for every preset but
            // Contrast they are the defaults this used to name.
            control_spec: control_spec
                .or_else(|| preset.filter(|_| chosen_in_code).map(Preset::control_spec))
                .or_else(|| {
                    (!theme_injected)
                        .then(|| preset.map_or_else(ControlSpec::default, Preset::control_spec))
                }),
            elevation_spec: elevation_spec
                .or_else(|| {
                    preset
                        .filter(|_| chosen_in_code)
                        .map(Preset::elevation_spec)
                })
                .or_else(|| {
                    (!theme_injected)
                        .then(|| preset.map_or_else(ElevationSpec::default, Preset::elevation_spec))
                }),
            theme_mode_lock: preset.and_then(Preset::fixed_mode),
            // The integrator's pin still beats the environment — see `env_scale`'s module docs on
            // why that way round. `env_px_per_mm` carries `FAIRING_PPI`, which is already a
            // density; `FAIRING_PHYSICAL_MM` joins the pin's own slot and is told apart by
            // `env_physical_mm`, because both need the root rect before they are one.
            physical_mm_pin: physical_mm.or_else(|| env_scale.physical_mm()),
            env_physical_mm: physical_mm.is_none() && env_scale.physical_mm().is_some(),
            env_px_per_mm: env_scale.px_per_mm(),
            scale: crate::unit::Scale::identity(),
            committed_ppp: 1.0,
            gestures,
            guard,
            overlay,
            osk,
            notifications,
            toasts,
            display_status: crate::memory::DisplayStatus::default(),
            heads_up,
            theme_fade,
            overlay_was_closed: true,
            focus_covered: false,
            prompt,
            pending_auth: None,
            after_lock: None,
            osk_was_shown: false,
            split_was: false,
            bottom_held: false,
            back_edges,
        })
    }
}

/// The string table: the built-in ones and the integrator's, set to `[shell] locale`.
fn strings_for(locale: &str, translations: Vec<Translations>) -> Strings {
    let strings = translations
        .into_iter()
        .fold(Strings::new(locale), Strings::with);
    if !strings.has_locale(locale) {
        log::warn!(
            "[shell] locale = \"{locale}\" has no table - the text stays in English (add one with ShellBuilder::translations)"
        );
    }
    strings
}

/// `[access]` as the session reads it: `[shell] idle_lock_secs`, the key's old home, still counts
/// where `[access]` leaves it at 0 — with a warning, so the config gets moved.
fn access_config(config: &ShellConfig) -> crate::config::AccessConfig {
    let mut access = config.access.clone();
    let old = config.shell.idle_lock_secs;
    if old > 0 {
        if access.idle_lock_secs == 0 {
            log::warn!(
                "[shell] idle_lock_secs = {old} is read as [access] idle_lock_secs - move it there"
            );
            access.idle_lock_secs = old;
        } else if access.idle_lock_secs != old {
            log::warn!(
                "[shell] idle_lock_secs = {old} is ignored - [access] idle_lock_secs = {} is the key",
                access.idle_lock_secs
            );
        }
    }
    access
}

/// Settle the one theme and the palette pair. There are only three branches —
///
/// | Input | The pair | What happens to the config |
/// |---|---|---|
/// | [`ShellBuilder::palettes`] | Exactly as given | `[theme] preset` · `[theme.palette]` ignored, with a warning |
/// | [`ShellBuilder::theme`] | `(t.palette, t.palette)` | `warn_ignored_theme_config` warns |
/// | From the config | `(preset(p, true), preset(p, false))` with `[theme.palette]` applied to **both** | — |
///
/// The second branch, where both sides of the pair become the same, is what fixes the old bug — an
/// injected palette no longer vanishes into the neutral one at the first theme toggle.
///
/// Injecting a theme leaves the config's theme setting doing nothing, and ignoring that silently
/// would leave only "why is the colour not changing?" behind (the surface-the-error
/// principle) — hence the warning.
fn resolve_theme(
    theme: Option<Theme>,
    palettes: Option<(Palette, Palette)>,
    config: &ShellConfig,
) -> Result<(Theme, (Palette, Palette))> {
    let injected = theme.is_some();
    let theme = match theme {
        Some(theme) => {
            warn_ignored_theme_config(config);
            theme
        }
        None => config.build_theme()?,
    };
    let pair = match palettes {
        Some(pair) => {
            log::warn!(
                "a palette pair was injected, so [theme] preset and [theme.palette] are ignored"
            );
            pair
        }
        // With a theme injected, its palette is both sides — a toggle does not overturn the colours.
        None if injected => (theme.palette, theme.palette),
        None => {
            let preset = crate::theme::Preset::parse(&config.theme.preset).ok_or_else(|| {
                // Read from `Preset::ALL`, so a new preset cannot be left out of the message.
                let known: Vec<&str> = crate::theme::Preset::ALL
                    .iter()
                    .map(|preset| preset.as_str())
                    .collect();
                crate::Error::Config(format!(
                    "[theme] preset = \"{}\" is not a known preset ({})",
                    config.theme.preset,
                    known.join(" | ")
                ))
            })?;
            let mut dark = Palette::preset(preset, true);
            let mut light = Palette::preset(preset, false);
            dark.apply_overrides(&config.theme.palette)?;
            light.apply_overrides(&config.theme.palette)?;
            (dark, light)
        }
    };
    Ok((theme, pair))
}

fn warn_ignored_theme_config(config: &ShellConfig) {
    log::warn!(
        "a Theme was injected, so [shell] theme = \"{}\" is ignored",
        config.shell.theme
    );
    if !config.theme.palette.is_empty() {
        log::warn!(
            "a Theme was injected, so the {} [theme.palette] overrides are ignored too",
            config.theme.palette.len()
        );
    }
}

/// Assemble the gesture engine from motion tokens and gesture configuration.
/// The values come from two places only: the motion tokens and `[gesture]`.
fn gesture_engine(config: &ShellConfig, tokens: &crate::theme::MotionTokens) -> GestureEngine {
    GestureEngine::new(GestureTuning {
        slop_px: tokens.slop_px,
        tap: tokens.tap,
        long_press: tokens.long_press,
        hold: Duration::from_millis(config.gesture.hold_ms),
        fling_px_s: tokens.fling_px_s,
        enabled: config.gesture.enabled,
    })
}

/// Which metrics spec to use (the ladder).
///
/// With a theme injected whole, its `metrics` wins — theme injection is a rung above tokens on the
/// ladder. Given `metrics_spec` as well, that one wins again. `None` means "the shell does not
/// touch it".
fn resolve_metrics_spec(
    spec: Option<MetricsSpec>,
    theme_injected: bool,
    config: &ShellConfig,
) -> Option<MetricsSpec> {
    let pinned = pinned_bar_sizes(config);
    match (spec, theme_injected) {
        (Some(spec), _) => {
            warn_ignored_bar_sizes(&pinned, "ShellBuilder::metrics_spec sets them");
            Some(spec)
        }
        (None, true) => {
            warn_ignored_bar_sizes(&pinned, "an injected Theme sets them");
            None
        }
        // The crate's spec, with what `[status_bar]`/`[nav_bar]` pin laid over it — the TOML used
        // to be overwritten by these defaults every frame and so did nothing.
        (None, false) => {
            let mut spec = MetricsSpec::default();
            let du = |v: f32| Span::fixed(Dim::du(v));
            if let Some(h) = config.status_bar.height {
                spec.status_bar_height = du(h).pinned();
            }
            if let Some(s) = config.status_bar.icon_size {
                spec.status_icon_size = du(s).pinned();
            }
            if let Some(h) = config.nav_bar.height {
                spec.nav_bar_height = du(h).pinned();
            }
            Some(spec)
        }
    }
}

/// The `[status_bar] height`, `[status_bar] icon_size` and `[nav_bar] height` the TOML gives.
fn pinned_bar_sizes(config: &ShellConfig) -> Vec<&'static str> {
    [
        (config.status_bar.height, "[status_bar] height"),
        (config.status_bar.icon_size, "[status_bar] icon_size"),
        (config.nav_bar.height, "[nav_bar] height"),
    ]
    .into_iter()
    .filter_map(|(value, key)| value.map(|_| key))
    .collect()
}

/// Code is the higher rung of the ladder: what it sets, the TOML does not — but the
/// TOML is not silently dropped either.
fn warn_ignored_bar_sizes(keys: &[&str], why: &str) {
    if !keys.is_empty() {
        log::warn!("{} ignored: {why}", keys.join(", "));
    }
}

/// Read `[desktop] wallpaper = "file:…"` through the integrator's loader and put it up as the
/// wallpaper.
///
/// A reported loader error is logged and leaves the `background` fallback selected
/// by `wallpaper_from_config`. This handles the loader's returned error, not other
/// startup failures or an unwind inside application decoding code.
///
/// The decode happens **once**, here — outside the frame loop, so even a large original is done
/// before the first screen appears.
fn load_file_wallpaper(
    ctx: &egui::Context,
    cfg: &crate::config::DesktopConfig,
    view: &mut DesktopView,
    loader: Option<&crate::desktop::ImageLoader>,
) {
    let Some(path) = cfg.wallpaper.strip_prefix("file:") else {
        return;
    };
    let Some(loader) = loader else {
        log::warn!(
            "[desktop] wallpaper = \"{}\" needs a `ShellBuilder::image_loader` - \
             using background instead (the crate does not decode images, guide 09 §1)",
            cfg.wallpaper
        );
        return;
    };
    let fit = crate::desktop::Fit::parse(&cfg.wallpaper_fit).unwrap_or_else(|| {
        log::warn!(
            "[desktop] wallpaper_fit = \"{}\" is none of cover, contain or stretch - using cover",
            cfg.wallpaper_fit
        );
        crate::desktop::Fit::Cover
    });
    let Some(result) =
        fairing_widgets::kernel::scoped2(loader.by_ref(), ctx, std::path::Path::new(path))
    else {
        return;
    };
    match result {
        Ok(texture) => view.set_wallpaper(crate::desktop::Wallpaper::owned(texture, fit)),
        Err(e) => log::error!(
            "[desktop] wallpaper = \"file:{path}\" could not be read: {e} - falling back to background"
        ),
    }
}

/// The wallpaper [`ShellBuilder::preset`] uses for [`Preset::Abyss`](crate::theme::Preset::Abyss).
///
/// With the `brand` feature off, the drawing code is compiled out, so it warns and falls back to a
/// flat colour — the config and the palette are outside the feature gate, so the
/// colours survive.
fn abyss_wallpaper() -> crate::desktop::Wallpaper {
    #[cfg(feature = "brand")]
    {
        crate::brand::abyss_wallpaper(crate::brand::AbyssParams::default())
    }
    #[cfg(not(feature = "brand"))]
    {
        log::warn!(
            "preset is Abyss but the `brand` feature is off - keeping the palette, the background stays flat"
        );
        crate::desktop::Wallpaper::Solid(crate::theme::ColorRole::Background)
    }
}

/// The preset in force, and whether it was chosen in code ([`ShellBuilder::preset`]) rather than
/// read from `[theme] preset`.
///
/// The config's preset counts only when nothing in code replaced what it describes: an injected
/// theme or palette pair makes `[theme] preset` a dead letter (and `resolve_theme` says so).
fn active_preset(
    chosen: Option<Preset>,
    theme_injected: bool,
    palettes_injected: bool,
    config: &ShellConfig,
) -> Option<(Preset, bool)> {
    if let Some(preset) = chosen {
        return Some((preset, true));
    }
    if theme_injected || palettes_injected {
        return None;
    }
    Preset::parse(&config.theme.preset).map(|preset| (preset, false))
}

/// A preset drawn in one mode only ([`Preset::fixed_mode`]) and chosen in code starts in that
/// mode with its own palette and tokens.
///
/// From the config this is already so — `ShellConfig::build_theme` reads the preset. Chosen with
/// [`ShellBuilder::preset`] the theme was built from the *config's* preset, and since the
/// dark/light switch is inert for these presets the pair would otherwise never reach the screen.
fn start_in_fixed_mode(
    theme: &mut Theme,
    palettes: &(Palette, Palette),
    preset: Option<Preset>,
    chosen_in_code: bool,
) {
    let Some((preset, dark)) = preset.and_then(|p| p.fixed_mode().map(|dark| (p, dark))) else {
        return;
    };
    theme.dark = dark;
    if chosen_in_code {
        theme.palette = if dark { palettes.0 } else { palettes.1 };
        let identity = crate::unit::Scale::identity();
        theme.control = preset.control_spec().resolve(&identity);
        theme.elevation = preset.elevation_spec().resolve(&identity);
    }
}
