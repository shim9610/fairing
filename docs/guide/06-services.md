# 06. Services — wiring real hardware

## 0. The rules

Screens and chrome know nothing about hardware. The Wi-Fi screen sees a
`WifiBackend` trait and cannot tell whether `nmcli`, D-Bus or a mock sits behind
it. Four rules hold that up.

1. **The built-in UI uses backend trait interfaces.** Concrete types are chosen when assembling
   `Services`; ordinary host setters can replace them later without lending the live store.
2. **Snapshot plus command.** Reads go through cached snapshots or the trait's
   narrower accessors. Commands return acceptance/refusal promptly; asynchronous
   completion is observed in subsequent snapshots, and `Waker` asks the host to update.
3. **Keep transport waits off the UI thread.** A worker can exchange commands and
   updates through channels or another application-chosen transport. UI-side polling
   uses non-waiting operations; it must not wait for a worker, message or capacity.
4. **Never block the UI thread.** `poll()`, `poll_at()` and every command method
   (`set_enabled`, `scan`, `connect`, …) must return immediately. Anything slow
   belongs to a worker thread or to a state machine inside the backend.

**Device adapters are yours.** Fairing supplies the traits, `Null*` defaults,
optional `Mock*` simulators and clock implementations, including `SystemClock`.
For device I/O through sysfs, a vendor SDK, D-Bus or a PLC protocol, implement the trait;
anything the shell has no slot for goes in as a custom backend (§5.1).

## 1. The traits

They live in `fairing::services` and all have `Backend` as a supertrait.

```rust,ignore
pub trait Backend {
    fn attach(&mut self, waker: Waker) {}                 // when installed or replaced
    fn poll(&mut self) {}                                // every state update, including logic-only
    fn poll_at(&mut self, now: Instant) { self.poll(); }  // what actually gets called
    fn next_wake(&self) -> Option<Instant> { None }       // when to be woken next
    fn capabilities(&self) -> Capabilities { Capabilities::NONE }
}
```

The `now` in `poll_at` is **the shell's monotonic clock** (`Shell::now()`), not
`Instant::now()`. Headless tests advance that clock virtually, so a time-based
simulation — a scan delay, say — can be verified with no `sleep`. The flip side:
a backend that calls `Instant::now()` internally throws that away.

With a shell/state runner, `poll_at` also runs from `App::logic` while the window has
no UI pass. It stays on the same event-loop thread. A subsequent UI pass reuses the
update instead of polling a second time. Once `Shell::logic*` is used, its monotonic
clock advances with wall time; frame-only headless hosts retain virtual input time.
Use `Waker` or `next_wake` even while hidden: animations and continuous repaint do not
drive background polling.

Eight traits, one for each kind of hardware the built-in UI shows:

| Trait | What it covers | Key methods |
|---|---|---|
| `ClockSource` | Wall clock | `now() -> WallTime`, and optionally `set_time(utc_secs) -> ServiceResult` (defaults to `Unsupported`) |
| `PowerBackend` | Battery and power | `battery() -> Option<BatterySnapshot>`, `request(PowerRequest) -> ServiceResult` (`Reboot`, `Shutdown`, `Suspend`) |
| `WifiBackend` | Wi-Fi | `snapshot() -> WifiSnapshot`, `enabled()`, `strength()`, `set_enabled`, `scan`, `connect(ssid, psk, hidden)`, `disconnect`, `forget(ssid)` |
| `BluetoothBackend` | Bluetooth | `snapshot() -> BtSnapshot`, `enabled()`, `any_connected()`, `set_enabled`, `set_discovering`, `pair`, `respond_pairing`, `connect`, `remove` |
| `DisplayBackend` | Brightness and screen power | `brightness() -> Option<u8>`, `set_brightness`, `set_idle_inhibit(bool)`, `idle_inhibited() -> Option<bool>`, `set_power`, `info() -> DisplayInfo` |
| `AudioBackend` | Volume and cues | `volume() -> Option<AudioSnapshot>`, `set_volume(u8)`, `set_muted(bool)`, and optionally `play_cue(Cue)` |
| `NetworkBackend` | Interfaces, addresses, hostname | `interfaces() -> Vec<IfaceSnapshot>`, `ethernet_up() -> Option<bool>`, and optionally `configure(iface, IpConfig)`, `hostname()`, `set_hostname` |
| `InfoBackend` | What the device says about itself | `device() -> DeviceInfo` — model, serial, firmware, OS, uptime, each optional |

The default `enabled()`, `strength()` and `any_connected()` accessors call
`snapshot()` and select a field. A snapshot with owned strings or non-empty lists
may allocate when cloned; an empty snapshot need not. Status items call these
accessors when their eligible items are rendered, so direct cached-field
implementations can avoid copying data that the item does not use.

