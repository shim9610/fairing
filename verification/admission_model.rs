//! Bounded model of the queued admission recheck. The marked slot is replaced by the
//! production `OperationAdmission::still_allows` verbatim. The session token is
//! a sequence of arbitrary observations, so the session may change between any
//! two reads.
#![allow(dead_code)]
use std::cell::Cell;

type SessionId = u8;
type Instant = ();
type Subject = ();
const READS: usize = 6;
const GATES: usize = 2;

#[derive(Clone, Copy)]
struct Snapshot { revision: u64, grants: u8 }
impl Snapshot {
    fn revision(&self) -> u64 { self.revision }
    fn allows_name(&self, name: u8) -> bool { self.grants & (1 << name) != 0 }
}
struct SessionToken {
    id: SessionId,
    reads: Cell<usize>,
    live: [bool; READS],
    seen: [Snapshot; READS],
}
impl SessionToken {
    fn id(&self) -> SessionId { self.id }
    fn snapshot_at(&self, _: Instant) -> Result<Snapshot, ()> {
        let index = self.reads.get();
        assert!(index < READS, "read budget");
        self.reads.set(index + 1);
        if self.live[index] { Ok(self.seen[index]) } else { Err(()) }
    }
}
#[derive(Clone, Copy)]
struct Gate(u8);
impl Gate { fn as_str(&self) -> u8 { self.0 } }
fn token_permission(token: Option<&SessionToken>, now: Instant, name: u8) -> bool {
    token
        .and_then(|token| token.snapshot_at(now).ok())
        .is_some_and(|snapshot| snapshot.allows_name(name))
}
trait AccessPolicy { fn allows(&self, subject: &Subject, gate: &Gate) -> bool; }
struct Host<'a> { verdict: u8, asked: Cell<u8>, token: &'a SessionToken, stale: Cell<bool>, stamp: (SessionId, u64) }
impl AccessPolicy for Host<'_> {
    fn allows(&self, _: &Subject, gate: &Gate) -> bool {
        // The host is asked only after the first read found the stamped session.
        let first = self.token.reads.get() > 0 && self.token.live[0]
            && self.token.seen[0].revision == self.stamp.1 && self.token.id == self.stamp.0;
        if !first { self.stale.set(true); }
        self.asked.set(self.asked.get() | (1 << gate.0));
        self.verdict & (1 << gate.0) != 0
    }
}
struct Gates { items: [Gate; GATES], len: usize }
impl Gates { fn iter(&self) -> std::slice::Iter<'_, Gate> { self.items[..self.len].iter() } }
mod admission {
    use super::*;
    pub(super) struct OperationAdmission { pub(super) stamp: (SessionId, u64), pub(super) gates: Gates }
    impl OperationAdmission {
        @OP@
    }
}
use admission::OperationAdmission;

#[kani::proof]
#[kani::unwind(8)]
fn recheck_binds_the_stamp_and_every_gate() {
    let mut token = SessionToken {
        id: kani::any(), reads: Cell::new(0), live: kani::any(),
        seen: [Snapshot { revision: 0, grants: 0 }; READS],
    };
    for index in 0..READS {
        token.seen[index] = Snapshot { revision: kani::any(), grants: kani::any() };
    }
    let len: usize = kani::any();
    kani::assume(len <= GATES);
    let items = [Gate(kani::any()), Gate(kani::any())];
    kani::assume(items[0].0 < 8 && items[1].0 < 8);
    let admission = OperationAdmission { stamp: (kani::any(), kani::any()), gates: Gates { items, len } };
    let host = Host { verdict: kani::any(), asked: Cell::new(0), token: &token, stale: Cell::new(false), stamp: admission.stamp };
    let with_policy: bool = kani::any();
    let present: bool = kani::any();
    let policy: Option<&dyn AccessPolicy> = if with_policy { Some(&host) } else { None };
    let allowed = admission.still_allows(if present { Some(&token) } else { None }, (), policy, &());
    assert!(!host.stale.get(), "host policy asked for a session that was not current");
    if !present {
        assert!(!allowed && token.reads.get() == 0 && host.asked.get() == 0, "admitted without a token");
        return;
    }
    if allowed {
        let reads = token.reads.get();
        assert!(token.id == admission.stamp.0, "admitted another session");
        // First read, one read per gate, last read.
        assert!(reads == len + 2, "admission skipped a read");
        assert!(token.live[0] && token.seen[0].revision == admission.stamp.1, "admitted without a first currency read");
        assert!(token.live[reads - 1] && token.seen[reads - 1].revision == admission.stamp.1,
            "admitted without a final currency read");
        for index in 0..len {
            let gate = items[index];
            assert!(token.live[index + 1] && token.seen[index + 1].allows_name(gate.0), "admitted a gate the token denies");
            assert!(!with_policy || host.verdict & (1 << gate.0) != 0, "admitted a gate the host policy denies");
        }
    }
}
