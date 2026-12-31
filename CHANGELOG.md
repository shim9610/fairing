# Changelog

Notable changes to the fairing crates are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). From 0.1.0 the crates follow
[Semantic Versioning](https://semver.org/). APIs may change between beta releases.

## 0.3.0-beta.1 (unreleased)

### Breaking changes

- Use `PermissionKey<Domain>` for protected registration and typed grants. Supply the key
  explicitly to `add_screen(id, key, screen)` and `ElementTree::leaf(key, element)`.
  Use `add_tracked_screen` or `tracked_leaf` with `Rc<Cell<_>>` for changing requirements.
  The shell reads the value without running application metadata callbacks.
- Settings registration takes a default key and a slice of screen ID overrides.
  See the [migration guide](docs/guide/10-migration.md#issuer-controlled-sessions).
- Draw built-in controls with `widgets::show(widget, ui, cx)` in place of
  `widget.show(ui, cx)`. Only the sealed built-in controls are accepted.
- Helpers without a widget context take a `SecurityContext` as their last argument,
  for example `cx.security()`. Build a standalone context with
  `WidgetCx::standalone(..)`; there is no default context.
- Application callbacks are opaque carriers: wrap shell painters, layout hooks,
  wallpaper, image loaders, runner events, recovery, the raw runner UI, screen
  factories, `test_shell`, `Cx::with_app` and queue factories with `fairing::once`
  (boxed where the guide says so). A bare closure no longer implements `Screen`.
  A zero-argument factory takes unit, and a denied queue factory returns
  `QueueErrorKind::Denied`.
- Replace `binding.run(cx, body)` and `binding.render(ui, cx, body)` with
  `binding.bind_once(..).execute(cx)`, or `bind_action` for an `OnceAction`.
  Execution consumes the action even when it is denied.
- Layout callbacks take an opaque wrapper such as `layout::content`, and
  result-bearing layout operations return `None` when the policy denies them.
  See [Updating to 0.3.0-beta.1](docs/guide/10-migration.md#updating-to-030-beta1).
- Upgrade egui/eframe and their paint crates from 0.37.0 to 0.38.1. Applications that
  depend on egui directly must use 0.38 too. `ColorImage` fields are private in egui 0.38:
  build images with its constructors and read them through `resolution()` and `pixels()`.
  The minimum Rust version stays 1.95.

### Security

- A screen the session may no longer see is taken off the display at once even when it was
  already closing through a back swipe or a relaunch fade. It was drawn until the animation ended.
- Every built-in control call checks the live authority path and renders only from a
  single-use approval. Revoking the session between two controls denies the second.
- Each call of a registered callback checks the current policy again, and the carrier
  keeps the callback body private. An admission is not stored for later calls.
- Delayed on-screen keyboard edits are revoked when the session changes, the screen
  locks, an authentication prompt opens or is cancelled, or the authenticator is
  replaced.
- Confine backend command dispatch to private execution with separate consumable
  commands for trusted hosts, settings, notification sounds and power operations.
  Recheck pending setting authority before issuing a command.
- Queued protected requests are released only by a check of the live session. Their
  payload cannot be read before that check, and a request is released at most once.
- Credential administration runs in a dedicated kernel that reads the session again for
  every operation. Under a level ceiling an ID that is not in the current list is refused
  before the authenticator is called, a new ID cannot shadow an entry above the ceiling,
  and the list is read again after each accepted change. Token mode refuses a batch
  that has no retained admission.
- Without session tokens, a Wi-Fi scan and Bluetooth discovery, connection, pairing and
  pairing replies now require the gate of that operation at the current level. They
  were previously issued without a check of that gate.
- A quarantined shell commits no power request and plays no notification cue.
- Without session tokens, the credential entries are no longer listed from the
  authenticator while the session is below the gate of `settings.credentials`. They are
  listed again once the session passes that gate.
- A built-in setting write is built from its key after the live session is read again.
  Without session tokens, a radio or mute target that waited behind an unacknowledged
  command is no longer sent after the session drops below the setting's gate, and
  airplane mode is refused when the session may not switch both radios.
- `PinTable`: only a right credential of the highest level the tables grant clears the count
  of wrong attempts. A lower one used to clear it, so its holder could log in and get a fresh
  allowance against a higher credential. Wrong attempts by holders of lower credentials now
  add up across logins until a lockout or a login at the highest level.
- A session no longer outlives its timeout when activity was stamped later than the shell's
  own clock.

### Fixed

- `Shell::cancel_authentication` no longer takes the lock screen down. It cancels the check under way, drops what waited behind the lock and asks again.
- A lock screen stays up when its check is cancelled, a new subject arrives or a token session
  logs out while the authenticator offers no method. It keeps the methods it showed and starts
  a new check. Before, a new subject left the previous person's check pending, and the other two
  took the lock screen down without `LockScreenToggled(false)`.
- An action that waited behind the lock screen is dropped when an authenticator that offers no
  method replaces the one it waited for.
- No credential reaches the authenticator while a lockout it set is running.
- The overview, a thrown card and a split finish when their `[motion]` duration is 0 with
  `reduce` off. Back no longer stays on the overview, and split panes get their lifecycle events.
- A split in a window squeezed smaller than its divider no longer panics under a very thin
  status bar.
- A desktop with an automatic grid no longer goes blank when its window grows until the icons
  take fewer pages while a later page is on show. It shows the last page.
- What is asked during a workspace transition now reaches its target:
  - Launching a screen whose split pane is closing, or while a task slide lands, shows that screen.
  - Back or `cx.finish` during a task slide or on the way home ends that one screen, not
    screens of another task, and is no longer dropped.
  - Pressing the split control on the way home no longer leaves later launches hidden.
  - A split called back on its way home resumes both screens.
  - A screen that opens another from its own pane does so while a pane is still coming in.
  - Tapping a card while another is flying out shows the task that was tapped, not the one after
    it. Two cards in the air both end when the overview closes at once.
  - Tapping a card or pressing home while a screen is closing under the cards no longer leaves it
    sliding over the desktop, or a screen on show without `Resumed`.
  - A card or a task slide keeps its task when the first screen of that task closes.
  - With the rail, a screen brought back while a swap was taking it away is drawn once, and a
    removed screen no longer stays on the glass until the swap ends.
  - Evicting a background screen no longer cuts a closing pane's animation short.
- A resident screen replaced while it fades out or leaves with a swap gets its own `Destroyed`.
  The new screen used to get it.
- A screen that comes up under the shade or the unlock prompt is `Paused` until they go. A screen
  sent to the background before it heard `Resumed` is `Stopped`, so `evict_after` applies to it.
- `dismiss_notification` takes the notification's heads-up banner down with it. The banner
  used to stay up, and offer a tap, for a notification the centre no longer held.
- A toast comes back down on the frame the one above it goes. It used to stay lifted until
  some other frame came.
- With `motion.reduce`, a tapped toast asks for the frame that removes it. It used to keep its
  place, and the next toast waiting, until some other frame came.
- A heads-up banner that a layout takes off the screen while a finger rests on it still times
  out.
- A frame time that is not a number no longer keeps a tween or a spring from ending. The time
  it had spent became not a number too, and the motion ran for good. A gesture frame and a
  `ProgressBar::heartbeat` wait take such a time, or one too long to hold, without a panic.
- A card with an infinite or enormous rect no longer takes memory until the process ends.
- Sizes that leave no room (a prompt over a very short cover, a wallpaper safe area, a slider
  track given inside out, the wheel's fade, navigation cells, a heads-up banner) no longer
  panic on bounds in the wrong order.

### Added

- Two theme presets, `signal` (achromatic dark chrome, colour kept for status; dark only) and `contrast` (black on white for sunlight; light only), chosen with `[theme] preset` or `ShellBuilder::preset`. Under either the dark/light switch is inert and the `theme.mode_fixed` setting reads `true`.
- A preset now carries control and elevation tokens (`Preset::control_spec`, `Preset::elevation_spec`, `Preset::fixed_mode`). Contrast draws outlines, control edges and rules 2 du wide, outlines every surface in place of shadows (`ElevationStyle::Outline`, `ControlMetrics::surface_edge`) and gives every status a shape: a filled diamond for danger, a triangle for a warning, a check in a circle for success, a hollow ring for inactive (`theme::paint_status_mark`, `theme::paint_status_plate`).
- Theme tokens `ControlMetrics::{stroke_rule, status_marks, surface_edge, fade_floor, text_floor, edge_floor}` with the former constants as defaults, and `Theme::{status_marks, status_text, text_on, quiet_fill, boundary}`.
- `ControlMetrics::edge_floor` holds a resting control's boundary to a contrast against its ground (3:1 in Signal and Contrast, none elsewhere): a field's frame is drawn in `ControlEdge` where `Outline` is under it, and `theme::paint_control_edge` rims a keyboard key whose face does not stand off the keyboard.
- Where a theme draws status marks (Contrast), a danger button's edge is doubled, a refused pattern's taken dots are danger's diamond on a solid path, and the status bar writes a named subject's level beside the name.
- An opt-in shell structure for machine panels, `[shell] structure = "rail_alarm"`
  (`ShellBuilder::structure`, `ShellBuilder::rail_alarm`): a fixed destination rail with a level
  button, a latched alarm band with an ACK button behind `[rail_alarm] ack_gate`, and a main
  area that is the only region to change. The unlock prompt docks beside the rail in it. The
  default structure is unchanged. See guide 11 and the `machine_panel` example.
- `ShellHandle::raise_alarm`, `acknowledge_alarm` and `set_machine_status`;
  `ShellEvent::AlarmRaised`, `AlarmAcknowledged`, `AlarmAckDenied` and `AlarmRefused`;
  `Shell::rail_alarm` for the structure's geometry and unacknowledged alarms.
- Motion tokens `[motion.rail]`, `[motion.band]` and `[motion.panel]`.
- `PinPad::dots_nudge`, `dots_mark` and `dots_pop` for a keypad whose dot row answers by itself;
  `PinPad::roomy` and `PinPad::measure_roomy` for one whose keys grow into a panel of their own.

### Changed

- Update the optional `jiff` dependency behind the `chrono` feature from 0.2 to 1.1.
  `ChronoClock` keeps its API.
- A `SelectMark::Tint` row sets its selected title in the strong face: a tint alone was hue alone.
- The shade footer's level dot is a hollow ring below the top level and a filled dot at it.
- `Preset` has two new variants; an exhaustive `match` on it needs arms for them.

## 0.2.0-beta.4 — 2026-12-14

### Fixed

- The on-screen keyboard stays above the login card on repeated unlock prompts and the lock screen.
- Keyboard touches no longer signal a false focus loss to native egui text editors in shell screens.
- Fractional display scaling no longer dismisses the keyboard. Resizing cancels a key without clearing editor focus.
- Taps received together retain their order, including Hangul composition and Backspace. Up to 64 extra taps wait for the same editor.

## 0.2.0-beta.3 — 2026-12-13

### Fixed

- On-screen keyboard taps register when the press starts and ends on the same key,
  including small touch movement near the screen edge.

### Added

- Holding the on-screen Backspace key repeats deletion while it stays pressed.

## 0.2.0-beta.2 — 2026-12-12

### Added

- `Authenticator::session_ended_because` and `SessionEnd`: the end-of-session
  hook says why the shell detached the session (logout, lock, timeout, expiry,
  replacement, authenticator change, integrator subject, fault). The default
  forwards to `session_ended`, so existing authenticators are unchanged.
- `ProtectedShell::register_icon`, `set_osk_layout` and `toggle_osk_language`, and
  `ShellView::osk_layout`. A protected host can register its own vector icons and
  pick the keyboard per field. None installs a callback; painter icons and
  `request_service` stay ordinary-only.

### Security

- Clear retained Undo and Redo state in the visible login username field.
  `TextField::sensitive` lets other visible fields opt into the same behavior.

## 0.2.0-beta.1 — 2026-12-12

### Added

- Operation permission keys for built-in device controls in token mode.
- `TextField::from_buffer` for caller-supplied text buffers.

### Security

- Build and test sealed crate archives without registry credentials. Publication
  verifies the archived source and digests and uploads the same bytes.
- Recheck device operation grants and retain their originating authority through
  deferred dispatch, including radio changes requested by airplane mode.
- Bound pre-authentication credential input and dropdown layout and search work.
- Reject ambiguous manifest key forms before auditing workspace dependencies.

## 0.1.0-beta.2 — 2026-11-30

### Added

- Manual crates.io publication workflow with a verification-only default,
  release-tag and CI checks, first-publication token authentication and optional
  trusted publishing. See the [release procedure](docs/release-checks.md).

### Changed

- Replace the unmaintained `chrono` dependency with optional `jiff` for the local
  clock. The `chrono` feature and `ChronoClock` API remain available. UTC time and
  its local offset now come from the same instant.
- Align the README and package description around the embedded touchscreen
  shell built on egui.

### Fixed

- Invalidate outstanding host authentication on explicit or idle lock, even
  before a session is installed. Replacing or removing a declaration also
  discards any action targeting it that was deferred behind the lock screen.
- Apply due expiry and idle locking before processing authentication responses.
  Direct delivery in a logic-driven host samples the shell clock on entry.

### Security

- Bind each pending authentication request to its exact gate and continuation.
  Repeating the same operation may retain its challenge; another operation, including
  one using the same gate, cancels it and receives a new request identity. Replacing or
  removing a declaration also invalidates a pending continuation that names it.
- Consume the pending authorization when applying a matching terminal reply.
  Session publication now uses separate writing and commit stages. The actual
  response transition and publication revision calculation are checked with
  Kani and Verus. See [session verification](docs/session-tokens.md#security-evidence-and-assumptions).

## 0.1.0-beta.1 — unpublished prerelease

For applications using an earlier checkout, see the [migration guide](docs/guide/10-migration.md)
for source changes, queue/display defaults and recovery behavior.

### Added

- Fresh external-consumer CI checks: online dependency resolution without a seeded
  lockfile, minimal/default/all features on the declared minimum Rust version,
  and dependency-policy checks against the extracted release archives.

- Sealed host support for ordinary/protected runners and headless harnesses;
  protected replacement/recovery and typed built-in settings registration.
- Narrow `ShellView` state/diagnostic queries, focused dock placement, a protected
  development example and compiler-derived API inventory/comparison tooling.


- A common protected mediation contract with compiler-discovered payloads and
  generated operation/binding adapters. Kernel proofs and automatic routing
  checks use the same declaration; dynamic and generic extension controls require
  no verifier-side registration. See [the contract](docs/protected-contracts.md).

- Compiled-MIR checker for workspace permission metadata contracts and downstream
  rejection controls. See [application checking](docs/permission-metadata-check.md)
  for the accepted subset and configuration/dependency scope.
- Application-owned permission enum values with mandatory element metadata and
  automatic `add_screen` / `add_elements` registration. Framework-owned element
  trees filter before measurement/layout and recheck authority before paint;
  changed revisions/requirements invalidate plans, and stable paths preserve widget
  identity across hidden siblings. Protected construction still rejects raw hooks.
- Typed permission bindings and `Protected<P, T>` for live callback admission.
  `build_protected` returns a token-mode facade requiring typed application
  declarations; protected screen/action icons hide on refusal. Guards cover
  screen hooks and factories, actions, status/nav UI and tile panels while
  preserving original UI/app/backend access inside admitted callbacks.
  Exact dispatch has Kani/Verus evidence, compile-fail API clients and mutation controls.

- Opt-in issuer-controlled multi-permission sessions with split `SessionController` /
  `SessionToken` capabilities, terminal revocation, expiring additional grants,
  request-bound host login and per-operation credential-management gates.
  Exact production session decisions have Kani/Verus contracts, induction/SC-trace
  lemmas, atomic Loom scenarios and product-connected negative controls.

- Release-archive checks in CI: build both crates, test their extracted contents,
  and run a standalone consumer with minimal/default/all features using only those archives.
- Optional `bridge::CommandSink<Command>` and `UpdateSource<Update>` transport contracts.
  Adapters choose message/error types without `Clone`, `Send`, `Sync` or `'static` bounds.
  Fairing supplies no transport, worker thread or retry policy through these traits.
- Bounded and connection-configurable Inbox channels, ownership-preserving
  `Full`/`Disconnected` errors, lazy/fallible factories, finite drains and queue statistics.
  Builder options configure shell command capacity and work per update.
- Fallible display construction/admission and dismissal, omission reporting and
  bounded icon-cache storage with reclamation. `try_send_fallible_with` releases
  a command reservation if payload construction fails.
- Inline `memory::FixedPool<T, N>` with pool-specific generational keys,
  `DisplayWindow` newest-sample retention, and allocation-free CPU borrowed-image
  preview and bitmap warning helpers.
- Developer-controlled `Shell::restart_with`, runner recovery callbacks and opt-in
  `RecoveryUi` guidance. The host chooses replacement, scheduling and state restoration.
- Separate assurance checks for API properties, Kani/Verus component contracts,
  Miri, Loom, mutation controls, sanitizer fuzzing, coverage and dependency inventories.
  Retained-context UI histories include first-open dismissal regressions across 28
  profiles and four frame intervals. The unpublished allocator diagnostic exercises
  selected refusal/reclamation paths under real 16/64 MiB exhaustion.

### Changed

- Refresh compatible runtime/dev dependencies, including `toml` 1.2.1, `arboard`
  3.7.0 and `log` 0.4.35. Update the separate verification workspace to `loom` 0.7.3
  and `generator` 0.8.12; keep the diagnostic allocator on `spinning_top` 0.3.1 and
  `talc` 5.1.1.

- Remove seven unused button/switch/slider component values and their duplicate
  containers. Use the documented `ControlSpec` and `MetricsSpec` inputs; default
  built-in rendering is unchanged. Diagnostic layer slots widen to `u64`.

- Pre-release API evolution: configuration structs are non-exhaustive with
  `Default`/`configure` construction; session grant fields use constructors and
  getters. Session errors and declaration enums are non-exhaustive.
- Remove `Shell::registry` and `ProtectedShell::shell`; use `observe` queries.
  Runner functions and `Harness` now support both shell modes. See the migration guide.

- `InstanceScreen::Owned` contains an opaque `ScreenHandle`; use
  `InstanceScreen::owned(screen)`. Factories are deferred to the first dispatched
  hook in both legacy and protected shells so their payload cannot escape the
  monitor. See the migration guide.

- Replace `Permission::GATE` with `Permission::gate(self)`. `Protected::new` and typed
  session grant/snapshot helpers now take an application permission value. Token-mode
  nav layout removes denied custom cells before sizing. See the migration guide.
- Upgrade egui/eframe and their paint crates from 0.36.2 to 0.37.0; retain bundled
  fallback fonts, GL and OS clipboard support. The minimum Rust version stays 1.95.
- Shell command admission defaults to 1,024 slots and 256 commands per UI/logic
  update. `send` returns false for full or closed queues; void handle helpers discard
  rejected commands without invoking a user logger. Accepted work is not evicted.
- Message-based mocks default to 1,024 slots and 256 messages per poll. Existing
  constructors remain; connection-specific configuration can explicitly select
  unbounded storage while retaining a finite poll budget.
- Pending shell toasts default to 64 items with `KeepLatest`. Notification caps
  include persistent entries; protected overflow is refused. `notify.max_items = 0`
  selects 100. `CenterChange` gains `Rejected`.
- `Shell::toast` and `ShellHandle::toast` accept `ToastInput`; custom `Into<Toast>`
  types need explicit conversion. `Command::Notify/Toast/SetMotion` store inline
  values instead of boxes. `IconCache::get` returns `Option<&Flattened>` instead of
  `Rc<Flattened>`; `try_get` exposes refusal and the default cache limit is 128 entries.
- Shell/state runners process commands, backends, access deadlines and lifecycle
  requests through `App::logic`, even without a UI pass. A visible pass reuses that
  update. Hidden ticks use wall time without replaying input or driving animations.
- Screenshot backdrops use per-request callbacks/inboxes. Closed, timed-out,
  theme-changed or resized cards discard late replies. Optional frost work is bounded
  and fallible; failure leaves an opaque card.

### Security

- Reject untyped builder hooks in `build_protected`, including inactive/nested
  procedural wallpaper branches. This blocks the confirmed token-less status-painter
  path. Keep icon/widget painter stores local to protected callbacks so an admitted
  callback cannot install a later unguarded shell painter, including during unwind.
  The strict protected-contract certificate now combines the common kernel proof
  with automatic compiler-derived routing coverage; broad legacy reachability
  remains a separate diagnostic.
- `Authenticator::begin/submit` receive `AuthRequestId`; `poll` returns
  `Option<AuthResponse>`. Replies retain their original request token. Canceled,
  replaced and consumed requests cannot grant a later challenge or replay a continuation.
- Gate retargeting, logout, repeated locks and same-level subject changes cancel
  obsolete authentication. Dynamic policy revocation closes affected screens;
  literal level names take precedence over gate aliases.
- Built-in Wi-Fi, Bluetooth and brightness controls authorize setting writes before
  changing backends. Overdue session/elevation/idle deadlines precede queued commands
  and fresh input; session timeout wins over simultaneous temporary-grant expiry.
- Configuration diagnostics redact PINs/patterns, including malformed TOML values
  and configured/reconstructed pattern paths. Failure accounting saturates.
- Catch runtime callback unwinds at shell/runner boundaries. Restore borrowed
  ownership before propagation, quarantine dispatch, close admission, suppress partial
  events and discard failed viewport graphics/platform output. Never replay old work
  or reconnect old handles during shell replacement.
- Recommend `panic = "unwind"` for containment. Business side effects are not rolled
  back; aborts, double panics and complete renderer OOM survival remain unsupported.
  Unknown panic payloads are retained without running arbitrary destructors; resource
  retention is not globally bounded. No production fixed-heap or renderer IPC feature
  is provided; the allocator diagnostic is outside product dependency graphs.
- Pin external CI actions to verified commit SHAs.

### Fixed

- Reject repeated protected payload dispatch hidden in iterator consumers or
  nested forwarding closures. Restore the Miri protected-scope selection and fail
  empty selections. Add public protected-rendering histories, reviewed coverage
  floors and an aggregate `assurance-gate` for repository rulesets.

- Keep pane layer slots disjoint beyond 32 stack entries and warm the next deep
  slot before drawing. Headless regressions cover two-pane input, push/pop and
  transform cleanup; mutation controls reject the former slot spacing and frozen
  widget-configuration inputs.

- Avoid a `ProgressRing` thickness-clamp panic for requested diameters below 2 du.
  The thickness floor now stays within half the resolved diameter.
- Assurance acceptance checks remain active with optimized Python. Kernel receipts
  reject incomplete input manifests, and empty/invalid profile selections cannot
  certify protected coverage.
- Configuration loading falls back only on `NotFound`; other filesystem errors
  propagate instead of silently selecting defaults.
- Minimal-feature unit tests no longer require the optional mock display backend.
- The protected README example supplies the icon required for desktop placement.

- Keep repository-only guide doctests behind an explicit audit cfg so all-feature
  archive doctests do not reference excluded files. Font-warning tests use valid
  egui-bundled data instead of a repository-external font asset.
- Preserve newer asynchronous Boolean intent and Set/Toggle order while allowing
  one outstanding command per key. Old failures no longer discard later targets;
  synchronous confirmation releases the target before later external changes.
  Airplane/radio settings emit consistent persistence/restoration values.
- Retire obsolete dropdown/query sessions, pattern capture, long presses, numeric
  drafts, wheel animation, keyboard requests and password reveal. Numeric drafts
  check exact caller values, including changes below displayed precision; fresh
  presses cannot reuse stale capture.
- Use current gesture-region geometry and prevent region-owned presses from also
  activating ordinary widgets or hidden corner knocks. Emergency handling stays global.
- Re-read backend wake deadlines after actions/lifecycle callbacks, so newly started
  work schedules an update in UI and logic-only paths.
- Rebuild desktop declarations before queued badge updates. Track unread notification
  ids through dismissal and retention eviction; failed dismissal-event allocation
  preserves notification/unread state for retry.
- Keep keyboard previous/next controls visible with vector icons and support font
  installation both before and after initial text layout.
- Avoid heads-up deadline overflow for `Duration::MAX`; unrepresentable deadlines
  retain the banner until dismissal.

Project-authored code is licensed under MIT. Imported Lucide/Feather icon geometry
retains its ISC/MIT notices; the `fairing-widgets` package includes `LICENSE-lucide`
next to the generated geometry. See [third-party notices](THIRD_PARTY.md).

### `fairing` — the shell

- A field asks for the keys it is typed on: `widgets::Keys` (`Digits`, `Number { decimal, sign }`,
  `Latin`, or `Any` for the device's layout), through `TextField::keys` or `Keys::ask` for a raw
  `TextEdit`. The keyboard shows them while the field has the focus and goes back to the
  device's layout after; a `NumberField` asks for a number pad from its range and decimals.
- `AuthMethod::Password` carries `keys`, and the prompt's secret field and `settings.credentials`
  both ask for them, so a password is set on the same keys it is entered on whatever layout each
  app runs. A PIN set in `settings.credentials` is typed on the digits.
- A refused password gives the secret field the focus back with the keyboard up (and so does the
  end of a lockout); before, the field lost the focus with the submit and the next try needed a
  tap on it first.
- A single-line `TextField::password` field has an eye at its right end that shows what was
  typed and hides it again (`TextField::reveal(false)` takes it away). The eye is part of the
  field, so a tap on it keeps the focus and the keyboard; a shown field that leaves the screen
  comes back masked. The prompt's secret field and `settings.credentials` have it.
  `TextFieldLook::reveal` tells a painter; the built-in icons gain `eye` and `eye-off` (80).

- `testing::Harness` finds a place by its label: `tap_text(label)`, `text_rect(label)` and
  `texts()` look through the current frame geometry rather than a fixed row height,
  including after finger-size, type-scale or density changes.
  A missing label returns an error describing the available labels. The example tours press the
  same way (`Act::Tap(Spot::Text(..))`, with `Spot::Edge` and `Spot::Page` for the gestures
  and `Act::DragTo` for drag destinations) rather than absolute window coordinates.
- The built-in settings screens group their rows in filled cards. A title with no actions is as
  tall as its words, a section heading as tall as its text, an explanation wraps at about seventy
  characters, and the wide settings screen's two titles sit on one line.
- The status bar's item gap and the user level's dot are component tokens
  (`components.status_bar.item_gap` · `user_dot`, 10 and 8 du by default, set through
  `ShellBuilder::component_spec`) rather than constants; the audit's integrity stage checks
  that the README, CONTRIBUTING and the getting-started table quote `Cargo.toml`'s
  `rust-version`, so a bump that forgets a sentence fails.
- One source for what was written in several places: the devices the tours run on are one
  table (`tools/devices.sh`) that `tools/tours.sh` and `tools/readme-gifs.sh` both read; the
  recorder writes its frame rate beside the frames and `tools/make_gif.py` reads it there; the
  README's keyboard picture is cut by the tour (`Act::ShotBelow`) rather than at a pixel count
  in the script; CI reads the minimum Rust version from `Cargo.toml`; the examples' default
  window is `testing::DEFAULT_SIZE`; the audit names its cross target. A test checks that
  `settings::screens::ALL`, the home entries and the registrations agree, and that every
  built-in status id round-trips. The guide's metrics table says which numbers are floors under
  a finger-sized default rather than the default.
- The headless tests ask the shell where things are and how long motions take instead of
  assuming: a field is found by its hint, a row's switch by its knob, a gap between status
  items by the rects the bar laid out; waits are the motion tokens' lengths; a pull short of
  the snap is a share of the card's height. These tests use the configured geometry
  and timing instead of duplicating selected default values.
- The example tours have no pixel distance and no frame count standing for a time: a drag goes
  to a `Spot` (`Act::DragTo`, with `Spot::Across` for a drag that keeps its line), a finger
  held still is `Act::Hold`, and a long press or a toast's lifetime is waited on the input clock
  (`Act::WaitMs`). The palette sheet checks its last row is on the glass; the gesture navigation
  tour runs in `tools/tours.sh` and CI; the kiosk's counter and compact tours run on the devices
  the example's heading lists, and the layout is picked from the panel's millimetres; a tour
  name `tools/tours.sh` does not know is an error, not an empty pass. `custom_chrome` sizes its
  chrome through `MetricsSpec` in the hand's units rather than a block of du literals, and
  `bench` drives its gestures as shares of the screen.
- Sizes that assumed a bare finger now follow the finger: the emergency ring and corner zone,
  the rail's collapsed arm and its grip strip (the edge zone), the quick-tile gap and the tile
  row's insets (`screen_inset`), a toast's and a banner's narrowest and widest and their
  margins, the nav bar's fallback glyph (`nav_icon_size`), and the gauge tile's value column
  (3.5 × the body size — `Gauge::value_width` is now `Option`, `None` for that default). Hairlines
  are `control.stroke_hairline` everywhere; the heads-up fling is `motion.fling_px_s`, the
  credentials screen's held Remove is `motion.long_press`, the shade's progress bar
  `heads_up.progress_h`.
- Numbers that belonged to a token: the status card's title and detail are set in the type
  scale's `body` and `small` (they were 0.34 and 0.23 of the row, so a gloved row made them half
  as big again), the licences list likewise; the open/close card's icon grows from the desktop
  icon's own `metrics.icon_size` to twice it (it started at a fixed 48 px); the long-press
  ring's pop and cancel run on `[motion.press]`'s tweens in `Button` and `IconButton` alike,
  and the status icons' crossfade on `motion.crossfade`, so all three follow `motion.reduce`
  and the config; the dim under a pane and the push shadow band take the palette's `Scrim`
  hue; an icon drawn by a widget is styled at the size it is drawn (`IconStyle::default()` is
  24, and a feature card's art was getting a list icon's stroke). The kiosk example picks its
  layout from the panel's size in millimetres, as its own heading says, not from the pixel
  width.
- A `Filled` card contrasts with the panel it is on: `SurfaceVariant` on a screen, `Surface`
  on a panel that is already `SurfaceVariant` — the page inside a `layout::Rail`'s elbow, which
  sets its page `Ui`'s `panel_fill` for the purpose. A card there used to be the page's own
  colour and vanish.
- `layout::transit` tells the shell it is mid-motion, so `Shell::is_animating` — and anything
  waiting for rest on it — covers a page on its way; `Cx::keep_animating` is the call, for a
  screen with a motion of its own.
- The console example's Settings page opens the built-in settings screens in its page
  (`Cx::draw_screen` under a row back to the tiles), and a quiet tile's word is in `OnSurface`.
- The pull-down shade has a colour role of its own, `ColorRole::ShadeSurface` (`shade_surface`
  under `[theme.palette]`). Unset, it follows `surface`; set, it colours the curtain, the floating
  card and the tile pucks without touching any other surface.

- Status bar, navigation bar (buttons or edge gestures), a desktop with pages, a dock and
  badges, and a screen stack with icon-zoom and push/pop transitions.
- The shade: one panel or split (notifications on the left, controls on the right), drawn
  down as a curtain or arriving as a floating card. A card lies on frosted glass and stands
  off the page with a lit top edge.
- One gesture engine for edge swipes, flings, long presses, the shade and nested-scroll
  hand-off. A slide along an edge (`Gesture::EdgeSlide`) is recognised on the edges the shell
  asks for, and a pause in a swipe (`Gesture::SwipeHold`) is reported once a pause.
- Notifications, toasts and heads-up banners, postable from any thread.
- An on-screen keyboard: numeric, QWERTY and two-set Hangul with composition.
- Eleven built-in settings screens (network and users & access among them), and access gates
  on screens, actions, tiles and setting keys.
- The shell's own unlock prompt and lock screen in `[access] mode = "prompt"`: a PIN pad, a
  pattern, a password card with the on-screen keyboard above it, or a badge-reader wait —
  whatever the `Authenticator` offers, with its refusals in the title's place in its own
  words, a lockout countdown and the wrong-PIN shake. `PinTable` is the reference
  authenticator, read from `[access.pin_table]` (with `max_len` for the PIN's most digits)
  and `[access.pattern_table]`; `ShellBuilder::authenticator` puts in your own.
  `Authenticator::begin` is called each time a prompt opens. A lockout outlasts closing the
  prompt and a second request, and holds for a password and a badge as for the keypad; a
  grant has to be a step up to a level the table has; what was asked behind the lock screen
  is asked again once it goes. A badge reader may end a read with Enter or Tab, and a pause
  starts a new read. What the pads cannot draw as asked is logged.
- The session: temporary unlocks (`unlock_mode`, `temporary_secs`), the session timeout, the
  idle lock (`[access.lock_screen] allow_continue`), the `status.lock` padlock, and events for
  every request, grant, refusal, lockout and change of subject — with the reason. Every
  deadline is checked against the shell timeline: monotonic elapsed time for logic-driven
  hosts, egui input time for frame-only hosts. While an asynchronous answer is awaited,
  the prompt says "Checking…" and accepts a new attempt, which calls
  `Authenticator::cancel` for the old request.
- `settings.credentials`, for an authenticator that manages its own entries
  (`Authenticator::admin`). Nobody gives a level above their own or changes an entry above
  it, and `CredentialAdmin::set_actor` says who is asking. A form stays up until it is
  answered and says what went through and what did not; it goes, with what was typed, when
  the screen does.
- Two panes: `cx.open_in_other_pane`, the split control (`tile.split_screen`, the nav bar's
  `"split"`, `LaunchAction::ToggleSplit`) and a divider that follows the finger, settles where
  both screens keep their `SplitSupport` minimum, evens out on a double tap and closes a pane
  pushed to its end. The focus follows the last press on a pane's own screen; the bars hide
  only when both panes hide them; `Resized` comes once per change. `ShellEvent::SplitToggled`,
  `[workspace] split` and `split_axis`, `[motion.panes]`.
- The recent screens (`"recents"`, `LaunchAction::OpenOverview`, `[workspace] overview`): the
  screen on show shrinks into its card; tap to bring a task back, swipe up to close it, a card's
  split button puts it beside the pane on show, and "Close all". The split control opens the
  same cards as a picker, offering only what fits; where nothing can, it says why. The
  `nav.recents` and `workspace.split` gates are enforced. `[motion.overview]`.
- The string table looks up built-in UI labels for the shade, authentication
  prompts, recent screens and settings in the active language; Korean is built in.
  Application/backend values retain their supplied text. `[shell] locale` is the language to start in (`ko-KR`
  finds `ko`); the `ui.locale` setting, which `settings.locale` writes, switches it from the
  next frame. `ShellBuilder::translations` adds a language or changes a built-in entry, and
  your screens look their own words up through `cx.strings`; screen titles and level labels
  are keys too. The lock screen's date and the 12-hour clock are templates for the
  language's own order (`time::Meridiem`). A language whose letters no loaded font has is
  logged. `SlotCx` and `DesktopCtx` carry the table, so a slot painter's labels follow the
  language as well.
- Gesture navigation (`[nav_bar] style = "gesture"`): a band with the home indicator. Up from
  the bottom edge is home — the screen on show follows the finger, shrinking as it rises, and
  carries on into its icon from where it was let go; up and a pause is the recent screens, the
  screen carried on into its card; along the indicator is the task used before or after (a run
  of switches keeps its order), and at home the task used last; back stays a `back_edges`
  swipe. The gestures come with the bar and keep to `edge_guard`, the shade, the unlock prompt
  and the on-screen keyboard's keys.
- A screen's widget state is its own: two tasks' screens no longer share scroll and focus by
  taking turns on the same layer.
- Holding a desktop icon brings up its info popover: the title, the level it needs where that is
  more than the lowest, and the description its declaration gives (`ScreenDecl::description`,
  `ActionDecl::description`, or `description` in `[[desktop.pages]]`). Any press puts it away
  and does nothing else; the hold's release opens nothing. `[desktop] long_press = "none"` leaves
  only `ShellEvent::IconLongPressed`. The desktop's long press is now the gesture engine's, as
  the tiles' is: it used to wait for real touch events, so it never fired on a panel that
  delivers touch as the mouse.
- Layouts and painters for the rest of the chrome, from the builder: `nav_bar_layout` and
  `status_bar_layout`;
  `toast_layout` and `toast_painter`; `heads_up_layout` and `heads_up_painter`;
  `osk_key_layout` and `osk_key_painter` (feature `osk`); `shade_tile_layout`,
  `shade_tile_painter` and `shade_panel_painter` (feature `overlay`). A layout is handed the
  built-in placement and changes only what it wants, and a rect it empties leaves that piece
  out; a painter draws one piece, background and all, and may ask for more height. The shell
  keeps when each piece shows, its gates, its presses and what they do — and what follows the
  shade's tiles (the row a tile opens, the list, the two-step stop) follows the lowest one. A
  shade panel painter draws the ground under the panel's content, a card's or a curtain's, and
  names its colour, which the notification list fades into; with one, a card takes no screenshot
  for a frost it would not draw. A nav bar painter wins over a nav bar layout.
- Painters for the lock screen and the unlock prompt: `lock_screen_painter` draws the lock
  screen's ground, clock and date, and `unlock_prompt_painter` the prompt's backdrop and card
  (`fairing::access::{LockScreenCx, UnlockPromptCx, PromptPiece}`). The shell draws the way in —
  the keypad, the dots or the fields, the tabs, the way out — over what they drew, and keeps what
  is typed, the answer, the lockout, the shake and the motion. Each painter is told its piece's
  fade and multiplies its colours by it; the card moves, scales and shakes with the way in.
- Painters for the recent screens: `recents_card_painter` draws each card and
  `recents_ground_painter` the ground under them
  (`fairing::workspace::{RecentCardCx, RecentsGroundCx, RecentsOver}`). The shell keeps where the
  cards go, the carousel's drag, the taps, the throw that ends a task and the screen shrinking into
  its card, and draws the split buttons and "Close all" over them. A card painter is told where
  the shell puts the split button; the ground painter is told whether it stands over the desktop or
  behind a task's screen, a lifted one included.
- Widget painters: `WidgetPainters` holds a painter per kind of widget, each optional, given with
  `ShellBuilder::widget_painters` or, outside the shell, in `WidgetCx::painters`. A widget whose
  kind has one is drawn by it, told its look — its rects, what it says, its state and how far
  each animation has got — and keeps its press, its drag, its value, its motion, focus and keys.
  The shell supplies them through its widget contexts, including built-in screens,
  prompts and recent screens. Supported kinds include: `BigButton` (`ButtonLook`, with a long press's progress),
  `IconButton`, `Switch`, `Checkbox`, `Radio` and a `RadioGroup`'s marks, `SegmentedControl`,
  `Chip`, `TouchSlider`, `Stepper`, `NumberField`, `TextField`, `WheelPicker`, `Dropdown` (the
  control, and while it is open the panel and each option), `PinPad` (the dot row and each key),
  `PatternPad`, `ListRow`, `ProgressBar` and `ProgressRing` (both told a `ProgressFill`), `Meter`,
  `StatusLamp`, `CountBadge`, `MediaCard` and `FeatureCard`. What is typed in a text field or an
  editable number field stays egui's `TextEdit`, drawn over the painter's field; a pattern pad
  told to hide its path hides it from the painter too. A row's switch or radio and a card's
  action disc are still drawn as their own kinds, in the slot the look names. `paint_bar` and
  `CountBadge::paint_over` have no `WidgetCx` and draw the built-in look. A meter painter reads
  the limits back with `Limit::at`, `is_high`, `caption` and `verdict`.
- Gesture handles: `Shell::add_gesture_handle(GestureHandle::new(id, edge))` puts a thin strip,
  2 mm by default, at the very edge of the glass on the left, the right or the bottom, the way One
  Hand Operation+ does on the sides: up to three an edge, each over the stretch of the edge
  `along(from, to)` names, between the two ends `ends(from, to)` chooses (`HandleEnd::EdgeZone`
  by default, `Bar` or `Glass`). The bottom edge is the nav bar's or the handles': a bottom handle
  needs `[nav_bar] enabled = false`, and stands aside if the bar is turned on again. A swipe in
  from the strip is straight or diagonal by its angle: up or down on the sides, left or right on
  the bottom (`HandleDirection::on(edge)`). Let go past `reach_mm`, it is that way's short
  gesture; held still there for `long_after`, it is the long one, which runs at once.
  `gesture(HandleGesture, action)` binds each of the six to a `LaunchAction`, with
  `HandleAction::gate` in front where it needs one. An active strip reserves presses that begin in its current region for the
  handle gesture. This controls shell gesture routing and egui hit testing; raw
  input remains available through egui. The side strips end above the on-screen
  keyboard, even while it slides in or out, and a bottom strip stands aside for it; none is
  there over the shade, the unlock prompt, the recent screens or a screen with `edge_guard`.
  `ShellEvent::Gesture { handle, gesture }` reports each one. An arrow ahead of the finger says
  which gesture the swipe is, and `ShellBuilder::gesture_handle_painter` draws it your way.
  `remove_gesture_handle` and `gesture_handles` go with them.
- Gesture regions of your own: `Shell::add_gesture_region(id, region)` takes a `GestureRegion`,
  a trait that places a stretch of the glass each frame (`place`, or `None` to stand aside),
  receives pointer phases for presses that begin in it (`touch`, with a
  `RegionTouch` of the phase, the movement since the last frame, the velocity, the time held and
  whether it went past the slop) and draws it (`paint`). Part of a screen used as a trackpad is
  one; the gesture handles are the shell's own. Region-owned pointer presses are routed away
  from ordinary widgets and shell gestures; raw input remains available through egui.
  The emergency gesture still works through the region. A region runs
  the shell's actions through `RegionCx::launch` and `launch_gated` and reaches the app's state
  with `RegionCx::app_mut`. The later of two overlapping regions, or of a region and a handle,
  takes the press. Up to eight (`MAX_GESTURE_REGIONS`); `remove_gesture_region` and
  `gesture_regions` go with them. The engine reports a region's touch as `Gesture::Region`.
- Toast placement accounts for keyboard and status-bar bounds. On a short panel,
  toast content can overlap the upper keyboard rows.
- The on-screen keyboard's rows stop at one and a half fingers (`metrics.osk_max_key`, at
  least 72 du), so a tall portrait panel gets keys sized for a hand rather than a keyboard a
  third of the glass high. `[osk] min_key_px` still wins where the two cross, and `None` in a
  `MetricsSpec` lifts the cap.
- `layout::tab_bar` cuts a label wider than its cell with an ellipsis, and shrinks a glyph wider
  than its cell; a long label used to run into the next tab.
- `[status_bar] height`, `[status_bar] icon_size` and `[nav_bar] height` take effect. They are
  optional now: unset, the sizes are the crate's physical ones (7 mm, 3.6 mm, a finger plus
  8 du); set, the value is pinned in du. An integrator's `metrics_spec` or injected theme still
  wins, and `build` warns that the TOML was ignored. Before, the crate's metrics overwrote all
  three every frame.
- Fairing adds no application-specific font asset; its egui dependency enables
  upstream `default_fonts`. Additional product faces use `ShellBuilder::fonts`,
  with startup diagnostics for missing bold or language coverage.
- Warnings for what would otherwise fail without a word: a `nav_item` the nav bar will not
  draw — still missing from `[nav_bar] items` on the frame after its `add`, or on a bar that is
  off or in the gesture style — and a shell with no bold face, whose titles then draw in the
  regular weight. `FontSet::has_bold` says which.
- Physical sizing: touch targets resolve through panel millimetres, with diagnostics for the
  resolved scale.
- A headless test harness, `fairing::testing::Harness`.
- The shell writes no files. A setting someone changes reaches the integrator as
  `ShellEvent::SettingChanged`, to keep wherever the device keeps such things, and
  `Shell::restore_settings` puts the kept values back at start: into the table, to the backends,
  the theme and the language, with no gate checked and no `SettingChanged` sent. The theme comes
  back at once, without the crossfade, and airplane mode is applied last and only ever turns the
  radios off. `[shell] state_dir`, which nothing read, is gone; an old key is ignored.
- `examples/hello.rs`: a small standalone app — one screen, the built-in settings, a status
  bar item and a nav bar item — standing alone, so it can be copied into a new project.
- Backends through traits only — clock, power, Wi-Fi, Bluetooth, display, audio, network and
  device info — with `Null` defaults and a `Mock` simulator, and custom backends for anything
  else, polled during shell updates and reached from screens by type. Device I/O
  adapters are application-supplied; clock implementations are included.

### `fairing-widgets` — the element layer

- **Default size policy.** `ScalePolicy::default()` uses a 9 mm finger parameter
  (`ScalePolicy::gloved()` is 13 mm) and text read at 360 mm, a 3.1 mm body em. A row
  (`metrics.row_height`, `widget_height`) is one touch target with its padding inside, rather
  than three body ems plus a margin, with additional space for content as needed. A settings row
  uses the configured size policy; check physical size with panel metadata and host scale.
- 23 touch widgets, from buttons, switches and sliders to a dropdown, a wheel picker, a
  progress ring, a PIN pad and a pattern pad. `ProgressRing::repaint_every` keeps a ring that
  may go round for hours from asking for every frame. `Dropdown::no_match` takes the words a
  search with no results shows, in the caller's language.
- A `Dropdown` closed by a tap outside picks again when it is reopened, with every opener
  (`Anchored`, `Grid`, `Sheet`, `Search`). Before, the closing tap left the shield above the
  list, so the next row tapped closed the list again and the choice never took. A drag outside
  an open list, which leaves it open, no longer leaves its rows dead the same way.
- Theme tokens: palette roles, metrics, components, elevation and motion, in light and dark —
  with `metrics.split_divider` and `components.overview` for the shell's two panes and recent
  screens, `metrics.nav_indicator_length` and `nav_indicator_thickness` for the home indicator,
  and `components.popover` for a desktop icon's info popover.
- The `du` / `mm` / finger unit system, 80 vector icons and parametric icons.
- `metrics.osk_max_key`, the tallest a row of on-screen keyboard keys gets, resolved in
  millimetres like the other touch sizes.

### The public API

- `fairing::prelude`: the names most apps reach for in one `use` — the shell and its builder,
  the declarations, `Cx`, the events and what they carry, the palette roles, the built-in icons,
  the `layout` and `widgets` modules and `egui`. `ScreenDecl`, `Services`, `PowerRequest`,
  `SettingKey`, `SettingValue` and `InstanceId` are at the crate root too.
- Internal submodules are private and their items are reached through their parent module
  (`overlay::Shade`, not `overlay::shade::Shade`); the shell's internal methods are
  crate-visible. The `unreachable_pub` lint flags public items without a reachable public path.
- Enums whose set grows with the crate are `#[non_exhaustive]` — `ShellEvent`,
  `LaunchAction`, `AccessEvent`, `SettingValue`, `TileKind`, `Wallpaper`, `ColorRole`,
  `IconRef`, `ButtonKind`, the error type, the overlay's layout, reveal and panel, and the
  authentication and network enums among them. Exhaustive enums and public struct
  literals have separate compatibility constraints; see the API evolution guide.
- On docs.rs every item behind a feature carries the feature's name.
- The shell's layout step and the egui area ids it uses are crate-internal; `Shell::layout`
  is how you read the result.
- The registry loan was removed; registration queries use `ShellView`. Remaining
  `#[doc(hidden)]` diagnostics are still public Rust APIs despite being omitted
  from normal documentation. See the
  [API contract map](docs/api-contracts.md) for public-surface review.
- The shade opens and closes only through the shell (`LaunchAction::OpenOverlay`,
  `ShellHandle::toggle_overlay`); those command paths evaluate the `overlay.open` gate.

### Known gaps

- No bars beyond the status bar and the nav bar, and so no `[[bar]]` TOML section to declare
  one: both come after 0.1, as does arranging desktop icons. A band of your own goes inside your
  screens (`layout::action_bar`, `layout::tab_bar`).
- No accessibility tree and no right-to-left layout.
- Bind session issuance and deadlines to a shell clock through separate time
  sample and deadline types, and reject tokens issued on a different clock.