`DisplayBackend` drives `keep_awake` (idle inhibition, see
`ChromePolicy::keep_awake` in [03 Chrome](03-chrome.md)), the `tile.brightness`
slider and `status.brightness`. Built-in controls do not call `set_power`; trusted
ordinary-host code can call it through `ServiceRequest::DisplayPower` and
`Shell::request_service`. `AudioBackend` drives `settings.sound` and `status.volume`, and is asked
for `Cue::Notify` when a new notification arrives (unless `ui.silent` is on).
`NetworkBackend` drives `status.ethernet` — `ethernet_up()` is queried when that item is rendered, so
answer it from a cache — and `settings.network`: the interface cards, an IPv4 form (DHCP or a
manual address, checked with `std::net` before `configure` is called) and the hostname, the
editing behind the `settings.network.edit` gate. The screen is registered when the backend
reports `Capabilities::ETHERNET`. `InfoBackend` fills `settings.about`.

Wi-Fi and Bluetooth state types, in brief:

```rust,ignore
pub enum WifiState { Off, Idle, Scanning, Connecting, Connected { ssid: String, strength: u8 }, Failed { reason: String } }
pub struct WifiSnapshot { pub enabled: bool, pub state: WifiState, pub networks: Vec<Network>, pub known: Vec<String> }
pub struct BtSnapshot { pub enabled: bool, pub discovering: bool, pub devices: Vec<BtDevice>, pub pending: Option<PairingRequest> }
```

`connect` borrows the application-supplied PSK. Application UI and the backend
control their own buffers and any copies needed for asynchronous work.

### Connecting is yours

The `request_service` examples below run in trusted host code with an ordinary
`Shell`. This API does not apply access-gate checks and is unavailable on
`ProtectedShell`. Do not use these calls as permission checks for user actions.
User-driven setting writes use `set_setting`; custom device operations need an
authorized application path and any device-side checks required by the product.

The built-in `settings.wifi` screen **shows the networks and does not connect to
them.** The radio toggle and the scan button are the screen's, because neither
carries a secret nor a choice. A tap on a network row leaves as an event and
nothing else happens:

```rust
# use fairing::ShellEvent;
# struct App { password_sheet: Option<String> }
# impl App {
# fn on_events(&mut self, shell: &mut fairing::Shell) {
for event in shell.poll_events() {
    if let ShellEvent::WifiNetworkTapped { ssid, secured, known } = event {
        if secured && !known {
            self.password_sheet = Some(ssid);   // your own sheet, your own buffer
        } else {
            let _ = shell.request_service(fairing::services::ServiceRequest::WifiConnect { ssid: &ssid, psk: None, hidden: false });
        }
    }
}
# }
# }
```

**Take this event or the list does nothing when tapped.** That is the one thing
to remember here, and it is deliberate: whether to ask for a password, what to
ask with, where the profile is stored and whether a saved network should
reconnect on a single tap are decisions about your device, not about a shell.
Nothing stops you from connecting on every tap if that suits the machine.

The application owns the password buffer. `connect` takes
`psk: Option<&str>` and [`TextField`](04-customization.md) borrows a
`&mut String`, so the buffer is yours from end to end — hold it in a zeroizing
type if you want one. Reserving capacity can reduce reallocations, but it neither
limits input length nor prevents copies in egui, the allocator or the backend:

```rust,ignore
let mut psk = zeroize::Zeroizing::new(String::with_capacity(64)); // room for a 63-character WPA2 passphrase
fairing::widgets::show(TextField::new(&mut psk).password(true).hint("Password"), ui, &mut cx.widgets());
```

`fairing` does not depend on `zeroize`. `TextField::password(true)` clears the
`TextEdit` undo history each pass to avoid retaining plaintext undo snapshots
under the widget's id. This is separate from clearing the application buffer;
it does not establish that every renderer or allocator copy is erased.
The field also has an eye that shows the
text; `.reveal(false)` takes it away, and a shown field comes back masked once
it leaves the screen.

**Holding** a row reports separately, and that is where forgetting a network
goes:

```rust
# use fairing::ShellEvent;
# fn on_event(shell: &mut fairing::Shell, event: ShellEvent) {
# match event {
ShellEvent::WifiNetworkLongPressed { ssid, known } if known => {
    let _ = shell.request_service(fairing::services::ServiceRequest::WifiForget(&ssid));
}
# _ => {}
# }
# }
```

One press never means two things — the release that ends a hold does not also
arrive as `WifiNetworkTapped`.

For a hidden network, collect the SSID
and the password in your own screen and call
`shell.request_service(fairing::services::ServiceRequest::WifiConnect { ssid: &ssid, psk, hidden: true })`.

### Pairing a Bluetooth device

The crate provides a confirmation interaction for a backend-supplied passkey. The
backend raises the request and supplies the number; the screen shows the number so
it can be checked against the other device, and Confirm answers with
`respond_pairing(true, None)`:

```rust,ignore
pub struct PairingRequest { pub addr: String, pub passkey: Option<u32> }
// -> BtSnapshot::pending, drawn by settings.bluetooth
fn respond_pairing(&mut self, accept: bool, passkey: Option<u32>) -> ServiceResult;
```

