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
"""
args.output.parent.mkdir(parents=True, exist_ok=True)
args.output.write_text(header + "\nuse vstd::prelude::*;\nverus! {\n" +
                       generated.replace("pub(crate) enum ResponseTransition", "pub enum ResponseTransition") +
                       lifetime + "\n}\n")
subprocess.run([os.environ["VERUS"], "--crate-type=lib", str(args.output)], check=True)
