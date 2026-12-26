//! Latched alarms: raised by the host, kept until acknowledged.
//!
//! A [`Notification`](crate::notify::Notification) passes by: its banner leaves after a few
//! seconds and its row can be swiped away. An [`Alarm`] is **latched**. Once raised it stays in
//! the [`AlarmBook`] until somebody acknowledges it; nothing times it out, and nothing but an
//! acknowledgement takes it out.
//!
//! The book is plain data. The host raises alarms through
//! [`ShellHandle::raise_alarm`](crate::ShellHandle::raise_alarm); the shell's alarm band shows the
//! one to deal with next, and an acknowledgement goes out as
//! [`ShellEvent::AlarmAcknowledged`](crate::ShellEvent::AlarmAcknowledged). Whether the session
//! may acknowledge is decided by the shell at the moment of the acknowledgement, against the
//! gate in `[rail_alarm] ack_gate` — never here, and never from a decision made earlier.
//!
//! # Bounded
//!
//! The book holds at most its capacity. An alarm raised into a full book is refused, counted
//! in [`AlarmBook::refused`] and reported by the shell: an unacknowledged alarm is never
//! evicted to make room for another.

use crate::runtime::take_at;
use crate::time::WallTime;

/// An alarm's identity, chosen by the host and stable for as long as the condition lasts.
///
/// Raising the same id again while it is unacknowledged updates that alarm in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AlarmId(pub u64);

/// How severe an alarm is. The order is the order of severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum AlarmSeverity {
    /// Needs attention; the machine carries on.
    Warning,
    /// Needs action now.
    Critical,
}

/// One alarm.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Alarm {
    /// Its identity.
    pub id: AlarmId,
    /// How severe it is.
    pub severity: AlarmSeverity,
    /// What it says, as it is shown. Looked up in the string table like any label.
    pub text: String,
    /// When it was raised. `None` is filled in with the shell's clock when the shell takes it.
    pub raised: Option<WallTime>,
}

impl Alarm {
    /// A warning.
    #[must_use]
    pub fn warning(id: u64, text: impl Into<String>) -> Self {
        Self::new(id, AlarmSeverity::Warning, text)
    }

    /// A critical alarm.
    #[must_use]
    pub fn critical(id: u64, text: impl Into<String>) -> Self {
        Self::new(id, AlarmSeverity::Critical, text)
    }

    /// An alarm of the given severity.
    #[must_use]
    pub fn new(id: u64, severity: AlarmSeverity, text: impl Into<String>) -> Self {
        Self {
            id: AlarmId(id),
            severity,
            text: text.into(),
            raised: None,
        }
    }

    /// State when it was raised, where the host knows better than the shell's clock.
    #[must_use]
    pub fn raised_at(mut self, at: WallTime) -> Self {
        self.raised = Some(at);
        self
    }
}

/// Which unacknowledged alarm the band shows first (`[rail_alarm] band_order`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum AlarmOrder {
    /// The one raised last.
    #[default]
    Recent,
    /// The most severe; among equals, the one raised last.
    Severity,
}

/// What raising an alarm did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Raised {
    /// A new alarm went in.
    New,
    /// An unacknowledged alarm with the same id was updated; `escalated` where it became more
    /// severe.
    Updated {
        /// Whether its severity rose.
        escalated: bool,
    },
    /// The book is full.
    Refused,
}

/// The default capacity of an [`AlarmBook`].
pub const DEFAULT_ALARM_CAPACITY: usize = 64;

/// The unacknowledged alarms, in the order they were raised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmBook {
    /// Oldest first.
    latched: Vec<Alarm>,
    capacity: usize,
    refused: u64,
}

impl Default for AlarmBook {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_ALARM_CAPACITY)
    }
}

impl AlarmBook {
    /// An empty book holding at most `capacity` alarms (at least one).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            latched: Vec::new(),
            capacity: capacity.max(1),
            refused: 0,
        }
    }

    /// How many alarms are unacknowledged.
    #[must_use]
    pub fn len(&self) -> usize {
        self.latched.len()
    }

    /// Whether nothing is unacknowledged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.latched.is_empty()
    }

    /// How many alarms were refused because the book was full, since it was made.
    #[must_use]
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The unacknowledged alarms, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Alarm> {
        self.latched.iter()
    }

    /// The unacknowledged alarm with this id.
    #[must_use]
    pub fn get(&self, id: AlarmId) -> Option<&Alarm> {
        self.latched.iter().find(|alarm| alarm.id == id)
    }

    /// The severity of the most severe unacknowledged alarm.
    #[must_use]
    pub fn most_severe(&self) -> Option<AlarmSeverity> {
        self.latched.iter().map(|alarm| alarm.severity).max()
    }

    /// The alarm to deal with next under `order`.
    #[must_use]
    pub fn front(&self, order: AlarmOrder) -> Option<&Alarm> {
        match order {
            AlarmOrder::Recent => self.latched.last(),
            // `max_by_key` returns the last of equals: the one raised last.
            AlarmOrder::Severity => self.latched.iter().max_by_key(|alarm| alarm.severity),
        }
    }

    /// Latch `alarm`. The same id, still unacknowledged, is updated where it stands.
    pub(crate) fn raise(&mut self, alarm: Alarm) -> Raised {
        if let Some(held) = self.latched.iter_mut().find(|held| held.id == alarm.id) {
            let escalated = alarm.severity > held.severity;
            held.severity = alarm.severity;
            held.text = alarm.text;
            if alarm.raised.is_some() {
                held.raised = alarm.raised;
            }
            return Raised::Updated { escalated };
        }
        if self.latched.len() >= self.capacity {
            self.refused = self.refused.saturating_add(1);
            return Raised::Refused;
        }
        self.latched.push(alarm);
        Raised::New
    }

    /// Take the alarm out. `None` where no such alarm is latched — acknowledged already, or never
    /// raised.
    pub(crate) fn take(&mut self, id: AlarmId) -> Option<Alarm> {
        let at = self.latched.iter().position(|alarm| alarm.id == id)?;
        take_at(&mut self.latched, at)
    }
}

