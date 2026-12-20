//! Atomic publication. Mutable session fields use sequentially consistent atomic accesses.

use super::session_rules::{self, Observation};
#[cfg(fairing_loom)]
use loom::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(not(fairing_loom))]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

struct GrantCell {
    base: AtomicU64,
    temporary: AtomicU64,
}

pub(crate) struct Shared {
    revision: AtomicU64,
    revoked: AtomicBool,
    until: AtomicU64,
    grants: Vec<GrantCell>,
}

// Neither stage can be cloned. The only path to commit consumes a stage that
// has already stored the complete payload under an odd revision.
struct WritingPublication<'a> {
    shared: &'a Shared,
    commit_revision: u64,
    grants: &'a [(u64, u64)],
}

struct WrittenPublication<'a> {
    shared: &'a Shared,
    commit_revision: u64,
}

impl<'a> WritingPublication<'a> {
    fn begin(shared: &'a Shared, now: u64, grants: &'a [(u64, u64)]) -> Option<Self> {
        if grants.len() != shared.grants.len() {
            return None;
        }
        let before = shared.revision.load(Ordering::SeqCst);
        let state = session_rules::ControlState {
            revision: before,
            revoked: shared.revoked.load(Ordering::SeqCst),
        };
        let Some(revision) =
            session_rules::prepare_publication(state, now, shared.until.load(Ordering::SeqCst))
        else {
            shared.revoke();
            return None;
        };
        shared.revision.store(revision.writing, Ordering::SeqCst);
        Some(Self {
            shared,
            commit_revision: revision.committed,
            grants,
        })
    }

    fn write(self, until: u64) -> WrittenPublication<'a> {
        self.shared.until.store(until, Ordering::SeqCst);
        for (cell, &(base, temporary)) in self.shared.grants.iter().zip(self.grants) {
            cell.base.store(base, Ordering::SeqCst);
            cell.temporary.store(temporary, Ordering::SeqCst);
        }
        WrittenPublication {
            shared: self.shared,
            commit_revision: self.commit_revision,
        }
    }
}

impl WrittenPublication<'_> {
    fn commit(self) {
        self.shared
            .revision
            .store(self.commit_revision, Ordering::SeqCst);
    }
}

impl Shared {
    pub(crate) fn new(until: u64, grants: &[(u64, u64)]) -> Self {
        Self {
            revision: AtomicU64::new(0),
            revoked: AtomicBool::new(false),
            until: AtomicU64::new(until),
            grants: grants
                .iter()
                .map(|&(base, temporary)| GrantCell {
                    base: AtomicU64::new(base),
                    temporary: AtomicU64::new(temporary),
                })
                .collect(),
        }
    }

    /// A controller is the sole writer; neither this method nor its state is public API.
    pub(crate) fn publish(&self, now: u64, until: u64, grants: &[(u64, u64)]) -> bool {
        let Some(publication) = WritingPublication::begin(self, now, grants) else {
            return false;
        };
        publication.write(until).commit();
        true
    }

    pub(crate) fn revoke(&self) {
        let state = session_rules::ControlState {
            revision: self.revision.load(Ordering::SeqCst),
            revoked: self.revoked.load(Ordering::SeqCst),
        };
        let next = session_rules::transition(state, session_rules::ControlEvent::Revoke);
        self.revoked.store(next.revoked, Ordering::SeqCst);
    }

    pub(crate) fn observe(&self, now: u64) -> Observation {
        let before = self.revision.load(Ordering::SeqCst);
        let until = self.until.load(Ordering::SeqCst);
        let revoked = self.revoked.load(Ordering::SeqCst);
        let after = self.revision.load(Ordering::SeqCst);
        session_rules::observe(revoked, before, after, now, until)
    }

    pub(crate) fn allows(&self, index: usize, now: u64, expected: u64) -> bool {
        let before = self.revision.load(Ordering::SeqCst);
        let Some(cell) = self.grants.get(index) else {
            return false;
        };
        let base = cell.base.load(Ordering::SeqCst);
        let temporary = cell.temporary.load(Ordering::SeqCst);
        let until = self.until.load(Ordering::SeqCst);
        let revoked = self.revoked.load(Ordering::SeqCst);
        let after = self.revision.load(Ordering::SeqCst);
        let live = before == expected
            && matches!(
                session_rules::observe(revoked, before, after, now, until),
                Observation::Active(_)
            );
        session_rules::permission_allows(live, now, base, temporary)
    }

