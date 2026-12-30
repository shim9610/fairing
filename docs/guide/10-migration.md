# 10. Migration from an earlier checkout

## Updating to 0.3.0-beta.1

Replace `binding.run(cx, body)` with `binding.bind_once(body).execute(cx)`.
Replace `binding.render(ui, cx, body)` with
`binding.bind_once(|cx| body(ui, cx)).execute(cx)`. For a named action,
implement `OnceAction` and use `binding.bind_action(action).execute(cx)`.
Execution consumes the pending action even when it returns `None`.
Create a new action for a retry. `Protected::run` and `Protected::render`
already bind a fresh invocation internally.

For runner and harness builders, `test_shell`, `Cx::with_app`, recovery and
queue factories, wrap the operation with `fairing::once`. Annotate closure
parameters when inference needs help. A zero-argument factory now takes
unit, for example `sender.try_send_with(fairing::once(|()| 42))`.
A denied factory returns `QueueErrorKind::Denied` and releases its reservation.
The host must still check the eventual command at delivery.

For custom shell painters, layout hooks, wallpaper, image loaders, runner
events, recovery and the raw runner UI, pass a boxed callback. For example,
use `builder.nav_bar_layout(fairing::once(Box::new(|bar, cells| { /* ... */ })))`.
The box erases the implementation type. The outer carrier keeps the body
private. A registered reusable callback borrows a new carrier on each call.
Element painters and `ParamFade::paint` accept a generic callback directly,
so omit the box and annotate borrowed arguments as needed.
Check `kernel::scoped2` and `kernel::scoped3` results for denial, as for
`kernel::scoped`. These functions do not issue permissions for new actions.

For a lazy screen, pass `screen_with("details", fairing::once(|()| Details::default()))`.
If the factory returns a closure, bind that closure as well. A bare closure
no longer implements `Screen`. The resident `screen(id, ui)` constructor
wraps the function during registration. A custom icon painter takes three
arguments, with the style and resolved color in the last tuple. Use
`fairing::once(Box::new(|painter, rect, (style, color)| { /* draw */ }))`.
For `close_where`, wrap a boxed predicate. It may be queried more than once
while deciding whether a transition must settle, and is checked every time.

Update a direct `egui` or `eframe` dependency to 0.38, or use `fairing::egui`.
egui 0.38 makes the `ColorImage` fields private: build an image with
`ColorImage::new` or another constructor, and read it through `resolution()` and
`pixels()`. `TextureHandle::size_vec2()` is now `resolution_vec2()`.
Single-line text fields center their text vertically by default.

For configuration, assign fields directly on a mutable default or pass
`cx.security()` and a wrapped callback to `configure`. Denial returns `None`.
`Unroll::show` and `kernel::restrict` take a `kernel::Callback`. The latter
returns `None` when the supplied policy or any ancestor denies entry.
`kernel::scoped` uses the active synchronous scope, including its ancestors.
Only operations that can run standalone should use this API. A protected
action with a specific permission needs `PermissionBinding`.

Layout callbacks now require an opaque wrapper. For example, write
`layout::group(ui, cx, layout::content(|ui, cx| layout::title(ui, cx, "Status")))`.
Use `banner` for hero content, `screen_body` for reusable pages, `tile` for grid
cells and `transition` for transitions. Wrap grid height and fill functions
with `layout::Callback::new`. Pass `cx.security()` before the wrapped row
in `accordion`. Capture it before constructing a closure that borrows `cx`.

Handle `None` when the policy denies a result-bearing operation, including
headers, hero content, chip rows and action bars. Rail and page results can
both be absent. Permission can change between cells or between the two panes.
A wrapper created while authorized cannot retain that approval.

Replace `widget.show(ui, cx)` on built-in controls with
`fairing::widgets::show(widget, ui, cx)`. Standalone users can import
`fairing_widgets::widgets::show`. Pass the same builder and borrows and
handle the same result. For example, a switch now uses
`show(Switch::new(&mut enabled), ui, cx).changed()`.

The shared function requires a sealed control and a `WidgetCx` with a
private binding. In a shell callback use `cx.widgets()`. For a helper without
a widget context, pass `cx.security()` as its last argument, for example
`band.show(ui, body, cx.security())`. Copy the security context before
constructing the closure if the closure borrows `cx` mutably.

Replace standalone `WidgetCx` literals with `WidgetCx::standalone(WidgetResources { … })`.
Standalone helpers without widget resources take
`fairing_widgets::kernel::SecurityContext::public()`. There is no default.
When nesting a private operation, create a `Policy` from a borrowed predicate
and use `WidgetCx::protected(policy.context(), resources)` inside `kernel::restrict(&policy, context, run)`.
A protected context with no active scope or a different active policy
denies execution. Public contexts still check all enclosing restrictions.
Application-owned native egui widgets retain their existing syntax.

