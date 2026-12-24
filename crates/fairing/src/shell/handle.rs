//! `ShellHandle` — the handle for sending the shell commands from any thread.
//!
//! A bounded sender plus a [`Waker`]. Both transport endpoints expose only immediate
//! send/receive operations. Queue capacity and per-update processing are builder choices.

use crate::access::{Gate, Subject};
use crate::desktop::Badge;
use crate::inbox::{
    BoundedInbox, BoundedSender, Inbox, QueueCapacityError, QueueErrorKind, QueueStats,
    TryBuildSendError, TrySendError,
};
use crate::notify::{Notification, NotificationId, Toast, ToastInput};
use crate::screen::LaunchAction;
use crate::services::Waker;
use crate::settings::{SettingKey, SettingValue};
use crate::theme::MotionTokens;
use crate::workspace::InstanceId;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

/// A shell command. All of them are `Send`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "bounded transport stores payloads inline to avoid infallible Box allocation on send"
)]
pub enum Command {
    /// Launch (the gate is checked by `Shell::launch`).
    Launch(LaunchAction),
    /// Close an instance.
    CloseScreen(InstanceId),
    /// Back.
    Back,
    /// Home.
    Home,
    /// Trusted legacy subject replacement; token mode detaches authority instead.
    SetSubject(Subject),
    /// Log out as [`LaunchAction::Logout`]: token mode detaches local authority; legacy
    /// prompt mode resets to the starting subject. Dispatch also emits the host request.
    Logout,
    /// Latch an alarm on the alarm band (the rail-and-alarm-band structure).
    RaiseAlarm(Box<crate::alarm::Alarm>),
    /// Acknowledge an alarm. The shell checks `[rail_alarm] ack_gate` when it handles this.
    AcknowledgeAlarm(crate::alarm::AlarmId),
    /// The alarm band's status line while nothing is unacknowledged.
    SetMachineStatus(Box<crate::alarm::MachineStatus>),
    /// An icon badge.
    SetBadge {
        /// The declaration id.
        id: String,
        /// `None` clears it.
        badge: Option<Badge>,
    },
    /// Write a setting (the shell checks the key's gate), as
    /// [`Shell::set_setting`](crate::Shell::set_setting) does: the in-memory view, the backend of a
    /// built-in key, and `ShellEvent::SettingChanged` for the integrator to store.
    SetSetting {
        /// The key.
        key: SettingKey,
        /// The value.
        value: SettingValue,
    },
    /// Request an unlock: `AccessEvent::UnlockRequested`, and the shell's prompt
    /// where it draws one.
    RequestUnlock {
        /// The gate.
        gate: Gate,
        /// What to run once authenticated.
        then: Option<LaunchAction>,
    },
    /// A notification (M2). The same id updates.
    Notify(Notification),
    /// A toast (M2).
    Toast(Toast),
    /// Dismiss a notification (M2). Persistent ones are ignored.
    DismissNotification(NotificationId),
    /// Toggle the shade (M2). Opening goes through the gate as `Launch(OpenOverlay)`.
    ToggleOverlay,
    /// Replace the motion tokens (M2, tuning from `examples/motion_lab.rs`). From the next frame.
    SetMotion(MotionTokens),
}

/// A `Clone + Send` handle.
#[derive(Debug, Clone)]
pub struct ShellHandle {
    tx: BoundedSender<Command>,
    waker: Waker,
    display_omissions: Arc<AtomicU8>,
}

impl ShellHandle {
    /// Make a channel pair and return the handle and the receiving end. Called by `Shell::new`.
    ///
    /// The receiving end is an [`Inbox`](crate::inbox::Inbox) rather than a bare
    /// `std::sync::mpsc::Receiver`: the UI thread drains it every frame and must never wait on it.
    pub(crate) fn pair(
        waker: Waker,
        capacity: usize,
    ) -> Result<(Self, BoundedInbox<Command>), QueueCapacityError> {
        let (tx, rx) = Inbox::bounded(capacity)?;
        Ok((
            Self {
                tx,
                waker,
                display_omissions: Arc::new(AtomicU8::new(0)),
            },
            rx,
        ))
    }