    pub(crate) fn next_deadline(&self, now: u64) -> Option<u64> {
        let before = self.revision.load(Ordering::SeqCst);
        let until = self.until.load(Ordering::SeqCst);
        let mut next = (until > now && until != u64::MAX).then_some(until);
        for cell in &self.grants {
            for at in [
                cell.base.load(Ordering::SeqCst),
                cell.temporary.load(Ordering::SeqCst),
            ] {
                if at > now && at != u64::MAX {
                    next = Some(next.map_or(at, |old| old.min(at)));
                }
            }
        }
        let after = self.revision.load(Ordering::SeqCst);
        if self.revoked.load(Ordering::SeqCst) || before != after || !before.is_multiple_of(2) {
            Some(now)
        } else {
            next
        }
    }
}

#[cfg(all(test, not(fairing_loom)))]
mod tests {
    use super::*;

    /// A committed revision is even and advances by two. An odd revision is a write
    /// in progress and has no successor. The last even revision has none either, so a
    /// revision is never reused by wrapping.
    #[test]
    fn revisions_never_repeat_and_end_before_they_wrap() {
        assert_eq!(session_rules::next_revision(0), Some(2));
        assert_eq!(
            session_rules::next_revision(u64::MAX - 3),
            Some(u64::MAX - 1)
        );
        assert_eq!(
            session_rules::next_revision(1),
            None,
            "a write in progress advanced"
        );
        assert_eq!(
            session_rules::next_revision(u64::MAX - 2),
            None,
            "a write in progress advanced"
        );
        assert_eq!(
            session_rules::next_revision(u64::MAX - 1),
            None,
            "the last revision advanced"
        );
        assert_eq!(
            session_rules::next_identity(u64::MAX),
            None,
            "the identity space wrapped"
        );
        let last = session_rules::ControlState {
            revision: u64::MAX - 1,
            revoked: false,
        };
        assert_eq!(
            session_rules::transition(
                last,
                session_rules::ControlEvent::Publish { now: 0, until: 1 }
            ),
            session_rules::ControlState {
                revision: u64::MAX - 1,
                revoked: true,
            },
            "an exhausted session was not revoked"
        );
    }

    /// The next deadline is the earliest future session or grant expiry, so the host
    /// is woken when a permission lapses. A deadline already passed, or none at all,
    /// asks for nothing; a revoked or half-written session asks for an update now.
    #[test]
    fn the_next_deadline_is_the_earliest_future_expiry() {
        const NEVER: u64 = u64::MAX;
        assert_eq!(Shared::new(100, &[(50, 0)]).next_deadline(10), Some(50));
        assert_eq!(Shared::new(100, &[(NEVER, 70)]).next_deadline(10), Some(70));
        assert_eq!(Shared::new(100, &[(NEVER, 0)]).next_deadline(10), Some(100));
        assert_eq!(Shared::new(NEVER, &[(NEVER, 0)]).next_deadline(10), None);
        assert_eq!(Shared::new(NEVER, &[(5, 0)]).next_deadline(10), None);
        assert_eq!(Shared::new(10, &[(NEVER, 0)]).next_deadline(10), None);
        assert_eq!(Shared::new(NEVER, &[(10, 0)]).next_deadline(10), None);
        let revoked = Shared::new(NEVER, &[(NEVER, 0)]);
        revoked.revoke();
        assert_eq!(revoked.next_deadline(10), Some(10));
        let shared = Shared::new(NEVER, &[(NEVER, 0)]);
        let writing = WritingPublication::begin(&shared, 1, &[(NEVER, 0)]);
        assert!(writing.is_some());
        assert_eq!(
            shared.next_deadline(10),
            Some(10),
            "a write in progress hid its deadline"
        );
    }

    #[test]
    fn a_written_payload_is_hidden_until_its_stage_commits() -> Result<(), &'static str> {
        let shared = Shared::new(100, &[(100, 0)]);
        let writing =
            WritingPublication::begin(&shared, 1, &[(0, 100)]).ok_or("publication must begin")?;
        assert_eq!(shared.observe(1), Observation::Busy);
        assert!(!shared.allows(0, 1, 0));

        let written = writing.write(50);
        assert_eq!(shared.observe(1), Observation::Busy);
        assert!(!shared.allows(0, 1, 2));

        written.commit();
        assert_eq!(shared.observe(1), Observation::Active(2));
        assert!(shared.allows(0, 1, 2));
        assert_eq!(shared.observe(50), Observation::Expired);
        Ok(())
    }
}