Result semantics remain specific to the control. Use `clicked()` for a
standalone radio or list row. A standalone radio owns no selection value.
`RadioGroup` writes the selection through and reports the new index on
the frame it changes. Value editors signal updates with `changed()`.
`FeatureCard` measures its content before applying the minimum row count.
`SegmentedControl::fits` predicts the strip or stacked layout for the
available width each frame.

### Behaviour changes

These need no source change, but an application can notice them.

- `PinTable` clears the count of wrong attempts only when a credential of the highest level
  its tables grant is taken. Wrong attempts add up across logins of lower levels.
- `Shell::cancel_authentication` leaves the lock screen up and starts a new check.
- The shell passes no credential to the authenticator while a lockout runs.
- Without session tokens, a Wi-Fi scan and Bluetooth discovery, connection, pairing and
  pairing replies need the gate of that operation at the current level.
- `radio.airplane` needs the gates of both radios, with or without session tokens.
- A session whose last activity was stamped later than the shell's clock still times out.

## Updating from 0.1.0-beta.1

- The optional `chrono` feature and `ChronoClock` API now use `jiff` internally.
  Existing feature flags and clock construction remain valid.
- Keep each asynchronous outcome tied to its original `AuthRequestId`. A changed
  continuation, lock, or replacement or removal of its declaration can invalidate
  that request. The shell discards a late result for the retired request.
- Pass `shell.session_time()` or `request.session_time()` to session issuance.
  Use a new `shell.session_time()` sample for permission updates and token
  snapshots. Convert a
  duration into a deadline with `SessionTime::checked_add` for session and
  temporary grant expiry. Each shell accepts tokens issued on its own clock.

## Updating from an earlier checkout

The migration baseline for the rest of this guide is `main` at
`f4ca28ce21a3227d35805a3d9e325ec64f42b25f`, before the authentication, recovery and
resource-boundary changes in PR #8.

## 1. Source changes

| API | Earlier checkout | Current implementation |
|---|---|---|
| `Authenticator::begin` | `begin(&mut self, &Gate, Instant)` | `begin(&mut self, AuthRequestId, &Gate, Instant)` |
| `Authenticator::submit` | `submit(&mut self, Credential, Instant) -> AuthOutcome` | Adds `AuthRequestId` before `Credential`; synchronous return stays `AuthOutcome` |
| `Authenticator::poll` | `Option<AuthOutcome>` | `Option<AuthResponse>` |
| `IconCache::get` | `Rc<Flattened>` | `Option<&Flattened>`; `try_get` returns a detailed error |
| `Command::Notify`, `Toast`, `SetMotion` | Boxed payloads | Inline values; remove `Box::new` at explicit command construction sites |
| `Shell::toast`, `ShellHandle::toast` | `impl Into<Toast>` | `impl Into<ToastInput<'a>>` |
| `CenterChange` | `Added`, `Updated` | Adds `Rejected`; update exhaustive matches |
| `InstanceScreen::Owned` | Stores `Box<dyn Screen>` | Stores opaque `ScreenHandle`; construct with `InstanceScreen::owned(screen)` |

### Authentication

Store the supplied request token with asynchronous work. Return its response from
`poll`, even if cancellation happened before the worker finished:

```rust
use fairing::access::{AuthOutcome, AuthRequestId, AuthResponse};

fn finish_original_request(request: AuthRequestId, outcome: AuthOutcome) -> AuthResponse {
    request.respond(outcome)
}
```

