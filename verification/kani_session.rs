#[path = "../crates/fairing/src/access/session_rules.rs"]
mod session_rules;
use session_rules::{ControlEvent, ControlState, Observation};

#[kani::proof]
fn session_identities_never_wrap_or_repeat() {
    let id: u64 = kani::any();
    match session_rules::next_identity(id) {
        Some(next) => {
            assert!(next > id);
            assert_eq!(next, id + 1);
        }
        None => assert_eq!(id, u64::MAX),
    }
}

#[kani::proof]
fn publication_revisions_are_even_strictly_new_and_never_wrap() {
    let revision: u64 = kani::any();
    match session_rules::next_revision(revision) {
        Some(next) => {
            assert_eq!(revision % 2, 0);
            assert_eq!(next % 2, 0);
            assert!(next > revision);
            assert_eq!(next, revision + 2);
        }
        None => assert!(revision % 2 != 0 || revision >= u64::MAX - 1),
    }
}

#[kani::proof]
fn every_observation_has_exactly_its_independent_security_partition() {
    let revoked: bool = kani::any();
    let before: u64 = kani::any();
    let after: u64 = kani::any();
    let now: u64 = kani::any();
    let until: u64 = kani::any();
    let active = !revoked && now < until && before == after && before % 2 == 0;
    let expired = !revoked && now >= until;
    let busy = !revoked && now < until && (before != after || before % 2 != 0);
    assert_eq!(
        u8::from(revoked) + u8::from(expired) + u8::from(busy) + u8::from(active),
        1
    );
    match session_rules::observe(revoked, before, after, now, until) {
        Observation::Active(revision) => {
            assert!(active);
            assert_eq!(revision, before);
        }
        Observation::Revoked => assert!(revoked),
        Observation::Expired => assert!(expired),
        Observation::Busy => assert!(busy),
    }
}

#[kani::proof]
fn permission_expiry_cannot_restore_removed_base_rights() {
    let live: bool = kani::any();
    let now: u64 = kani::any();
    let base: u64 = kani::any();
    let temporary: u64 = kani::any();
    let allowed = session_rules::permission_allows(live, now, base, temporary);
    assert_eq!(allowed, live && (base > now || temporary > now));
    assert!(!session_rules::permission_allows(
        false, now, base, temporary
    ));
    assert!(!session_rules::permission_allows(live, now, 0, now));
    if temporary <= now {
        assert_eq!(allowed, live && base > now);
    }
}

#[kani::proof]
fn policy_can_only_narrow_issuer_authority_and_faults_always_deny() {
    let fault: bool = kani::any();
    let issued: bool = kani::any();
    let policy: bool = kani::any();
    let allowed = session_rules::authorize(fault, issued, policy);
    assert_eq!(allowed, !fault && issued && policy);
    if allowed {
        assert!(issued && policy && !fault);
    }
}

#[kani::proof]
fn revocation_is_inductive_and_expired_or_exhausted_sessions_cannot_revive() {
    let before = ControlState {
        revision: kani::any(),
        revoked: kani::any(),
    };
    let now: u64 = kani::any();
    let until: u64 = kani::any();
    let event = if kani::any() {
        ControlEvent::Revoke
    } else {
        ControlEvent::Publish { now, until }
    };
    let after = session_rules::transition(before, event);
    if before.revoked {
        assert!(after.revoked);
        assert_eq!(after.revision, before.revision);
    }
    match event {
        ControlEvent::Revoke => {
            assert!(after.revoked);
            assert_eq!(after.revision, before.revision);
        }
        ControlEvent::Publish { .. } => {
            if now >= until || session_rules::next_revision(before.revision).is_none() {
                assert!(after.revoked);
            }
            if !after.revoked {
                assert!(!before.revoked);
                assert!(now < until);
                assert!(after.revision > before.revision);
                assert_eq!(after.revision % 2, 0);
            }
        }
    }
}

#[path = "../crates/fairing/src/access/session_shared.rs"]
mod session_shared;

#[kani::proof]
fn publication_stages_receive_consecutive_odd_and_even_revisions() {
    let state = session_rules::ControlState {
        revision: kani::any(),
        revoked: kani::any(),
    };
    let now: u64 = kani::any();
    let until: u64 = kani::any();
    let plan = session_rules::prepare_publication(state, now, until);
    let allowed =
        !state.revoked && now < until && state.revision % 2 == 0 && state.revision < u64::MAX - 1;
    assert_eq!(plan.is_some(), allowed);
    if let Some(plan) = plan {
        assert_eq!(plan.writing, state.revision + 1);
        assert_eq!(plan.writing % 2, 1);
        assert_eq!(plan.committed, plan.writing + 1);
        assert_eq!(plan.committed % 2, 0);
    }
}

