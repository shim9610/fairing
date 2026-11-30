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
"""
args.output.parent.mkdir(parents=True, exist_ok=True)
args.output.write_text(header + "\nuse vstd::prelude::*;\nverus! {\n" +
                       generated.replace("pub(crate) enum ResponseTransition", "pub enum ResponseTransition") +
                       lifetime + "\n}\n")
subprocess.run([os.environ["VERUS"], "--crate-type=lib", str(args.output)], check=True)