Passkey confirmation reports acceptance or rejection. For a PIN the user has to
type, provide an application-owned input sheet and pass the result as the
`passkey` argument.

## 2. `Capabilities` — declaring what works

```rust,ignore
pub struct Capabilities(pub u32);
impl Capabilities {
    pub const NONE: Self;
    pub const BATTERY: Self;
    pub const POWER_CONTROL: Self;
    pub const WIFI: Self;
    pub const BLUETOOTH: Self;
    pub const CLOCK_SET: Self;
    pub const VOLUME: Self;       // an AudioBackend reports it: status.volume, settings.sound
    pub const BRIGHTNESS: Self;   // a DisplayBackend reports it: status.brightness, the tile
    pub const ETHERNET: Self;     // a NetworkBackend reports it: status.ethernet
}
```

Eligibility is specific to each surface. For example, `status.ethernet`,
`status.volume` and `status.brightness` require their capability bits and the
corresponding available values. A `Capabilities::NONE` backend does not remove
all related UI: default settings registration still includes Display, Sound,
Date & time and About. The clock can also be shown with `NullClock`.

## 3. Assembling `Services`

```rust
fn null_everything() -> fairing::Services {
    // Even the clock is a fixed epoch - for headless tests that must not see the wall clock.
    fairing::Services::null()
}

fn defaults() -> fairing::Services {
    fairing::Services::builder().build() // real clock, null everything else
}
```

The builder swaps in only what you name; everything else stays `Null*` — **except
the clock**, which defaults to `clock::SystemClock`. For a deterministic fixed
time, either say `.clock(NullClock)` or use `Services::null()`.

```rust
use fairing::services::clock::SystemClock;
use fairing::services::mock::{MockBluetooth, MockDisplay, MockPower, MockWifi};

fn mixed() -> fairing::Services {
    fairing::Services::builder()
        .clock(SystemClock::with_offset(540)) // UTC+9, no DST - see §8
        .power(MockPower::new(85, false))
        .wifi(MockWifi::new())
        .bluetooth(MockBluetooth::new())
        .display(MockDisplay::new(70))
        .build()
}
```

## 4. Developing against mocks

The `mock` feature (on by default) provides clock, power, Wi-Fi, Bluetooth,
display, audio, network and device-info simulators in `fairing::services::mock`.
The six message-based simulators expose `MockControl<M>` (`Clone + Send`) and
use nonblocking channel operations. Display and device info have no input channel.
Default channels hold at most 1,024 messages and process at most 256 per poll.
A full batch schedules another poll, so accepted backlog continues without fresh
input. Transport internals may synchronize; backend code does not acquire locks.

```rust
use fairing::services::mock::{MockPower, MockWifi, WifiMsg};
use fairing::services::{Services, WifiState};

fn scenario() -> (Services, fairing::services::mock::MockControl<WifiMsg>) {
    let wifi = MockWifi::new();
    let control = wifi.control(); // Clone + Send - hand it to another thread if you like

    let mut power = MockPower::new(85, false);
    power.drain_per_min = 3; // 3 % a minute; it schedules its own repaints through next_wake

    let services = Services::builder().wifi(wifi).power(power).build();

    // Inject state from anywhere - a test body, a scenario thread.
    // This new private queue has room for the initial snapshot.
    let accepted = control.send(WifiMsg::State(WifiState::Connected {
        ssid: "demo-ap".to_owned(),
        strength: 3,
    }));
    assert!(accepted);

    (services, control)
}
```

`fairing::services::mock::services()` bundles a running clock, a 72 % battery,
Wi-Fi, Bluetooth and a display at 70 % brightness in one call — handy for demos.

**Deterministic time.** Time-based scenarios such as scan and connect delays never
touch `Instant::now()`. The first `poll_at(now)` fixes the deadline at
`now + delay`, and later `poll_at` calls compare against the time they are given.
A headless test only has to advance virtual time frame by frame to reproduce "the
scan finishes 50 ms later" with no `sleep` — `mock_wifi_scan_completes_via_next_wake`
in `tests/m1_services.rs` is the worked example. The backend reports the
deadline through `next_wake()`, the shell arms `request_repaint_after` for it, and
no worker or polling loop is needed.

The real pattern for waking the UI from another thread is in `examples/demo.rs` —
a scenario thread that jitters the Wi-Fi strength every four seconds.

```rust
# use std::time::Duration;
# use fairing::services::mock::{MockWifi, WifiMsg};
# use fairing::services::WifiState;
# use fairing::inbox::QueueErrorKind;
# fn spawn(shell: &fairing::Shell, wifi: &MockWifi) {
# let wifi_control = wifi.control();
let waker = shell.handle().waker().clone(); // Clone + Send
std::thread::spawn(move || loop {
    std::thread::sleep(Duration::from_secs(4));
    // ... work out the new strength ...
#   let new_state = WifiState::Idle;
    match wifi_control.try_send(WifiMsg::State(new_state)) {
        Ok(()) => waker.wake(), // ask the UI thread for another frame
        Err(error) if error.kind() == QueueErrorKind::Full => {
            // This scenario skips a transient strength sample; the next tick is newer.
        }
        Err(_) => break, // the backend is gone
    }
});
# }
```

