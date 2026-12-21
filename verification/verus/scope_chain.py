#!/usr/bin/env python3
"""Verify, for any depth, that nested kernel scopes cover every ancestor node.

Two Verus obligations:

1. The production `admits` walk (fairing-widgets kernel.rs), extracted unchanged
   apart from mapped observers, admits only if every scope from the current one
   to the root answered true.
2. A model of one thread's scope stack. `restrict` pushes a frame and pops it on
   return; `invoke_bound` creates a node whose parent is the path of a context
   that is still live; `with_protected_resources` pushes that node's scope. In
   every reachable state each protected frame's parent node owns a frame below
   it. With every frame's check holding (obligation 1) and each protected
   frame running the `allows_entry` contract, every ancestor of the innermost
   node shares its revision and had its gate granted on it.

The model is tied to the code by the MIR pins in central_mediation.py: the
context-constructor inventory, the sole node constructor in `invoke_bound`
taking its parent from the live context, `Admission::Path` built only there,
`with_protected_resources` entered only from `invoke`, and the scope closure
calling `allows_entry`. The TLS inventory in widget_gate.py keeps `restrict`
the only writer of the scope stack; `Cx` is neither Send nor Sync.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'verification'))
import install
from validation import SCOPE_INPUTS, require
from mediation_path import function

OUT = ROOT / 'target/assurance/central-mediation'
KERNEL = ROOT / 'crates/fairing-widgets/src/kernel.rs'

WALK_SUPPORT = '''use vstd::prelude::*;
verus! {
// Policy identity and each check's answer are observations.
struct Policy { id: u64 }
impl Policy {
    uninterp spec fn answered(&self) -> bool;
    #[verifier::external_body]
    fn check(&self) -> (r: bool) ensures r ==> self.answered(), { unimplemented!() }
}
#[verifier::external_body]
fn top_is(scope: Option<&Scope<'_>>, required: &Policy) -> bool { unimplemented!() }
struct SecurityContext<'a> { policy: Option<&'a Policy> }
struct Scope<'a> { policy: &'a Policy, parent: Option<&'a Scope<'a>> }
impl<'a> Scope<'a> {
    spec fn height(&self) -> nat decreases self, { match self.parent { None => 1, Some(p) => 1 + p.height() } }
    spec fn all_answered(&self) -> bool decreases self,
    { self.policy.answered() && match self.parent { None => true, Some(p) => p.all_answered() } }
}
spec fn chain_answered(scope: Option<&Scope<'_>>) -> bool {
    match scope { Some(s) => s.all_answered(), None => true }
}
'''

WALK_SIGNATURE = "fn admits(security: SecurityContext<'_>, scope: Option<&Scope<'_>>) -> bool"
WALK_CONTRACT = """fn admits(security: SecurityContext<'_>, scope: Option<&Scope<'_>>) -> (admitted: bool)
    ensures admitted ==> chain_answered(scope),