/// How the machine-status strip reads when no alarm is latched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum StatusTone {
    /// Nothing to remark on.
    #[default]
    Neutral,
    /// Running as it should.
    Good,
    /// Running, with something to watch.
    Caution,
    /// Stopped or faulted.
    Stopped,
}

/// The one-line machine status the band shows while no alarm is latched. Supplied by the host
/// through [`ShellHandle::set_machine_status`](crate::ShellHandle::set_machine_status).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct MachineStatus {
    /// The state, in a word or two: `RUNNING`.
    pub state: String,
    /// What goes with it on the same line: `Batch 0412 · 62%`.
    pub detail: String,
    /// How it reads.
    pub tone: StatusTone,
}

impl MachineStatus {
    /// A status line.
    #[must_use]
    pub fn new(state: impl Into<String>, detail: impl Into<String>, tone: StatusTone) -> Self {
        Self {
            state: state.into(),
            detail: detail.into(),
            tone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Alarm, AlarmBook, AlarmId, AlarmOrder, AlarmSeverity, Raised};

    #[test]
    fn an_alarm_stays_until_it_is_taken() {
        let mut book = AlarmBook::default();
        assert_eq!(
            book.raise(Alarm::warning(1, "Hopper level low")),
            Raised::New
        );
        assert_eq!(book.len(), 1);
        // Nothing but `take` removes it: raising others does not.
        assert_eq!(
            book.raise(Alarm::critical(2, "Oven over temp")),
            Raised::New
        );
        assert_eq!(book.len(), 2);
        assert_eq!(book.take(AlarmId(1)).map(|a| a.id), Some(AlarmId(1)));
        assert_eq!(book.len(), 1);
        // Taken once only.
        assert!(book.take(AlarmId(1)).is_none());
    }

    #[test]
    fn the_same_id_updates_in_place_and_reports_an_escalation() {
        let mut book = AlarmBook::default();
        let _ = book.raise(Alarm::warning(7, "Temp high"));
        let _ = book.raise(Alarm::warning(8, "Door open"));
        assert_eq!(
            book.raise(Alarm::critical(7, "Temp very high")),
            Raised::Updated { escalated: true }
        );
        assert_eq!(book.len(), 2);
        // It kept its place: 8 is still the one raised last.
        assert_eq!(
            book.front(AlarmOrder::Recent).map(|a| a.id),
            Some(AlarmId(8))
        );
        assert_eq!(
            book.raise(Alarm::warning(7, "Temp high")),
            Raised::Updated { escalated: false }
        );
    }

    #[test]
    fn the_front_follows_the_order_asked_for() {
        let mut book = AlarmBook::default();
        let _ = book.raise(Alarm::critical(1, "a"));
        let _ = book.raise(Alarm::warning(2, "b"));
        let _ = book.raise(Alarm::critical(3, "c"));
        let _ = book.raise(Alarm::warning(4, "d"));
        assert_eq!(
            book.front(AlarmOrder::Recent).map(|a| a.id),
            Some(AlarmId(4))
        );
        assert_eq!(
            book.front(AlarmOrder::Severity).map(|a| a.id),
            Some(AlarmId(3))
        );
        assert_eq!(book.most_severe(), Some(AlarmSeverity::Critical));
    }

    #[test]
    fn a_full_book_refuses_and_evicts_nothing() {
        let mut book = AlarmBook::with_capacity(2);
        let _ = book.raise(Alarm::warning(1, "a"));
        let _ = book.raise(Alarm::warning(2, "b"));
        assert_eq!(book.raise(Alarm::critical(3, "c")), Raised::Refused);
        assert_eq!(book.refused(), 1);
        assert_eq!(book.iter().map(|a| a.id.0).collect::<Vec<_>>(), vec![1, 2]);
        // An update of a latched alarm still goes in.
        assert_eq!(
            book.raise(Alarm::critical(2, "b!")),
            Raised::Updated { escalated: true }
        );
    }
}