That thread is allowed to `sleep` — **it is not the UI thread**. What is banned is
blocking the UI thread inside `poll`, `poll_at` or a command method, not sleeping
in a worker.

## 5. Writing a real backend

An implementation that keeps to §0 usually looks like "a worker thread, two
channel pairs, and a `Waker`". The backend struct lives on the UI thread; the
heavy work — reading device files, shelling out to `nmcli`, calling D-Bus — is the
worker's.

```rust
use fairing::inbox::{
    ConfiguredInbox, ConfiguredSender, Inbox, InboxConfig, QueueCapacityError, QueueErrorKind,
};
use fairing::services::{
    Backend, Capabilities, ErrorKind, ServiceError, ServiceResult, Waker,
    WifiBackend, WifiSnapshot, WifiState,
};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

enum FromWorker {
    Snapshot(WifiSnapshot),
}

enum ToWorker {
    SetEnabled(bool),
    Scan,
    Connect { ssid: String, psk: Option<String>, hidden: bool },
    Disconnect,
    Forget(String),
}

pub struct RealWifi {
    latest: WifiSnapshot,
    from_worker: ConfiguredInbox<FromWorker>,
    to_worker: SyncSender<ToWorker>,
    worker: Option<(Receiver<ToWorker>, ConfiguredSender<FromWorker>)>,
    batch_limit: usize,
    pending_poll: Option<Instant>,
}

impl RealWifi {
    pub fn spawn(updates: InboxConfig) -> Result<Self, QueueCapacityError> {
        // Chosen command capacity for this driver; commands are never evicted.
        let (to_worker, commands) = mpsc::sync_channel(64);
        let (sender, from_worker) = Inbox::configured(updates)?;
        Ok(Self {
            latest: WifiSnapshot::default(),
            from_worker,
            to_worker,
            worker: Some((commands, sender)),
            batch_limit: updates.batch_limit,
            pending_poll: None,
        })
    }

    // Call Waker::wake after changing the budget so a paused connection can resume.
    pub fn set_inbox_batch_limit(&mut self, limit: usize) {
        self.batch_limit = limit;
        self.from_worker.set_batch_limit(limit);
        self.pending_poll = None;
    }

    fn send(&self, cmd: ToWorker) -> ServiceResult {
        self.to_worker.try_send(cmd).map_err(|error| match error {
            TrySendError::Full(_) => ServiceError::new(ErrorKind::Busy, "command queue full"),
            TrySendError::Disconnected(_) => ServiceError::new(ErrorKind::Io, "worker unavailable"),
        })
    }
}

impl Backend for RealWifi {
    fn attach(&mut self, waker: Waker) {
        let Some((commands, updates)) = self.worker.take() else { return; };
        thread::spawn(move || {
            // Only this worker may block on commands, device I/O or update capacity.
            while let Ok(cmd) = commands.recv() {
                let snapshot = match cmd {
                    ToWorker::SetEnabled(on) => WifiSnapshot { enabled: on, ..WifiSnapshot::default() },
                    ToWorker::Scan => WifiSnapshot { state: WifiState::Scanning, ..WifiSnapshot::default() },
                    ToWorker::Connect { ssid, .. } => WifiSnapshot {
                        state: WifiState::Connected { ssid, strength: 3 },
                        ..WifiSnapshot::default()
                    },
                    ToWorker::Disconnect | ToWorker::Forget(_) => WifiSnapshot::default(),
                };
                let mut update = FromWorker::Snapshot(snapshot);
                loop {
                    match updates.try_send(update) {
                        Ok(()) => { waker.wake(); break; }
                        Err(error) if error.kind() == QueueErrorKind::Full => {
                            update = error.into_inner();
                            // Keep this update, backpressure commands, and avoid a busy loop.
                            thread::sleep(Duration::from_millis(20));
                        }
                        Err(_) => return, // the UI-side receiver was dropped
                    }
                }
            }
        });
    }

    fn poll_at(&mut self, now: Instant) {
        let mut consumed = 0;
        for FromWorker::Snapshot(snapshot) in self.from_worker.drain() {
            self.latest = snapshot;
            consumed += 1;
        }
        // One conservative extra poll is allowed when the batch exactly empties the queue.
        self.pending_poll = (self.batch_limit > 0 && consumed == self.batch_limit).then_some(now);
    }

    fn next_wake(&self) -> Option<Instant> {
        self.pending_poll
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::WIFI
    }
}

impl WifiBackend for RealWifi {
    fn snapshot(&self) -> WifiSnapshot {
        self.latest.clone()
    }
    fn set_enabled(&mut self, on: bool) -> ServiceResult {
        self.send(ToWorker::SetEnabled(on))
    }
    fn scan(&mut self) -> ServiceResult {
        self.send(ToWorker::Scan)
    }
    fn connect(&mut self, ssid: &str, psk: Option<&str>, hidden: bool) -> ServiceResult {
        self.send(ToWorker::Connect { ssid: ssid.to_owned(), psk: psk.map(str::to_owned), hidden })
    }
    fn disconnect(&mut self) -> ServiceResult {
        self.send(ToWorker::Disconnect)
    }
    fn forget(&mut self, ssid: &str) -> ServiceResult {
        self.send(ToWorker::Forget(ssid.to_owned()))
    }
}
```

