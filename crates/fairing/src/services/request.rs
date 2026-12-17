//! Concrete commands for trusted host backends.

/// A concrete backend command from the trusted ordinary-shell host.
///
/// This replaces mutable access to the shell's entire backend store. It has the
/// same trusted-host authority as installing backends: it does not authorize user
/// requests. User-driven settings must use `Shell::set_setting` or admitted `Cx`
/// operations. `ProtectedShell` deliberately exposes no service command method.
/// The shell forwards borrowed credentials during the call without retaining or formatting them.
/// Credential retention by the backend is that implementation's responsibility.
#[non_exhaustive]
pub enum ServiceRequest<'a> {
    /// Set UTC seconds on the clock backend.
    SetTime(u64),
    /// Request power management.
    Power(super::PowerRequest),
    /// Enable or disable Wi-Fi directly as the trusted host.
    WifiEnabled(bool),
    /// Start Wi-Fi discovery.
    WifiScan,
    /// Connect to a network.
    WifiConnect {
        /// Network name.
        ssid: &'a str,
        /// Optional network credential.
        psk: Option<&'a str>,
        /// Whether the network is hidden.
        hidden: bool,
    },
    /// Disconnect Wi-Fi.
    WifiDisconnect,
    /// Forget a saved network.
    WifiForget(&'a str),
    /// Enable or disable Bluetooth directly as the trusted host.
    BluetoothEnabled(bool),
    /// Start or stop Bluetooth discovery.
    BluetoothDiscovering(bool),
    /// Start Bluetooth pairing.
    BluetoothPair(&'a str),
    /// Answer a pairing request.
    BluetoothRespondPairing {
        /// Accept or reject the request.
        accept: bool,
        /// Optional pairing code.
        passkey: Option<u32>,
    },
    /// Connect or disconnect a Bluetooth device.
    BluetoothConnect {
        /// Device address.
        addr: &'a str,
        /// Desired connection state.
        connected: bool,
    },
    /// Remove a Bluetooth device.
    BluetoothRemove(&'a str),
    /// Set display brightness directly as the trusted host.
    DisplayBrightness(u8),
    /// Set display power.
    DisplayPower(bool),
    /// Set audio volume directly as the trusted host.
    AudioVolume(u8),
    /// Set audio mute directly as the trusted host.
    AudioMuted(bool),
    /// Play an audio cue.
    AudioCue(super::Cue),
    /// Configure an interface.
    NetworkConfigure {
        /// Interface name.
        iface: &'a str,
        /// Address configuration.
        config: super::IpConfig,
    },
    /// Set the network hostname.
    NetworkHostname(&'a str),
}

impl ServiceRequest<'_> {
    #[cfg(feature = "settings")]
    pub(crate) fn settings_gate(&self) -> Option<&'static str> {
        use crate::settings::keys;
        match self {
            Self::WifiScan => Some(keys::WIFI_SCAN),
            Self::BluetoothDiscovering(_) => Some(keys::BLUETOOTH_DISCOVER),
            Self::BluetoothConnect { .. } => Some(keys::BLUETOOTH_CONNECT),
            Self::BluetoothPair(_) => Some(keys::BLUETOOTH_PAIR),
            Self::BluetoothRespondPairing { .. } => Some(keys::BLUETOOTH_PAIR_RESPONSE),
            Self::NetworkConfigure { .. } | Self::NetworkHostname(_) => Some(keys::NETWORK_EDIT),
            _ => None,
        }
    }
}

impl super::Services {
    pub(crate) fn submit_host(
        &mut self,
        command: crate::shell::HostCommand<'_>,
    ) -> super::ServiceResult {
        self.execute(command.take())
    }

    #[cfg(feature = "settings")]
    pub(crate) fn submit_settings(
        &mut self,
        command: crate::screen::cx::SettingsCommand<'_>,
    ) -> super::ServiceResult {
        self.execute(command.take())
    }

    pub(crate) fn submit_write(
        &mut self,
        command: crate::shell::WriteCommand<'_>,
    ) -> super::ServiceResult {
        self.execute(command.take())
    }
    pub(crate) fn submit_power(
        &mut self,
        command: crate::shell::PowerCommand,
    ) -> super::ServiceResult {
        self.execute(ServiceRequest::Power(command.take()))
    }
    pub(crate) fn submit_notification(
        &mut self,
        _: crate::shell::NotificationCommand,
    ) -> super::ServiceResult {
        self.execute(ServiceRequest::AudioCue(super::Cue::Notify))
    }
    fn execute(&mut self, request: ServiceRequest<'_>) -> super::ServiceResult {
        use ServiceRequest as R;
        match request {
            R::SetTime(seconds) => self.clock.set_time(seconds),
            R::Power(request) => self.power.request(request),
            R::WifiEnabled(on) => self.wifi.set_enabled(on),
            R::WifiScan => self.wifi.scan(),
            R::WifiConnect { ssid, psk, hidden } => self.wifi.connect(ssid, psk, hidden),
            R::WifiDisconnect => self.wifi.disconnect(),
            R::WifiForget(ssid) => self.wifi.forget(ssid),
            R::BluetoothEnabled(on) => self.bluetooth.set_enabled(on),
            R::BluetoothDiscovering(on) => self.bluetooth.set_discovering(on),
            R::BluetoothPair(addr) => self.bluetooth.pair(addr),
            R::BluetoothRespondPairing { accept, passkey } => {
                self.bluetooth.respond_pairing(accept, passkey)
            }
            R::BluetoothConnect { addr, connected } => self.bluetooth.connect(addr, connected),
            R::BluetoothRemove(addr) => self.bluetooth.remove(addr),
            R::DisplayBrightness(value) => self.display.set_brightness(value),
            R::DisplayPower(on) => self.display.set_power(on),
            R::AudioVolume(value) => self.audio.set_volume(value),
            R::AudioMuted(on) => self.audio.set_muted(on),
            R::AudioCue(cue) => {
                self.audio.play_cue(cue);
                Ok(())
            }
            R::NetworkConfigure { iface, config } => self.network.configure(iface, config),
            R::NetworkHostname(name) => self.network.set_hostname(name),
        }
    }
}
