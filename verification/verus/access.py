#!/usr/bin/env python3
"""Prove contracts on the exact decision bodies called by the public access APIs."""
import argparse
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--source", type=Path, default=ROOT / "crates/fairing/src/access/rules.rs")
parser.add_argument("--output", type=Path, default=ROOT / "target/assurance/verus-access.rs")
args = parser.parse_args()
source = args.source.read_text()
contracts = {
    "response_is_current": "result == match active { Some(id) => id == response, None => false }",
    "response_completes_target": "result == ((match active { Some(id) => id == response, None => false }) && target_current)",
    "transition_response<T, O>": "result == expected_response(active, response, target_current, terminal)",
    "level_allows": "result == (held >= required)",
    "grant_allowed": "result == (known && (candidate > held || (lock && candidate == held)))",
    "next_failure": "result >= current, result as int == if current < u32::MAX { current as int + 1 } else { current as int }",
    "lockout_reached": "result == match limit { Some(n) => failures >= n, None => false }",
}
if source.count("pub(crate) fn ") != len(contracts) or source.count("fn ") != len(contracts):
    raise SystemExit("Access decision functions changed; review the proof adapter")
header, generated = source.split("\n", 1)
if not header.startswith("//!"):
    raise SystemExit("Review the access module documentation boundary")
for name, contract in contracts.items():
    start = generated.index("pub(crate) fn " + name + "(")
    brace = generated.index("{", start)
    signature = generated[start:brace]
    if signature.count("->") != 1:
        raise SystemExit("Review the access function signature")
    before, return_type = signature.split("->")
    replacement = before.replace("pub(crate)", "pub") + "-> (result: " + return_type.strip() + ")\n    ensures " + contract + ",\n"
    generated = generated[:start] + generated[start:].replace(signature, replacement, 1)
    # Compare this function's complete body through its balanced closing brace.
    original_start = source.index("{", source.index("pub(crate) fn " + name + "("))
    changed_start = generated.index("{", generated.index("pub fn " + name + "(") + len(replacement))
    def body(text, at):
        depth = 0
        for end in range(at, len(text)):
            depth += (text[end] == "{") - (text[end] == "}")
            if depth == 0:
                return text[at:end + 1]
        raise SystemExit("Unbalanced production function")
    if body(source, original_start) != body(generated, changed_start):
        raise SystemExit("Access adapter changed a production function body")