Three rules to keep:

1. **`RealWifi` itself, on the UI thread, has no lock.** `latest` changes only in
   `poll_at()` in this example; the shell calls it on the UI thread.
2. **Command methods post to the channel and return.** `connect()` does not wait
   for the connection; completion shows up as a changed `snapshot()` after the
   next `poll_at()`.
3. **When the worker changes state, call `Waker::wake()`.** Without it the screen
   may not refresh until another wake or input — egui repaints reactively by default
   (see `repaint` in [01 Getting started](01-getting-started.md)).

Plug it in with `Services::builder().wifi(RealWifi::spawn(InboxConfig::default())?).build()`
from a function returning `Result`. The Wi-Fi screen is unchanged. A full command
queue returns `Busy` immediately; the application chooses whether to retry. The
worker retains one pending update and waits for capacity before taking another
command. Configure update storage and the per-poll budget for that connection;
`Unbounded` storage remains an explicit option for a trusted producer. To resume a
zero budget, call `set_inbox_batch_limit` and wake the shell. Replace the example
snapshot construction with your driver I/O.

### 5.1 Anything else: a custom backend

A door switch, a card reader, a PLC link, a scale — the shell has no slot for them,
and it does not need one. `ServicesBuilder::custom` takes any `Backend`, and from then
on it is treated like the built-in ones: `attach` hands it the `Waker` at start-up,
`poll_at` runs during operational state updates and `next_wake` requests the next repaint. A screen reaches it
by its type with `cx.services.custom::<T>()` (or `custom_mut` to send it a command).
One per type — a second of the same type replaces the first.

```rust
use fairing::inbox::{
    ConfiguredInbox, ConfiguredSender, Inbox, InboxConfig, QueueCapacityError, QueueErrorKind,
};
use fairing::services::{Backend, Waker};
use fairing::{screen, Cx, Services, Shell};
use std::time::{Duration, Instant};

/// A door switch on a GPIO line, watched by a worker thread.
pub struct DoorSensor {
    edges: ConfiguredInbox<bool>,
    worker: Option<ConfiguredSender<bool>>,
    batch_limit: usize,
    pending_poll: Option<Instant>,
    open: bool,
}

impl DoorSensor {
    pub fn new(config: InboxConfig) -> Result<Self, QueueCapacityError> {
        let (worker, edges) = Inbox::configured(config)?;
        Ok(Self {
            edges, worker: Some(worker), batch_limit: config.batch_limit,
            pending_poll: None, open: false,
        })
    }

    // Call Waker::wake after changing the budget, including when resuming from zero.
    pub fn set_inbox_batch_limit(&mut self, limit: usize) {
        self.batch_limit = limit;
        self.edges.set_batch_limit(limit);
        self.pending_poll = None;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Backend for DoorSensor {
    fn attach(&mut self, waker: Waker) {
        if let Some(tx) = self.worker.take() {
            std::thread::spawn(move || {
                // Replace this single sample with GPIO I/O. Only the worker may wait.
                let mut edge = true;
                loop {
                    match tx.try_send(edge) {
                        Ok(()) => { waker.wake(); break; }
                        Err(error) if error.kind() == QueueErrorKind::Full => {
                            edge = error.into_inner();
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(_) => break,
                    }
                }
            });
        }
    }

    fn poll_at(&mut self, now: Instant) {
        let mut consumed = 0;
        for open in self.edges.drain() {
            self.open = open;
            consumed += 1;
        }
        self.pending_poll = (self.batch_limit > 0 && consumed == self.batch_limit).then_some(now);
    }

    fn next_wake(&self) -> Option<Instant> {
        self.pending_poll
    }
}

fn services() -> Result<Services, QueueCapacityError> {
    Ok(Services::builder().custom(DoorSensor::new(InboxConfig::default())?).build())
}

fn add_door_screen(shell: &mut Shell) {
    shell.add(screen("door", |ui: &mut egui::Ui, cx: &mut Cx<'_>| {
        if let Some(door) = cx.services.custom::<DoorSensor>() {
            ui.label(if door.is_open() { "Door open" } else { "Door closed" });
        }
    }));
}
```

A status bar item or a tile of your own reads it the same way, through its `cx`.

## 6. Hiding what the hardware cannot do

The status bar and tiles consult backend capabilities when refreshing their eligible items.

```rust,ignore
// the status bar, from measure_builtin in crates/fairing/src/chrome/status_bar.rs
StatusItem::Wifi => parts.services.wifi.capabilities().contains(Capabilities::WIFI).then_some(style.size),
StatusItem::Battery => parts.services.power.battery().map(|_| style.size * 1.4), // the value itself decides
```

