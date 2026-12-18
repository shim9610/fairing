//! Backend writes that follow a setting change.
//!
//! [`WriteCommand`] has no constructor outside this module. Each one is built
//! here from the setting key it was checked for, after the live session has
//! been read again, so the gate that was checked and the backend call that
//! runs cannot differ, and an accepted change that waits behind an
//! unacknowledged command is checked again when it is finally sent.

use crate::access::{operation_admission::OperationAdmission, Access};
use crate::services::ServiceRequest;
use crate::settings::keys;

#[derive(Clone)]
enum Source {
    /// The integrator handing stored values back at start. No gate applies.
    Restore,
    /// A person at the panel.
    User {
        /// The authority observed when the change was accepted. Token mode requires it.
        admission: Option<OperationAdmission>,
        /// The write is a radio switched by `radio.airplane`.
        airplane: bool,
    },
}

/// Where a setting write came from, kept with a target that is still waiting.
#[derive(Clone)]
pub(crate) struct WriteOrigin(Source);

impl WriteOrigin {
    /// Stored values restored by the integrator. Only `Shell::restore_settings` may call this.
    pub(crate) fn restore() -> Self {
        Self(Source::Restore)
    }

    /// A change requested through the panel or a callback.
    pub(crate) fn user(admission: Option<OperationAdmission>, airplane: bool) -> Self {
        Self(Source::User {
            admission,
            airplane,
        })
    }

    /// Whether the live session still allows a write of `key` from this origin.
    ///
    /// A user write needs the key's gate now, the airplane gate when it is a
    /// radio switched by airplane mode, and in token mode a retained admission
    /// that is still current. Without session tokens there is nothing retained
    /// to compare, and the live gate decides.
    pub(crate) fn admits(&self, access: &Access, key: &str) -> bool {
        match &self.0 {
            Source::Restore => true,
            Source::User {
                admission,
                airplane,
            } => {
                access.allows_name(key)
                    && (!*airplane || access.allows_name(keys::RADIO_AIRPLANE))
                    && match admission {
                        Some(admission) => access.still_allows_operation(admission),
                        None => !access.uses_session_tokens(),
                    }
            }
        }
    }
}

/// One admitted backend write. Not `Clone`: it is sent at most once.
pub(crate) struct WriteCommand(ServiceRequest<'static>);

impl WriteCommand {
    /// The on/off write of a built-in key, if the origin is admitted now.
    pub(crate) fn switch(
        access: &Access,
        key: &str,
        on: bool,
        origin: &WriteOrigin,
    ) -> Option<Self> {
        let request = match key {
            keys::WIFI_ENABLED => ServiceRequest::WifiEnabled(on),
            keys::BLUETOOTH_ENABLED => ServiceRequest::BluetoothEnabled(on),
            keys::AUDIO_MUTED => ServiceRequest::AudioMuted(on),
            _ => return None,
        };
        origin.admits(access, key).then_some(Self(request))
    }

    /// The 0–100 write of a built-in key, if the origin is admitted now.
    pub(crate) fn percent(
        access: &Access,
        key: &str,
        value: u8,
        origin: &WriteOrigin,
    ) -> Option<Self> {
        let request = match key {
            keys::DISPLAY_BRIGHTNESS => ServiceRequest::DisplayBrightness(value),
            keys::AUDIO_VOLUME => ServiceRequest::AudioVolume(value),
            _ => return None,
        };
        origin.admits(access, key).then_some(Self(request))
    }

    /// Consume the command at the backend dispatch.
    pub(crate) fn take(self) -> ServiceRequest<'static> {
        self.0
    }
}