"""
WALK_LOOP = 'while let Some(current) = cursor {'
WALK_INVARIANT = '''while let Some(current) = cursor
        invariant chain_answered(cursor) ==> chain_answered(scope),
        ensures cursor.is_none(),
        decreases match cursor { Some(c) => c.height(), None => 0 },
    {'''
OBSERVERS = (
    # The required-top comparison is checked separately (Kani scope-swapped and
    # scope-absent controls); only the walk's verdict is claimed here.
    ('scope.is_some_and(|current| std::ptr::eq(current.policy, required))', 'top_is(scope, required)'),
    ('(current.policy.check)()', 'current.policy.check()'),
)


def walk(text):
    original = function(text, WALK_SIGNATURE)
    adapted = original.replace(WALK_SIGNATURE, WALK_CONTRACT, 1)
    require(adapted.count(WALK_LOOP) == 1, 'Kernel walk no longer has one scope loop')
    adapted = adapted.replace(WALK_LOOP, WALK_INVARIANT, 1)
    for read, model in OBSERVERS:
        require(adapted.count(read) == 1, 'Kernel walk observer moved: ' + read)
        adapted = adapted.replace(read, model, 1)
    restored = adapted.replace(WALK_CONTRACT, WALK_SIGNATURE, 1).replace(WALK_INVARIANT, WALK_LOOP, 1)
    for read, model in OBSERVERS:
        restored = restored.replace(model, read, 1)
    require(restored == original, 'Kernel walk body does not round-trip')
    return original, WALK_SUPPORT + adapted + '\n}\n'


STACK = '''use vstd::prelude::*;
verus! {
type Stamp = (u64, u64);
// A path node: revision, gate and parent, fixed when invoke_bound builds it.
pub struct Node { pub stamp: Stamp, pub gate: int, pub parent: Option<nat> }
// One thread's scope stack, bottom first. A protected frame holds the node of
// the context it scopes; a public frame holds none.
pub struct World { pub frames: Seq<Option<nat>>, pub nodes: Map<nat, Node>, pub next: nat }

pub open spec fn scoped_below(w: World, n: nat, i: int) -> bool {
    exists |j: int| 0 <= j < i && #[trigger] w.frames[j] == Some(n)
}
pub open spec fn inv(w: World) -> bool {
    &&& forall |n: nat| #[trigger] w.nodes.contains_key(n) ==> n < w.next
        && match w.nodes[n].parent { Some(p) => p < n && w.nodes.contains_key(p), None => true }
    &&& forall |i: int| 0 <= i < w.frames.len() ==> match #[trigger] w.frames[i] {
        Some(n) => w.nodes.contains_key(n)
            && match w.nodes[n].parent { Some(p) => scoped_below(w, p, i), None => true },
        None => true,
    }
}

pub open spec fn start() -> World { World { frames: Seq::empty(), nodes: Map::empty(), next: 0 } }
// restrict with a policy that binds no path.
pub open spec fn enter_public(w: World) -> World { World { frames: w.frames.push(None), ..w } }
// The context used is the root context (no path) or the one scoped by a live frame.
pub open spec fn live(w: World, from: Option<int>) -> bool {
    match from { Some(i) => 0 <= i < w.frames.len(), None => true }
}
// invoke_bound builds a node from that context's path; with_protected_resources
// scopes it with restrict.
pub open spec fn enter_protected(w: World, from: Option<int>, stamp: Stamp, gate: int) -> World {
    let parent = match from { Some(i) => w.frames[i], None => None };
    World { frames: w.frames.push(Some(w.next)),
            nodes: w.nodes.insert(w.next, Node { stamp, gate, parent }), next: w.next + 1 }
}
// restrict returns (or unwinds) and pops its own frame.
pub open spec fn leave(w: World) -> World { World { frames: w.frames.drop_last(), ..w } }

proof fn start_holds() ensures inv(start()), {}

proof fn public_entry_keeps(w: World)
    requires inv(w), ensures inv(enter_public(w)),
{
    let v = enter_public(w);
    assert forall |i: int| 0 <= i < v.frames.len() implies match #[trigger] v.frames[i] {
        Some(n) => v.nodes.contains_key(n)
            && match v.nodes[n].parent { Some(p) => scoped_below(v, p, i), None => true },
        None => true,
    } by {
        if i < w.frames.len() {
            assert(v.frames[i] == w.frames[i]);
            if let Some(n) = w.frames[i] {
                if let Some(p) = w.nodes[n].parent {
                    let j = choose |j: int| 0 <= j < i && #[trigger] w.frames[j] == Some(p);
                    assert(v.frames[j] == w.frames[j]);
                }
            }
        }
    }
}

proof fn protected_entry_keeps(w: World, from: Option<int>, stamp: Stamp, gate: int)
    requires inv(w), live(w, from),
    ensures inv(enter_protected(w, from, stamp, gate)),
{
    let v = enter_protected(w, from, stamp, gate);
    let top = w.frames.len() as int;
    assert forall |n: nat| #[trigger] v.nodes.contains_key(n) implies n < v.next
        && match v.nodes[n].parent { Some(p) => p < n && v.nodes.contains_key(p), None => true } by {
        if n != w.next {
            assert(w.nodes.contains_key(n));
        } else if let Some(i) = from {
            if let Some(p) = w.frames[i] {
                assert(w.nodes.contains_key(p));
            }
        }
    }
    assert forall |i: int| 0 <= i < v.frames.len() implies match #[trigger] v.frames[i] {
        Some(n) => v.nodes.contains_key(n)
            && match v.nodes[n].parent { Some(p) => scoped_below(v, p, i), None => true },
        None => true,
    } by {
        if i < top {
            assert(v.frames[i] == w.frames[i]);
            if let Some(n) = w.frames[i] {
                assert(w.nodes.contains_key(n) && n < w.next);
                assert(v.nodes[n] == w.nodes[n]);
                if let Some(p) = w.nodes[n].parent {
                    let j = choose |j: int| 0 <= j < i && #[trigger] w.frames[j] == Some(p);
                    assert(v.frames[j] == w.frames[j]);
                }
            }
        } else {
            assert(v.frames[i] == Some(w.next));
            if let Some(k) = from {
                if let Some(p) = w.frames[k] {
                    assert(v.frames[k] == w.frames[k]);
                }
            }
        }
    }
}

proof fn leaving_keeps(w: World)
    requires inv(w), w.frames.len() > 0, ensures inv(leave(w)),
{
    let v = leave(w);
    assert forall |i: int| 0 <= i < v.frames.len() implies match #[trigger] v.frames[i] {
        Some(n) => v.nodes.contains_key(n)
            && match v.nodes[n].parent { Some(p) => scoped_below(v, p, i), None => true },
        None => true,
    } by {
        assert(v.frames[i] == w.frames[i]);
        if let Some(n) = w.frames[i] {
            if let Some(p) = w.nodes[n].parent {
                let j = choose |j: int| 0 <= j < i && #[trigger] w.frames[j] == Some(p);
                assert(v.frames[j] == w.frames[j]);
            }
        }
    }
}

pub open spec fn ancestor(w: World, a: nat, n: nat) -> bool decreases n, {
    a == n || match w.nodes[n].parent {
        Some(p) => if p < n { ancestor(w, a, p) } else { false },
        None => false,
    }
}
// What one protected frame's allows_entry establishes when it admits
// (Verus contract on the production body): its own revision observed, its gate
// granted on that revision and its parent on the same revision. A public
// frame's answer adds nothing here.
pub open spec fn frame_admitted(w: World, i: int, seen: Seq<Option<Stamp>>, granted: Set<(Stamp, int)>) -> bool {
    match w.frames[i] {
        Some(n) => seen[i] == Some(w.nodes[n].stamp)
            && granted.contains((w.nodes[n].stamp, w.nodes[n].gate))
            && match w.nodes[n].parent { Some(p) => w.nodes[p].stamp == w.nodes[n].stamp, None => true },
        None => true,
    }
}

proof fn every_ancestor_is_covered(w: World, k: int, n: nat, a: nat,
        seen: Seq<Option<Stamp>>, granted: Set<(Stamp, int)>)
    requires inv(w), 0 <= k < w.frames.len(), w.frames[k] == Some(n), ancestor(w, a, n),
        forall |i: int| 0 <= i < w.frames.len() ==> #[trigger] frame_admitted(w, i, seen, granted),
    ensures w.nodes[a].stamp == w.nodes[n].stamp && granted.contains((w.nodes[n].stamp, w.nodes[a].gate)),
    decreases n,
{
    assert(frame_admitted(w, k, seen, granted));
    if a != n {
        let p = w.nodes[n].parent.unwrap();
        let j = choose |j: int| 0 <= j < k && #[trigger] w.frames[j] == Some(p);
        assert(frame_admitted(w, j, seen, granted));
        every_ancestor_is_covered(w, j, p, a, seen, granted);
    }
}
}
'''


def run(verus, path):
    result = subprocess.run([str(verus), '--crate-type=lib', str(path)], cwd=ROOT, capture_output=True, text=True)
    path.with_suffix('.log').write_text(result.stdout + result.stderr)
    return result


def obligation_failed(result):
    text = result.stdout + result.stderr
    counted = re.search(r'verification results:: \d+ verified, ([1-9]\d*) errors', text)
    return bool(result.returncode and counted and any(kind in text for kind in (
        'postcondition not satisfied', 'precondition not satisfied', 'assertion failed',
        'invariant not satisfied')))


WALK_CONTROLS = [
    ('admits-stops-at-current', 'cursor = current.parent;', 'cursor = None;'),
    ('admits-ignores-an-answer', 'if !(current.policy.check)() {', 'if false && !(current.policy.check)() {'),
]
STACK_CONTROLS = [
    # A context whose frame was popped supplies the parent.
    ('parent-from-dead-context', 'requires inv(w), live(w, from),', 'requires inv(w),'),
    # A return pops some frame other than its own.
    ('pop-below-top', 'World { frames: w.frames.drop_last(), ..w }',
     'World { frames: w.frames.subrange(1, w.frames.len() as int), ..w }'),
    # A scope admits without tying its node to its parent's revision.
    ('frame-ignores-parent-revision',
     '\n            && match w.nodes[n].parent { Some(p) => w.nodes[p].stamp == w.nodes[n].stamp, None => true },\n',
     ',\n'),
    # A node is built for a context but scoped as a public frame.
    ('node-without-scope', 'World { frames: w.frames.push(Some(w.next)),', 'World { frames: w.frames.push(None),'),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    receipt = OUT / 'scope-proof.json'
    receipt.unlink(missing_ok=True)
    paths = [ROOT / p for p in SCOPE_INPUTS]

    def hashes():
        return {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    before = hashes()
    verus = Path(os.environ['VERUS']) if 'VERUS' in os.environ else install.tool('verus')
    source = KERNEL.read_text()
    original, generated = walk(source)
    for name, text in (('scope-walk.rs', generated), ('scope-stack.rs', STACK)):
        (OUT / name).write_text(text)
        result = run(verus, OUT / name)
        if result.returncode:
            raise SystemExit((result.stdout + result.stderr)[-12000:])
    controls = []
    for label, old, new in WALK_CONTROLS:
        body = function(source, WALK_SIGNATURE)
        require(body.count(old) == 1, 'Walk control no longer names one statement: ' + label)
        _, mutant = walk(source.replace(body, body.replace(old, new, 1), 1))
        path = OUT / (label + '.rs')
        path.write_text(mutant)
        require(obligation_failed(run(verus, path)), 'Walk control was not rejected: ' + label)
        controls.append({'case': label, 'status': 'proof-obligation-rejected'})
    for label, old, new in STACK_CONTROLS:
        require(STACK.count(old) == 1, 'Stack control no longer names one premise: ' + label)
        path = OUT / (label + '.rs')
        path.write_text(STACK.replace(old, new, 1))
        require(obligation_failed(run(verus, path)), 'Stack control was not rejected: ' + label)
        controls.append({'case': label, 'status': 'proof-obligation-rejected'})
    require(hashes() == before, 'Proof sources changed during verification')
    report = {
        'status': 'unbounded-scope-chain-verified', 'inputs': before,
        'production_body_sha256': hashlib.sha256(original.encode()).hexdigest(),
        'controls': controls,
        'property': 'For any depth, the kernel walk admits only if every live scope answered true, and in every reachable scope stack each protected frame\'s ancestor nodes own frames below it; with every frame admitted, every ancestor of the innermost node shares its revision and had its gate granted on it.',
        'assumptions': 'Policy answers and the required-top comparison are observations; the top comparison and scope nesting have Kani evidence. The stack model is tied to the code by MIR constructor, node, admission and entry pins and the TLS inventory. Rust borrowing keeps a scoped context within its restrict call; Cx is neither Send nor Sync; scoped-tls and std thread-locals restore the previous scope on return and unwind.',
        'role': 'scope-chain-contract'}
    receipt.write_text(json.dumps(report, indent=2) + '\n')
    print(report['status'], '(arbitrary depth; model and walk controls rejected)')


if __name__ == '__main__':
    main()