Battery presence is decided by `battery()` returning `Some`, not by
`Capabilities::BATTERY`. A mains-only device with no battery can report
`POWER_CONTROL` if it supports reboot or shutdown, and the battery item simply does not
appear.

For "usable if supported, dimmed if not" — the rotation-lock tile — pull it into a
helper:

```rust,ignore
pub fn rotation_lock_available(display: Capabilities) -> bool {
    display != Capabilities::NONE
}
```

Report exactly what your backend supports. Over-reporting can expose controls whose commands return `Unsupported`; under-reporting
can hide supported features.

## 7. Reading and writing settings

```rust,ignore
pub struct SettingKey(pub Cow<'static, str>);   // "display.brightness", "app.heater" …
#[non_exhaustive]                                // match with a `_` arm: more kinds may come
pub enum SettingValue { Bool(bool), Int(i64), Float(f64), Text(String) }
```

Built-in keys are constants in `fairing::settings::keys`. Put your own under
`app.*` so they cannot collide.

| Constant | String | Backend it reaches |
|---|---|---|
| `keys::WIFI_ENABLED` | `"wifi.enabled"` | `WifiBackend::set_enabled` |
| `keys::BLUETOOTH_ENABLED` | `"bluetooth.enabled"` | `BluetoothBackend::set_enabled` |
| `keys::DISPLAY_BRIGHTNESS` | `"display.brightness"` | `DisplayBackend::set_brightness` (0..=100) |
| `keys::RADIO_AIRPLANE` | `"radio.airplane"` | Inverts Wi-Fi and Bluetooth together |
| `keys::THEME_DARK` | `"theme.dark"` | The theme crossfade — no backend, internal to the shell. Fixed, and a write ignored, under a one-mode preset (`signal`, `contrast`) |
| `keys::THEME_MODE_FIXED` | `"theme.mode_fixed"` | Read-only, written by the shell: `true` while the active preset is drawn in one mode only; absent otherwise |
| `keys::AUDIO_VOLUME` | `"audio.volume"` | `AudioBackend::set_volume` (0..=100) |
| `keys::AUDIO_MUTED` | `"audio.muted"` | `AudioBackend::set_muted` |
| `keys::UI_SILENT` | `"ui.silent"` | None; a new notification asks for no `Cue::Notify` while it is on |
| `keys::DISPLAY_ROTATION_LOCK` | `"display.rotation_lock"` | None; §6's `rotation_lock_available` only controls how it draws |
| `keys::UI_CLOCK_12H` | `"ui.clock_12h"` | None; **the status bar clock reads it** — see §8 |

Write through `ShellHandle::set_setting`, from any thread.

```rust
fn set_brightness(shell: &fairing::Shell) {
    use fairing::settings::{keys, SettingValue};
    shell.handle().set_setting(keys::DISPLAY_BRIGHTNESS, SettingValue::Int(80));
}
```