lifetime = r"""
pub open spec fn expected_response<T, O>(
    active: Option<(usize, T)>, response: usize, current: bool, terminal: Option<O>,
) -> ResponseTransition<T, O> {
    match active {
        None => ResponseTransition::Ignored(None),
        Some((id, request)) =>
            if id != response || !current {
                ResponseTransition::Ignored(Some(request))
            } else {
                match terminal {
                    Some(outcome) => ResponseTransition::Completed(request, outcome),
                    None => ResponseTransition::Waiting(request),
                }
            },
    }
}

pub struct ChallengeState {
    pub last_issued: usize,
    pub active: Option<usize>,
}

pub enum ChallengeEvent {
    Issue,
    Invalidate,
    Answer { request: usize, current: bool, terminal: bool },
    Other,
}

pub open spec fn challenge_step(a: ChallengeState, event: ChallengeEvent, b: ChallengeState) -> bool {
    match event {
        ChallengeEvent::Issue => b.last_issued > a.last_issued && b.active == Some(b.last_issued),
        ChallengeEvent::Invalidate => b.last_issued == a.last_issued && b.active.is_none(),
        ChallengeEvent::Answer { request, current, terminal } => {
            let active = match a.active { Some(id) => Some((id, id)), None => None };
            let outcome = if terminal { Some(()) } else { None };
            let retained = match expected_response(active, request, current, outcome) {
                ResponseTransition::Ignored(pending) => pending,
                ResponseTransition::Waiting(id) => Some(id),
                ResponseTransition::Completed(_, _) => None,
            };
            b.last_issued == a.last_issued && b.active == retained
        },
        ChallengeEvent::Other => b.last_issued == a.last_issued && b.active == a.active,
    }
}

pub open spec fn follows_challenge_lifecycle(states: Seq<ChallengeState>, events: Seq<ChallengeEvent>) -> bool {
    states.len() == events.len() + 1
    && forall|i: int| 0 <= i < events.len()
        ==> challenge_step(states[i], #[trigger] events[i], states[i+1])
}

pub proof fn retired_challenge_never_reactivates(
    states: Seq<ChallengeState>, events: Seq<ChallengeEvent>, id: usize, lo: int, hi: int,
)
    requires follows_challenge_lifecycle(states, events), 0 <= lo <= hi < states.len(),
             id <= states[lo].last_issued, states[lo].active != Some(id),
    ensures id <= states[hi].last_issued, states[hi].active != Some(id),
    decreases hi - lo,
{
    if lo < hi {
        let i = hi - 1;
        retired_challenge_never_reactivates(states, events, id, lo, i);
        assert(0 <= i < events.len());
        assert(challenge_step(states[i], events[i], states[i+1]));
    }
}

// Instantiate the production ownership transfer with the identity as payload.
// The history contract uses the very same response specification.
pub fn retired_challenge_cannot_complete(
    request: usize, active: Option<usize>, current: bool,
    Ghost(states): Ghost<Seq<ChallengeState>>, Ghost(events): Ghost<Seq<ChallengeEvent>>,
    Ghost(lo): Ghost<int>, Ghost(hi): Ghost<int>,
) -> (result: ResponseTransition<usize, ()>)
    requires follows_challenge_lifecycle(states, events), 0 <= lo <= hi < states.len(),
             request <= states[lo].last_issued, states[lo].active != Some(request),
             active == states[hi].active,
    ensures result == ResponseTransition::Ignored(active),
{
    proof { retired_challenge_never_reactivates(states, events, request, lo, hi); }
    let owned = match active { Some(id) => Some((id, id)), None => None };
    transition_response(owned, request, current, Some(()))
}

// The pending slot and the identity counter as the product holds them: `next` is the value
// the counter hands out next, `pending` the first field of the identity in the slot. The
// compiled bodies are checked to change them only by these steps (challenge in
// compiled_bindings.py); the lifecycle state is then a function of this one, not a definition.
pub struct Slot { pub next: usize, pub pending: Option<usize> }

pub enum SlotOp {
    Issue,
    Clear,
    Answer { request: usize, current: bool, terminal: bool },
    Quiet,
}

pub open spec fn slot_inv(s: Slot) -> bool {
    s.next >= 1 && match s.pending { Some(id) => id < s.next, None => true }
}

pub open spec fn slot_step(a: Slot, op: SlotOp, b: Slot) -> bool {
    match op {
        SlotOp::Issue => a.next < usize::MAX && b.next == a.next + 1 && b.pending == Some(a.next),
        SlotOp::Clear => b.next == a.next && b.pending.is_none(),
        SlotOp::Answer { request, current, terminal } => {
            let active = match a.pending { Some(id) => Some((id, id)), None => None };
            let outcome = if terminal { Some(()) } else { None };
            b.next == a.next && b.pending == match expected_response(active, request, current, outcome) {
                ResponseTransition::Ignored(pending) => pending,
                ResponseTransition::Waiting(id) => Some(id),
                ResponseTransition::Completed(_, _) => None,
            }
        },
        SlotOp::Quiet => b == a,
    }
}

pub open spec fn seen(s: Slot) -> ChallengeState {
    ChallengeState { last_issued: (s.next - 1) as usize, active: s.pending }
}

pub open spec fn event_of(op: SlotOp) -> ChallengeEvent {
    match op {
        SlotOp::Issue => ChallengeEvent::Issue,
        SlotOp::Clear => ChallengeEvent::Invalidate,
        SlotOp::Answer { request, current, terminal } => ChallengeEvent::Answer { request, current, terminal },
        SlotOp::Quiet => ChallengeEvent::Other,
    }
}

pub open spec fn slot_history(slots: Seq<Slot>, ops: Seq<SlotOp>) -> bool {
    slots.len() == ops.len() + 1 && slot_inv(slots[0])
    && forall|i: int| 0 <= i < ops.len() ==> #[trigger] slot_step(slots[i], ops[i], slots[i+1])
}

proof fn slot_inv_holds(slots: Seq<Slot>, ops: Seq<SlotOp>, n: int)
    requires slot_history(slots, ops), 0 <= n < slots.len(),
    ensures slot_inv(slots[n]),
    decreases n,
{
    if n > 0 {
        slot_inv_holds(slots, ops, n - 1);
        let i = n - 1;
        assert(slot_step(slots[i], ops[i], slots[i+1]));
    }
}

// Every history of the slot, of any length, is a history of the lifecycle model.
pub proof fn slot_follows_lifecycle(slots: Seq<Slot>, ops: Seq<SlotOp>)
    requires slot_history(slots, ops),
    ensures follows_challenge_lifecycle(
        Seq::new(slots.len(), |i: int| seen(slots[i])), Seq::new(ops.len(), |i: int| event_of(ops[i]))),
{
    let states = Seq::new(slots.len(), |i: int| seen(slots[i]));
    let events = Seq::new(ops.len(), |i: int| event_of(ops[i]));
    assert forall|i: int| 0 <= i < events.len() implies challenge_step(states[i], #[trigger] events[i], states[i+1]) by {
        slot_inv_holds(slots, ops, i);
        slot_inv_holds(slots, ops, i + 1);
        assert(slot_step(slots[i], ops[i], slots[i+1]));
    }
}

// An identity the slot no longer holds is never held again, whatever follows.
pub proof fn retired_identity_stays_out_of_the_slot(slots: Seq<Slot>, ops: Seq<SlotOp>, id: usize, lo: int, hi: int)
    requires slot_history(slots, ops), 0 <= lo <= hi < slots.len(),
             id < slots[lo].next, slots[lo].pending != Some(id),
    ensures slots[hi].pending != Some(id),
{
    slot_follows_lifecycle(slots, ops);
    slot_inv_holds(slots, ops, lo);
    let states = Seq::new(slots.len(), |i: int| seen(slots[i]));
    let events = Seq::new(ops.len(), |i: int| event_of(ops[i]));
    retired_challenge_never_reactivates(states, events, id, lo, hi);
}

// The production response transition, applied as the product applies it, is the Answer step.
pub fn answer_is_a_slot_step(pending: Option<usize>, request: usize, current: bool, terminal: bool, Ghost(a): Ghost<Slot>)
    -> (kept: Option<usize>)
    requires pending == a.pending,
    ensures slot_step(a, SlotOp::Answer { request, current, terminal }, Slot { next: a.next, pending: kept }),
{
    let owned = match pending { Some(id) => Some((id, id)), None => None };
    let outcome = if terminal { Some(()) } else { None };
    match transition_response(owned, request, current, outcome) {
        ResponseTransition::Ignored(left) => left,
        ResponseTransition::Waiting(id) => Some(id),
        ResponseTransition::Completed(_, _) => None,
    }
}

// The attempt count of the built-in table as it holds it. `cleared` is the count a right
// credential set aside until the shell takes or refuses the grant. Times are the table's
// clock as integers. The compiled bodies are checked to be these steps (lockout in
// compiled_bindings.py).
pub struct Attempts { pub failures: u32, pub cleared: u32, pub locked_until: Option<int> }

pub enum AttemptOp {
    Check { now: int, right: bool, top: bool },
    Refused { now: int },
}

pub enum Verdict { Granted, Denied, Locked }

pub open spec fn failed(failures: u32, limit: u32, now: int, lock: int) -> (Attempts, Verdict) {
    let count = if failures < u32::MAX { (failures + 1) as u32 } else { failures };
    if count >= limit {
        (Attempts { failures: 0, cleared: 0, locked_until: Some(now + lock) }, Verdict::Locked)
    } else {
        (Attempts { failures: count, cleared: 0, locked_until: None }, Verdict::Denied)
    }
}

pub open spec fn attempt(a: Attempts, op: AttemptOp, limit: u32, lock: int) -> (Attempts, Verdict) {
    match op {
        AttemptOp::Check { now, right, top } =>
            if a.locked_until.is_some() && now < a.locked_until.unwrap() {
                (Attempts { failures: a.failures, cleared: 0, locked_until: a.locked_until }, Verdict::Locked)
            } else if right && top {
                (Attempts { failures: 0, cleared: a.failures, locked_until: None }, Verdict::Granted)
            } else if right {
                // Below the highest level of the table the count stands.
                (Attempts { failures: a.failures, cleared: 0, locked_until: None }, Verdict::Granted)
            } else {
                failed(a.failures, limit, now, lock)
            },
        AttemptOp::Refused { now } => {
            let back = if (a.failures as int) + (a.cleared as int) > (u32::MAX as int) { u32::MAX } else { (a.failures + a.cleared) as u32 };
            let (next, verdict) = failed(back, limit, now, lock);
            // A lock the table is already under is not shortened by a refusal.
            (Attempts { locked_until: if verdict is Locked { next.locked_until } else { a.locked_until }, ..next }, verdict)
        },
    }
}

pub open spec fn attempts_inv(a: Attempts, limit: u32) -> bool {
    (a.failures as int) + (a.cleared as int) < (limit as int)
}

pub open spec fn attempt_history(states: Seq<Attempts>, ops: Seq<AttemptOp>, limit: u32, lock: int) -> bool {
    states.len() == ops.len() + 1 && limit >= 1 && attempts_inv(states[0], limit)
    && forall|i: int| 0 <= i < ops.len() ==> states[i+1] == #[trigger] attempt(states[i], ops[i], limit, lock).0
}

proof fn attempts_inv_holds(states: Seq<Attempts>, ops: Seq<AttemptOp>, limit: u32, lock: int, n: int)
    requires attempt_history(states, ops, limit, lock), 0 <= n < states.len(),
    ensures attempts_inv(states[n], limit),
    decreases n,
{
    if n > 0 {
        attempts_inv_holds(states, ops, limit, lock, n - 1);
        let i = n - 1;
        assert(states[i+1] == attempt(states[i], ops[i], limit, lock).0);
    }
}

// How many attempts in [lo, hi) were denied.
pub open spec fn denials(states: Seq<Attempts>, ops: Seq<AttemptOp>, limit: u32, lock: int, lo: int, hi: int) -> int
    decreases hi - lo,
{
    if hi <= lo { 0 } else {
        denials(states, ops, limit, lock, lo, hi - 1)
            + if attempt(states[hi - 1], ops[hi - 1], limit, lock).1 is Denied { 1int } else { 0int }
    }
}

// In a stretch of any length with no lockout and no grant of the highest level, fewer wrong
// attempts than the limit are answered Denied, whatever lower credentials are granted in
// between: the next one locks.
pub proof fn wrong_attempts_are_bounded(states: Seq<Attempts>, ops: Seq<AttemptOp>, limit: u32, lock: int, lo: int, hi: int)
    requires attempt_history(states, ops, limit, lock), 0 <= lo <= hi <= ops.len(),
             forall|i: int| lo <= i < hi ==> !(#[trigger] attempt(states[i], ops[i], limit, lock).1 is Locked)
                 && !(ops[i] matches AttemptOp::Check { right, top, .. } && right && top),
    ensures states[hi].failures as int >= states[lo].failures as int + denials(states, ops, limit, lock, lo, hi),
            denials(states, ops, limit, lock, lo, hi) < (limit as int),
    decreases hi - lo,
{
    attempts_inv_holds(states, ops, limit, lock, hi);
    if lo < hi {
        let i = hi - 1;
        wrong_attempts_are_bounded(states, ops, limit, lock, lo, i);
        attempts_inv_holds(states, ops, limit, lock, i);
        assert(states[i+1] == attempt(states[i], ops[i], limit, lock).0);
        assert(!(attempt(states[i], ops[i], limit, lock).1 is Locked));
    }
}

// Under a lock no credential is granted, right or wrong, until the time it names.
pub proof fn locked_table_grants_nothing(a: Attempts, now: int, right: bool, top: bool, limit: u32, lock: int)
    requires a.locked_until.is_some(), now < a.locked_until.unwrap(),
    ensures attempt(a, AttemptOp::Check { now, right, top }, limit, lock).1 is Locked,
            attempt(a, AttemptOp::Check { now, right, top }, limit, lock).0.locked_until == a.locked_until,
{
}

// The production count and limit rules, applied as the table applies them, are `failed`.
pub fn fail_is_the_step(failures: u32, limit: u32, Ghost(now): Ghost<int>, Ghost(lock): Ghost<int>) -> (out: (u32, bool))
    ensures out.1 == (failed(failures, limit, now, lock).1 is Locked),
            out.0 == failed(failures, limit, now, lock).0.failures,
{
    let count = next_failure(failures);
    if lockout_reached(count, Some(limit)) { (0, true) } else { (count, false) }
}
"""
args.output.parent.mkdir(parents=True, exist_ok=True)
args.output.write_text(header + "\nuse vstd::prelude::*;\nverus! {\n" +
                       generated.replace("pub(crate) enum ResponseTransition", "pub enum ResponseTransition") +
                       lifetime + "\n}\n")
subprocess.run([os.environ["VERUS"], "--crate-type=lib", str(args.output)], check=True)