    /// Send a command and wake the UI. `false` if full or the shell is gone.
    /// Use `try_send` to distinguish rejection and recover the command.
    #[must_use]
    pub fn send(&self, command: Command) -> bool {
        self.try_send(command).is_ok()
    }

    /// Send without waiting or evicting another command.
    ///
    /// # Errors
    /// Full or disconnected; the error owns the original command.
    #[allow(
        clippy::result_large_err,
        reason = "return rejected ownership inline; boxing an allocation failure would allocate again"
    )]
    pub fn try_send(&self, command: Command) -> Result<(), TrySendError<Command>> {
        let result = self.tx.try_send(command);
        if result.is_ok() {
            self.waker.wake();
        }
        result
    }

    /// Reserve capacity before constructing a command's variable-sized payload.
    ///
    /// # Errors
    /// Full or disconnected. See `BoundedSender::try_send_with` for concurrent close semantics.
    pub fn try_send_with(
        &self,
        make: fairing_widgets::kernel::Callback<impl FnOnce(()) -> Command>,
    ) -> Result<(), QueueErrorKind> {
        let result = self.tx.try_send_with(make);
        if result.is_ok() {
            self.waker.wake();
        }
        result
    }

    /// Reserve a command slot before a fallible payload factory runs.
    /// A failed factory releases its reservation without logging or waking the UI.
    ///
    /// # Errors
    /// Queue full/closed or the factory's own error. A failed initial reservation skips
    /// the factory; a previously reserved factory may still run after receiver close.
    pub fn try_send_fallible_with<E>(
        &self,
        make: fairing_widgets::kernel::Callback<impl FnOnce(()) -> Result<Command, E>>,
    ) -> Result<(), TryBuildSendError<E>> {
        let result = self.tx.try_send_fallible_with(make);
        if result.is_ok() {
            self.waker.wake();
        }
        result
    }

    /// Send text using fallible bounded construction, without a per-message Box.
    /// A full command queue skips text allocation. Admission is not display completion.
    ///
    /// # Errors
    /// Queue full/closed, oversized text, or failed String allocation.
    pub fn try_toast(
        &self,
        text: &str,
    ) -> Result<(), TryBuildSendError<crate::notify::AdmissionError>> {
        let result = self
            .tx
            .try_send_fallible_with(crate::once(|()| Toast::try_new(text).map(Command::Toast)));
        if result.is_ok() {
            self.waker.wake();
        } else {
            let bits = if matches!(
                result,
                Err(TryBuildSendError::Build(
                    crate::notify::AdmissionError::AllocationFailed
                ))
            ) {
                3
            } else {
                1
            };
            self.display_omissions.fetch_or(bits, Ordering::Relaxed);
        }
        result
    }

    pub(super) fn display_status(&self, acknowledge: bool) -> crate::memory::DisplayStatus {
        let bits = if acknowledge {
            self.display_omissions.swap(0, Ordering::Relaxed)
        } else {
            self.display_omissions.load(Ordering::Relaxed)
        };
        crate::memory::DisplayStatus {
            discarded: usize::from(bits & 1),
            allocation_failed: bits & 2 != 0,
        }
    }

    /// Queue capacity, outstanding reservations, high-water mark and full rejections.
    #[must_use]
    pub fn queue_stats(&self) -> QueueStats {
        self.tx.stats()
    }

    fn post(&self, command: Command) {
        // Rejection must not call an application logger that may allocate under pressure.
        // Try APIs and queue_stats expose refusal to hosts that need diagnostics/retry.
        let _ = self.try_send(command);
    }

    fn post_with(&self, make: fairing_widgets::kernel::Callback<impl FnOnce(()) -> Command>) {
        let _ = self.try_send_with(make);
    }

    /// Launch (the shell checks the gate).
    pub fn launch(&self, action: LaunchAction) {
        self.post(Command::Launch(action));
    }

    /// Close an instance.
    pub fn close_screen(&self, id: InstanceId) {
        self.post(Command::CloseScreen(id));
    }

    /// Back.
    pub fn back(&self) {
        self.post(Command::Back);
    }

    /// Home.
    pub fn home(&self) {
        self.post(Command::Home);
    }

    /// Replace the subject.
    pub fn set_subject(&self, subject: Subject) {
        self.post(Command::SetSubject(subject));
    }

    /// Log out — [`LaunchAction::Logout`] from any thread.
    pub fn logout(&self) {
        self.post(Command::Logout);
    }

    /// A badge.
    pub fn set_badge(&self, id: impl Into<String>, badge: Option<Badge>) {
        self.post_with(crate::once(|()| Command::SetBadge {
            id: id.into(),
            badge,
        }));
    }

    /// Write a setting. The shell checks the gate (`Shell::launch(LaunchAction::Set)`).
    pub fn set_setting(&self, key: impl Into<SettingKey>, value: SettingValue) {
        self.post_with(crate::once(|()| Command::SetSetting {
            key: key.into(),
            value,
        }));
    }

    /// Request an unlock: [`AccessEvent::UnlockRequested`](crate::access::AccessEvent::UnlockRequested)
    /// goes out, and in `prompt` mode with an authenticator the shell's prompt opens; a grant runs
    /// `then` through the gate.
    pub fn request_unlock(&self, gate: impl Into<Gate>, then: Option<LaunchAction>) {
        self.post_with(crate::once(|()| Command::RequestUnlock {
            gate: gate.into(),
            then,
        }));
    }

    /// Queue a notification from any thread. Retention and heads-up display follow shell policy.
    pub fn notify(&self, notification: Notification) {
        self.post_with(crate::once(|()| Command::Notify(notification)));
    }

    /// A toast, from any thread. Either `"text"` or a [`Toast`].
    pub fn toast<'a>(&self, toast: impl Into<ToastInput<'a>>) {
        match toast.into() {
            ToastInput::Text(text) => {
                // Reporting through a user logger could allocate after an OOM rejection.
                // Call try_toast when the producer needs the admission error.
                let _ = self.try_toast(text);
            }
            ToastInput::Value(toast) => {
                if self.try_send(Command::Toast(toast)).is_err() {
                    self.display_omissions.fetch_or(1, Ordering::Relaxed);
                }
            }
        }
    }

    /// Latch an alarm on the alarm band. It stays there until it is acknowledged; raising an id
    /// that is already latched updates its text and severity in place.
    ///
    /// Only the rail-and-alarm-band structure (`[shell] structure = "rail_alarm"`) has a band:
    /// in the default structure the alarm is dropped with a warning.
    pub fn raise_alarm(&self, alarm: crate::alarm::Alarm) {
        self.post_with(crate::once(|()| Command::RaiseAlarm(Box::new(alarm))));
    }

    /// Ask for an alarm to be acknowledged, as the band's button does.
    ///
    /// The shell decides it when it handles the command: `[rail_alarm] ack_gate` is checked
    /// against the session as it is **then**. A session that does not pass leaves the alarm
    /// latched and gets [`ShellEvent::AlarmAckDenied`](crate::ShellEvent::AlarmAckDenied);
    /// one that passes gets [`ShellEvent::AlarmAcknowledged`](crate::ShellEvent::AlarmAcknowledged).
    pub fn acknowledge_alarm(&self, id: crate::alarm::AlarmId) {
        self.post(Command::AcknowledgeAlarm(id));
    }

    /// Set the one-line machine status the alarm band shows while nothing is unacknowledged.
    pub fn set_machine_status(&self, status: crate::alarm::MachineStatus) {
        self.post_with(crate::once(|()| {
            Command::SetMachineStatus(Box::new(status))
        }));
    }

    /// Dismiss a notification.
    pub fn dismiss_notification(&self, id: NotificationId) {
        self.post(Command::DismissNotification(id));
    }

    /// Toggle the shade (opening goes through the `overlay.open` gate).
    pub fn toggle_overlay(&self) {
        self.post(Command::ToggleOverlay);
    }

    /// Replace the motion tokens (the tuning tool). Animations in flight are left alone.
    pub fn set_motion(&self, tokens: MotionTokens) {
        self.post_with(crate::once(|()| Command::SetMotion(tokens)));
    }

    /// The wake handle (hand it to backend and scenario threads).
    #[must_use]
    pub fn waker(&self) -> &Waker {
        &self.waker
    }
}

#[cfg(test)]
mod tests {
    use super::ShellHandle;

    fn assert_send<T: Send>() {}

    #[test]
    fn handle_is_send_and_clone() {
        assert_send::<ShellHandle>();
    }
}