**The gate is the key name.** Assign `[access.gates] "display.brightness" = "operator"`
and a setting write below that level is refused — the setting value stays put
and you get
`ShellEvent::Access(AccessEvent::UnlockRequested { gate, then: Some(LaunchAction::Set(key, value)) })`
instead ([05 §2.3](05-access-control.md#23-where-enforcement-happens)).

A write that passes the gate does three things in order: update the in-memory
`SettingsView`, call the matching backend if it is a built-in key
(`apply_setting_to_backend`, the table above; queued for an outstanding Bool write), and emit
`ShellEvent::SettingChanged { key, value }`.

For Wi-Fi, Bluetooth and audio mute, at most one command per key is awaiting a
confirming snapshot. Subsequent writes update the desired target behind it; `Toggle`
inverts that target before consulting the snapshot. On confirmation the next target is
sent if needed. This can take more than one poll; unchanged cached values cannot
acknowledge later commands ahead of the first. Intermediate queued targets are coalesced,
and an already satisfied target with no outstanding command is a backend no-op.
Backends reflecting a write immediately leave no pending request, so a later external
change is not hidden behind an already completed target.
Synchronous rejection or a newly entered Wi-Fi failure clears the failed request and queued
target. With no request pending, external backend changes are the source of truth again.
An existing cached Wi-Fi failure does not reject a command sent after that failure.
Audio backends returning `None` from `volume()` cannot confirm a mute target: those writes
are dispatched in order and toggles use the settings view until feedback is available.
The UI keeps accepting input while a backend is pending; a backend with feedback must report its
completion or failure and wake the UI, as for its other asynchronous operations.

Changing `radio.airplane` also updates and emits `SettingChanged` for both radio keys.
Enabling an individual radio clears airplane mode without enabling the other one.
Persist the emitted changes so the latest values retain the requested coupled configuration.
Restoring backend-controlled values still depends on backend acceptance.

Read inside a screen with `cx.settings.get(&key)`; `Cx::settings` is a read-only
view.

### 7.1 Keeping settings across a restart

**The shell writes no files.** Where a device keeps its settings — a file, a database, an
EEPROM, a PLC — and how often and how safely it writes them is the device's business. The shell hands you both ends:

- **Saving**: every change arrives as `ShellEvent::SettingChanged { key, value }`. Store it.
- **Restoring**: `Shell::restore_settings` takes what you stored and puts it back — in the
  table, at the backends, in the theme and the language. This trusted startup API
  does not check gates or emit `SettingChanged`; the host must select and validate
  the stored values it supplies.
  The theme switches at once, without the crossfade, and `radio.airplane` is applied after the
  rest and only ever turns the radios off.

```rust
use fairing::settings::{SettingKey, SettingValue};
use fairing::{Shell, ShellEvent};

/// Where the device keeps its settings — a file, a database, an EEPROM.
struct Store;

impl Store {
    fn save(&mut self, _key: &SettingKey, _value: &SettingValue) {}
    fn load(&self) -> Vec<(SettingKey, SettingValue)> {
        Vec::new()
    }
}

/// Once, right after the shell is built.
fn restore(shell: &mut Shell, store: &Store) {
    shell.restore_settings(store.load());
}

/// Every frame, with the rest of your event handling.
fn on_events(shell: &mut Shell, store: &mut Store) {
    for event in shell.poll_events() {
        if let ShellEvent::SettingChanged { key, value } = event {
            store.save(&key, &value);
        }
    }
}
```

Two things to mind on the saving side:

- **A slider can emit several changes during a drag.** Rather than writing a file per event, keep the latest value per key and write after a pause.
- **Not on the UI thread.** File IO inside the frame stalls it. Hand the write to a thread of
  your own over a channel.

## 8. Clocks and time zones

```rust,ignore
pub struct WallTime { pub utc_secs: u64, pub offset_min: i32 }  // local = UTC + offset_min minutes
```

There are two clock backends.

| Backend | Feature | Behaviour |
|---|---|---|
| `clock::SystemClock` | always | `SystemTime` plus a **fixed offset you supply**. No additional clock dependency and no automatic daylight-saving adjustment; the host must update the offset when the applicable civil-time offset changes |
| `clock::ChronoClock` | `chrono` | Reads the system time zone through optional `jiff`, using installed zoneinfo or a bundled database on supported platforms without zoneinfo. The feature and type names are retained for compatibility |

```rust
use fairing::services::clock::SystemClock;

fn kst_clock() -> SystemClock {
    SystemClock::with_offset(540) // UTC+9, in minutes
}
```

```rust
use fairing::services::clock::ChronoClock;   // needs features = ["chrono"]

let services = fairing::Services::builder().clock(ChronoClock::new()).build();
```

The offset has no `fairing.toml` key — pass it in code. Neither clock implements
`ClockSource::set_time`, so both return the default `Err(Unsupported)`: changing
the system clock is a privilege question, and that belongs to your own backend.

### 8.1 Connecting the time source later

`Services::builder().clock(..)` is the connection before the shell exists.
`Shell::set_clock` is the same connection afterwards, for a device that learns
its time from a PLC, a GPS receiver or an NTP sync rather than at startup. The
status bar, the shade and `settings.datetime` all read `services.clock`, so one
call moves them together.

```rust
fn go_to_kst(shell: &mut fairing::Shell) {
    use fairing::services::clock::SystemClock;
    shell.set_clock(SystemClock::with_offset(540));
}
```

Built-in time displays read the clock backend. A host can request
`ServiceRequest::SetTime`; the `ClockSource` implementation decides whether to accept it.

### 8.2 12- or 24-hour

Two separate decisions, deliberately.

| Decision | Whose | Where |
|---|---|---|
| The clock's **shape** — minutes, seconds, the date in front | The integrator's; it is part of how the status bar is laid out | `[status_bar] clock_format`: `"hm"`, `"hms"`, `"date_hm"` and the 12-hour spellings `"hm12"`, `"hms12"`, `"date_hm12"` |
| The **hour convention** — 12 or 24 | The device owner's, and it changes while the shell runs | The `keys::UI_CLOCK_12H` setting, which the built-in `settings.datetime` screen's "24-hour time" switch writes |

The status bar takes the shape you configured and applies the setting to it each
frame (`ClockFormat::with_hour12`), so `"hms"` becomes `"9:30:00 AM"` the moment
someone throws the switch, and back again. Write the setting yourself to follow a
device policy:

```rust
fn use_12_hour(shell: &fairing::Shell) {
    use fairing::settings::{keys, SettingValue};
    shell.handle().set_setting(keys::UI_CLOCK_12H, SettingValue::Bool(true));
}
```

For headless tests and deterministic demos, use `MockClock`.

```rust
use fairing::services::mock::MockClock;
use fairing::services::WallTime;

fn fixed_2024() -> MockClock {
    MockClock::fixed(WallTime { utc_secs: 1_704_069_000, offset_min: 540 }) // stopped
}

fn running_2024() -> MockClock {
    MockClock::running(WallTime { utc_secs: 1_704_069_000, offset_min: 540 }) // follows the shell clock
}
```

`fixed` does not advance automatically; `running` starts at the time of the first `poll_at` and
follows the shell's monotonic clock. Either one can be jumped to an arbitrary time
by sending `ClockMsg::Set(WallTime)` to the `MockControl<ClockMsg>` from
`control()`.

## Bounded service channels

Choose storage and work limits per connection with `Inbox::configured({ let mut config = InboxConfig::default(); config.capacity = InboxCapacity::Bounded(1024); config.batch_limit = 256;  config })`. Both worker examples
above use configured update channels and finite polling. `InboxCapacity::Unbounded`
selects unlimited storage for a trusted, rate-controlled producer; `drain()` still
respects the finite `batch_limit`. A zero batch limit pauses consumption. After a
full batch, schedule another poll through `Backend::next_wake`; this avoids leaving
backlog asleep once the producer's wake has been consumed. A conservative extra
empty poll clears that deadline. A paused connection needs an explicit resume path
if it is expected to consume again.

The message-based mocks use `InboxConfig::default()` (1,024 slots, 256 messages per
poll). Existing constructors keep their signatures. To choose limits explicitly:

```rust
use fairing::inbox::{InboxCapacity, InboxConfig};
use fairing::services::mock::MockWifi;
let mut wifi = MockWifi::with_inbox({ let mut config = InboxConfig::default(); config.capacity = InboxCapacity::Bounded(32); config.batch_limit = 8;  config })?;
wifi.set_inbox_batch_limit(0); // pause; accepted messages and controls remain valid
wifi.set_inbox_batch_limit(8); // resume; poll again after changing the budget
# Ok::<(), fairing::inbox::QueueCapacityError>(())
```

`MockPower`, `MockBluetooth`, `MockAudio` and `MockNetwork` also have `with_inbox`;
`MockClock` has `fixed_with_inbox` and `running_with_inbox`. All six expose
`set_inbox_batch_limit`. Wake the shell when changing the limit outside its normal
poll cycle, just as after an accepted producer update. A zero queue budget does not
pause the mock's independent timed simulation.

`MockControl::try_send` and `ConfiguredSender::try_send` return the original message
on `Full` or `Disconnected`, without evicting accepted messages. The caller chooses
retry, coalescing or rejection. Compatibility `MockControl::send` returns `false`
for **either** reason and discards the rejected message; use `try_send` when the
reason or ownership matters. A full queue is not evidence that the backend died.

For direct bounded admission use `Inbox::bounded(capacity)`, `try_send`/`try_send_with`
and `drain_up_to(limit)`. Existing `Inbox::pair()` remains an explicitly unbounded
compatibility API; use `drain_up_to(limit)` to bound its work. Transport internals
may synchronize, but UI methods never wait for queue capacity. Slot counts do not
bound payload bytes or guarantee recoverable startup allocation; see
[memory limits](../memory-limits.md).

## Application-owned UI/business boundary

Use `fairing::bridge::{CommandSink, UpdateSource}` when a screen should submit
application commands and receive updates through a transport you choose. The two
traits are independent: a display-only screen can use just `UpdateSource`.

```rust
use fairing::bridge::{CommandSink, UpdateSource};

fn submit<P: CommandSink<Vec<u8>>>(
    port: &mut P,
    bytes: Vec<u8>,
) -> Result<(), (Vec<u8>, P::Error)> {
    port.try_send(bytes)
}

fn receive<P: UpdateSource<Vec<u8>>>(
    port: &mut P,
) -> Result<Option<Vec<u8>>, P::Error> {
    port.try_recv()
}
```

`CommandSink::try_send` transfers ownership on acceptance and returns the original
message together with the adapter's error on refusal. Acceptance does not mean
business execution or remote acknowledgement. `UpdateSource::try_recv` returns one
update or `Ok(None)` when none is available now; adapters express disconnection in
their own error type. These traits support trait objects with specified message
and error types.

There are no `Clone`, `Send`, `Sync` or `'static` bounds. Owned buffers, shared
handles and caller-scoped borrows can be used where the adapter supports them.
Moving a buffer does not require copying its contents at this interface; a
particular adapter may still allocate, copy or serialize it.

Fairing supplies no default adapter here. Choose ownership-moving channels,
lock-free queues, shared buffers or a TCP adapter to suit the application. UI-side
methods must return promptly; the traits do not enforce lock freedom or a time
bound. For network work, an application-managed outbox/receive buffer can keep the
UI call independent of network progress. Bound the number of updates consumed in
one pass and arrange wakeups in the host.

A screen can capture its adapter or use `Cx::app_mut` to reach it. This does not
replace `ShellHandle`'s internal command queue or restrict callbacks from reaching
other captured resources. Thread creation, delivery ambiguity, retries, reconnects,
UI replacement and continued business-worker execution belong to the application.