Do not attach the newest token to an old result. Fairing rejects canceled,
superseded and already-consumed requests; cancellation should still release worker
resources. Tokens correlate results from a trusted authenticator, not network
identity. `PinTable::check(credential, now)` supports synchronous use outside a
shell. See [05 Authentication](05-access-control.md#53-what-each-method-draws).

### Issuer-controlled sessions

For 0.3, define `struct App;` and `const VIEW: PermissionKey<App> = PermissionKey::new("view");`.
Import `fairing::access::PermissionKey`. Convert application enums to keys before registration.
Typed grants, snapshots, elements and protected declarations use these same keys.
Pass the key separately to `add_screen(id, VIEW, screen)` and `ElementTree::leaf(VIEW, element)`.
Use `add_tracked_screen(id, shared_key, screen)` or `tracked_leaf(shared_key, element)`
with an `Rc<Cell<PermissionKey<App>>>` for live data. A changed screen key blocks dispatch
until restored or re-registered. For settings, replace the mapping closure with
a default key and `&[("screen-id", OTHER_KEY)]`. The first matching override wins.
See [the element integration example](../session-tokens.md#typed-permission-requirements)
for custom measurement/paint implementations and compilation contracts.

`ShellBuilder::build_protected` adds an opt-in typed registration facade. Enable
`access.session_tokens`, wrap each configured screen/action/status/nav/tile in
`Protected::new(value, declaration)`, and choose a grant name for each operation. Use `SessionGrant::base_for(value)` on the issuer side. The facade does not expose
mutable legacy registration. Protected screen/action icons are hidden on refusal;
screen lifecycle callbacks are also denied after revocation. Factory construction
is deferred to the first authorized hook. See [typed requirements](../session-tokens.md#typed-permission-requirements)
for nested scopes, cleanup and the callback-effect boundary.

Set `[access] session_tokens = true` and return `AuthOutcome::Session(token)` to
adopt split capabilities. The authenticator retains the non-cloneable controller.
Existing authenticators keep their legacy behavior when this flag is false.
`AccessConfig` now uses extensible construction: start with `Default` and set
`session_tokens`, directly or through `.configure(...)`. Implement
`Authenticator::session_ended` to revoke the matching controller after local
detachment. Its default implementation does nothing; detaching the shell reader
does not revoke other readers. Direct subject injection does not
authorize token-mode work; host-owned login flows use the request-bound
`SessionRequested` / `accept_auth_response` path. See [session tokens](../session-tokens.md)
for role expansion, catalog scope, grant expiry and proof boundaries.

`build_protected` now rejects untyped painters/layouts, widget-painter bundles,
image loaders and procedural wallpapers before running setup hooks. Data-only
wallpapers, authenticators and backends remain supported. Put application UI in
`Protected<P, D>` declarations, or retain legacy `build` when trusted host hooks
are intentional.

Icon and widget-painter stores in a protected callback are local to that call.
Do not retain their custom icon IDs for a later frame. For persistent custom
rendering, own the stores in your screen and use them only inside its admitted
callback. App/backend references retain their original meaning.

### Commands and toast inputs

Pass values directly when constructing command variants:

```rust
use fairing::{notify::Toast, shell::Command};

let command = Command::Toast(Toast::new("Saved"));
# let _ = command;
```

Borrowed `&str`/`&String`, owned `String` and `Toast` still work with the toast
helpers. For a custom type previously implementing `Into<Toast>`, first convert it
to an explicitly typed `Toast`. Borrowed text takes the fallible construction
path; an already-created `String` cannot undo caller-side allocation.

### Icon cache

Handle omission and finish using the borrowed path before mutating the cache again:

```rust
use fairing::icons::{IconCache, IconDef};

fn inspect(cache: &mut IconCache, definition: &IconDef) -> Option<usize> {
    let flat = cache.get(definition, 24.0)?;
    Some(flat.polylines.len())
}
```

The default cache limit is 128 entries. `with_capacity_limit(0)` disables cached
icon display; allocation failure can reclaim older entries or omit an icon.
`try_get` distinguishes disabled storage from failed allocation.

## 2. Defaults and refusal handling

| Resource | Current default | Host action |
|---|---|---|
| Shell command queue | 1,024 shared slots, 256 commands per UI/logic update | Configure `command_queue_capacity` and `max_commands_per_update` for the workload |
| Message-based mock channels | 1,024 slots, 256 messages per poll | Use `with_inbox` / clock `*_with_inbox` constructors for connection-specific limits |
| Waiting toasts | 64 pending items, `KeepLatest` in the shell | Use `toast_queue_capacity` and `toast_overflow_policy`; standalone `ToastQueue` defaults to `RejectNew` |
| Notification retention | 100 items including persistent entries; zero selects 100 | Handle protected overflow as refusal rather than relying on unlimited retention |

`ShellHandle::send` and `MockControl::send` now return `false` for a full queue as
well as disconnection. Rejected values are discarded by these compatibility calls.
Void `ShellHandle` helpers discard rejection without calling an application logger.
Use `try_send` to recover the value and distinguish `Full` from `Disconnected`:

```rust
use fairing::{inbox::TrySendError, shell::Command, ShellHandle};

fn submit(handle: &ShellHandle, command: Command) -> Result<(), TrySendError<Command>> {
    handle.try_send(command)
}
```

`try_send_with` reserves capacity before constructing the payload;
`try_send_fallible_with` also releases the reservation when construction fails.
An accepted command is not evicted, but admission does not establish authorization,
execution or display completion. Define refusal/retry and completion handling in
the application. Standard transport internals may synchronize; these APIs do not
establish lock-free or hard real-time execution.

Display APIs such as `try_toast`, `try_notify` and `try_dismiss_notification` expose
storage refusal. Dismissal allocation failure preserves the retained notification
and unread state for a later retry. See [memory limits](../memory-limits.md).

## 3. Host integration and new optional APIs

- **egui/eframe:** update from 0.36.2 to 0.37.0. Use `fairing::egui` to avoid type
  mismatches. The minimum Rust version stays 1.95. The bundled runners process
  shell state during `App::logic`; a custom host should connect `Shell::logic*`
  alongside `Shell::frame*` as described in [01](01-getting-started.md#44-when-you-are-not-using-the-runner).
- **Runtime faults:** use `panic = "unwind"` for callback containment. A faulted
  shell denies gates, closes admission, stops ordinary dispatch and discards failed
  viewport output. Loan helpers restore ownership and propagate to that boundary;
  the interrupted callback does not continue with `None`.
- **Shell replacement:** `restart_with`, `RecoveryUi` and runner recovery callbacks
  expose host-controlled replacement. Obtain new producer handles afterward. There
  is no automatic replay, business rollback or egui/GPU reset.
- **Application transport:** optional `bridge::CommandSink` and `UpdateSource`
  impose no `Clone`, `Send`, `Sync` or `'static` bounds. Implement the chosen
  transport and thread/retry policy in the application; see [06](06-services.md#application-owned-uibusiness-boundary).
- **Fixed storage/display primitives:** `memory::FixedPool` and `DisplayWindow`
  provide bounded owned storage. Fallible display admission and CPU warning/preview
  helpers cover selected paths. Complete renderer OOM survival is unsupported.

## 4. Behavior fixes

- Built-in Wi-Fi, Bluetooth and brightness controls check setting authorization
  before mutating backends.
- Overdue session/elevation/idle deadlines precede queued commands and fresh input;
  waking a stalled UI cannot renew an already-expired session.
- Delayed Boolean acknowledgements preserve newer intent and Set/Toggle ordering.
- Configuration diagnostics redact PINs and configured/reconstructed patterns.
- Dropdown, pattern, hold, numeric draft, wheel, keyboard-request and password-reveal
  ownership is retired when obsolete. Numeric drafts check the exact caller value.
- Gesture regions use current geometry; region-owned presses cannot also activate
  ordinary widgets or hidden corner knocks. Emergency handling remains independent.

The [API contract map](../api-contracts.md) links implementation paths and test
evidence. Component proofs and finite UI histories do not establish complete
concrete UI-state coverage or universal interaction progress.

## Protected mediation ownership

`InstanceScreen::Owned` now stores an opaque `ScreenHandle`. Replace
`InstanceScreen::Owned(Box::new(screen))` with `InstanceScreen::owned(screen)`.
The original screen cannot be borrowed or extracted from that handle. Factory
creation occurs at the first dispatched hook, including legacy shells; move
launch-time setup that must run earlier into explicit application setup.

`runner::run_shell*`, `run_app*` and `Harness::from_builder` accept both shell modes.
For protected built-ins use
`settings::add_all_protected(shell, config, default, &[("screen.id", KEY)])`
or its custom-list variant. A screen that is not in the slice takes the default key.
The keys select requirements during construction and do not grant write permissions. Protected recovery accepts only protected replacements.

Protected operation adapters and their automatic coverage derive from the same
[mediation contract](../protected-contracts.md). New operation declarations do not
require a new proof per screen or a separate verifier registration.


## Public API evolution after 217373f

The following source changes were made after checkout `217373f`.

| Before | Current migration |
| --- | --- |
| External literals for shell/widget configuration, including `..Default::default()` | `let mut c = Type::default(); c.field = value;` or direct field assignment on a default value; configuration structs in the product config modules are non-exhaustive |
| Literals of `ControlMetrics`, `ControlSpec` or `ControlRatios` that name every field | Start from the default or a preset's value and assign the fields you set; each gained fields for the one-mode presets (`stroke_rule`, `status_marks`, `surface_edge`, `fade_floor`, `text_floor`, `edge_floor`) |
| Exhaustive matches on `theme::Preset` or `ElevationStyle` | Add arms for `Preset::Signal`, `Preset::Contrast` and `ElevationStyle::Outline`, or a fallback |
| `Shell::set_theme_dark` or a `theme.dark` write expected to switch the mode | Under a one-mode preset (`Preset::fixed_mode()` is `Some`) both are ignored; read `theme.mode_fixed` to show the choice as unavailable |
| `SessionGrant { gate, base, temporary_until }` | `SessionGrant::new(gate, base, temporary_until)`; read through `gate()`, `is_base()`, `temporary_until()` |
| Exhaustive matches on `SessionError`, `SessionReadError`, `Decl`, `DeclKind` | Handle known cases and retain a fallback; these enums are non-exhaustive |
| `screen::Registry`, `Shell::registry()` or `ProtectedShell::shell()` | `observe()` queries: `screen_ids`, `has_screen`, `screen_is_resident`, `nav_item_rect`, `settings`, `session_token`, `allows`, layout/time/fault/prompt state |
| `Shell::desktop_mut()` | `set_wallpaper`, `set_desktop_page`, `swipe_desktop_to`, `set_dock_placement`, `set_desktop_legibility`, `set_desktop_slot_painter` |
| `Shell::status_bar_mut()` | Edit a copied `status_item_spec(id)` and commit through `set_status_item_spec`; replace slots with `set_status_items`; use named visibility/height/background/icon/tap operations |
| `Shell::nav_bar_mut()` | `set_nav_style`, `set_nav_enabled`, `set_nav_height`, `set_nav_background`; back availability is derived from workspace state |
| `Shell::metrics_spec_mut()` | Edit an owned `metrics_spec()` then commit with `set_metrics_spec` |
| `Shell::services_mut()` | `set_services`, `set_*_backend`, existing `set_clock`, and `request_service(ServiceRequest::...)`; retain a custom backend's command sender for host commands |
| `Shell::access_mut()` | `set_policy`, `set_subject`, existing authenticator/response APIs; token mode never accepts an injected legacy subject |
| `Shell::osk_mut()` | `set_osk_layout`, `toggle_osk_language`, `toggle_osk`, `hide_osk` (feature `osk`) |
| `runner::run_app::<State>(...)` | Prefer inference or use `runner::run_app::<State, _>(...)`; the host type is now generic |

Ordinary `Harness` type annotations still mean `Harness<Shell>`; annotate a
protected harness as `Harness<ProtectedShell>` or let `from_builder` infer it.
Recovery callbacks receive the concrete shell mode and may use its
`restart_with`, `set_recovery_ui` and `take_restart_request` methods.

```rust
use fairing::{Shell, ShellConfig, ProtectedShell, testing::Harness};
let mut harness: Harness<ProtectedShell> = Harness::from_builder(fairing::once(|ctx: &fairing::egui::Context| {
    let config = { let mut c = ShellConfig::default(); c.access.session_tokens = true; c };
    Shell::builder(config).build_protected(ctx)
}))?;
harness.frame();
assert!(harness.shell.observe().session_token().is_none());
# Ok::<(), fairing::Error>(())
```


For individual host decisions, concrete call sites and owned-value migration,
see [Host API decisions](../host-api-decisions.md). Backend replacement attaches
its waker before publication; radio/audio acknowledgements from the old instance
are discarded. Direct `ServiceRequest` commands retain trusted host authority;
user-driven setting writes continue through `set_setting`, and `ProtectedShell`
does not expose this host command API.

## Component inputs and deep layer slots

Unused component fields were removed before the first release. Use the input read
by the built-in widget:

| Removed value | Supported input |
|---|---|
| `ComponentSpec::button`, `ComponentMetrics::button`, `ButtonMetrics` | `MetricsSpec::content_inset` for side padding; `ControlSpec::gap`, `icon`, `stroke_mark` for icon spacing and hold-ring geometry |
| `ComponentSpec::switch`, `ComponentMetrics::switch`, `SwitchMetrics` | `ControlSpec::mark_size`; `ControlRatios::switch_aspect` and `knob_ratio` |
| `ComponentSpec::slider_track_ratio`, `SliderMetrics::track_ratio` | `ControlSpec::slider_track`; `TouchSlider::thickness` overrides one widget |

An explicit per-widget slider thickness takes precedence over `ControlSpec`.
Component spacing such as `slider_label_gap` and `list_row` remains in
`ComponentSpec`. Default built-in rendering is unchanged.

Diagnostic `Instance::layer_slot` and `Instance::slot_layer_id` now use `u64`.
The high bit identifies the pane and the lower 63 bits identify stack depth.
A `Vec<Instance>` allocation is bounded by `isize::MAX` bytes, so supported
32/64-bit host stacks fit within that depth range. Slots are reused when a stack
position is reused. Prefer `Instance::layer_id` when inspecting a live layer.