#[kani::proof]
#[kani::unwind(16)]
fn actual_atomic_storage_preserves_independent_permission_cells() {
    let until: u64 = kani::any();
    let now: u64 = kani::any();
    let a: (u64, u64) = kani::any();
    let b: (u64, u64) = kani::any();
    let shared = session_shared::Shared::new(until, &[a, b]);
    if now < until {
        assert_eq!(shared.observe(now), Observation::Active(0));
        assert_eq!(shared.allows(0, now, 0), now < a.0 || now < a.1);
        assert_eq!(shared.allows(1, now, 0), now < b.0 || now < b.1);
    } else {
        assert_eq!(shared.observe(now), Observation::Expired);
        assert!(!shared.allows(0, now, 0));
        assert!(!shared.allows(1, now, 0));
    }
    assert!(!shared.allows(2, now, 0));
}

#[kani::proof]
#[kani::unwind(16)]
fn actual_publication_invalidates_old_snapshots_and_atomically_replaces_permissions() {
    let now: u64 = kani::any();
    kani::assume(now < u64::MAX);
    let until: u64 = kani::any();
    let a: (u64, u64) = kani::any();
    let b: (u64, u64) = kani::any();
    let shared = session_shared::Shared::new(u64::MAX, &[(u64::MAX, 0), (0, u64::MAX)]);
    assert!(shared.publish(now, until, &[a, b]));
    assert!(!shared.allows(0, now, 0));
    assert!(!shared.allows(1, now, 0));
    assert_eq!(
        shared.allows(0, now, 2),
        now < until && (now < a.0 || now < a.1)
    );
    assert_eq!(
        shared.allows(1, now, 2),
        now < until && (now < b.0 || now < b.1)
    );
}

#[kani::proof]
#[kani::unwind(16)]
fn actual_revoked_storage_never_accepts_or_exposes_a_later_publication() {
    let now: u64 = kani::any();
    let until: u64 = kani::any();
    let expected: u64 = kani::any();
    let rights: (u64, u64) = kani::any();
    let shared = session_shared::Shared::new(until, &[rights]);
    shared.revoke();
    assert_eq!(shared.observe(now), Observation::Revoked);
    assert!(!shared.publish(now, u64::MAX, &[(u64::MAX, u64::MAX)]));
    assert!(!shared.allows(0, now, expected));
    assert_eq!(shared.observe(now), Observation::Revoked);
}

#[path = "../crates/fairing/src/access/session_recall.rs"]
mod session_recall;

// A recalled token answer needs two facts. The storage returns only the last
// answer kept for that name's address under the same key, and the session state
// is unchanged since the observation that answer was read under.
#[kani::proof]
#[kani::unwind(5)]
fn a_kept_answer_is_found_only_under_its_key_and_address() {
    let mut answers = session_recall::Answers::<u8, 4>::new();
    let (first, second): (u8, u8) = (kani::any(), kani::any());
    let (a, b, other): (usize, usize, usize) = (kani::any(), kani::any(), kani::any());
    let (i, j): (usize, usize) = (kani::any(), kani::any());
    let (x, y): (bool, bool) = (kani::any(), kani::any());
    assert_eq!(answers.find(first, a), None);
    answers.keep(first, a, i, x);
    assert_eq!(answers.find(first, a), Some((i, x)));
    answers.keep(second, b, j, y);
    assert_eq!(answers.key(), Some(second));
    assert_eq!(answers.find(second, b), Some((j, y)));
    if first != second {
        assert_eq!(answers.find(first, a), None);
        if a != b {
            assert_eq!(answers.find(second, a), None);
        }
    } else if a != b {
        assert_eq!(answers.find(first, a), Some((i, x)));
    }
    if other != a && other != b {
        assert_eq!(answers.find(second, other), None);
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn a_full_record_keeps_its_answers_and_no_new_one() {
    let mut answers = session_recall::Answers::<u8, 4>::new();
    let key: u8 = kani::any();
    let allowed: bool = kani::any();
    for address in 1..=4 {
        answers.keep(key, address, address, allowed);
    }
    answers.keep(key, 5, 0, true);
    assert_eq!(answers.find(key, 5), None);
    let probe: usize = kani::any();
    kani::assume((1..=4).contains(&probe));
    assert_eq!(answers.find(key, probe), Some((probe, allowed)));
}

#[kani::proof]
#[kani::unwind(16)]
fn an_unchanged_session_still_answers_as_when_it_was_observed() {
    let until: u64 = kani::any();
    let now: u64 = kani::any();
    let rights: (u64, u64) = kani::any();
    let shared = session_shared::Shared::new(until, &[rights]);
    if kani::any() {
        let _ = shared.publish(kani::any(), kani::any(), &[kani::any()]);
    }
    let Observation::Active(revision) = shared.observe(now) else {
        return;
    };
    let allowed = shared.allows(0, now, revision);
    let mut changed = false;
    for _ in 0..2 {
        match kani::any::<u8>() % 3 {
            0 => {
                shared.revoke();
                changed = true;
            }
            1 => {
                let _ = shared.publish(kani::any(), kani::any(), &[kani::any()]);
                changed = true;
            }
            _ => {}
        }
    }
    if shared.unchanged_since(revision) {
        assert!(!changed, "a changed session looked unchanged");
        assert_eq!(shared.observe(now), Observation::Active(revision));
        assert_eq!(shared.allows(0, now, revision), allowed);
    } else {
        assert!(changed, "an unchanged session looked changed");
    }
}
