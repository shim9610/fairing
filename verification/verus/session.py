#!/usr/bin/env python3
"""Verify exact session decisions and an unbounded terminal-revocation induction lemma."""
import argparse
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--source', type=Path, default=ROOT / 'crates/fairing/src/access/session_rules.rs')
p.add_argument('--output', type=Path, default=ROOT / 'target/assurance/verus-session.rs')
a = p.parse_args()
original = a.source.read_text()
contracts = {
 'next_identity': 'match result { Some(next) => next as int == current as int + 1 && next > current, None => current == u64::MAX }',
 'next_revision': 'match result { Some(next) => current % 2 == 0 && next % 2 == 0 && next as int == current as int + 2 && next > current, None => current % 2 != 0 || current >= u64::MAX - 1 }',
 'observe': '''match result {
 Observation::Active(revision) => !revoked && now < until && before == after && before % 2 == 0 && revision == before,
 Observation::Revoked => revoked,
 Observation::Expired => !revoked && now >= until,
 Observation::Busy => !revoked && now < until && (before != after || before % 2 != 0),
 }''',
 'permission_allows': 'result == (live && (base_until > now || temporary_until > now))',
 'authorize': 'result == (!quarantined && issued && policy)',
 'prepare_publication': '''match result {
 Some(revision) => !state.revoked && now < until && state.revision % 2 == 0
   && revision.writing as int == state.revision as int + 1 && revision.writing % 2 == 1
   && revision.committed as int == state.revision as int + 2 && revision.committed % 2 == 0
   && publication_step(PublicationStep::Begin, state.revision, revision.writing)
   && publication_step(PublicationStep::Commit, revision.writing, revision.committed),
 None => state.revoked || now >= until || state.revision % 2 != 0 || state.revision >= u64::MAX - 1,
 }''',
 'transition': '''result.revision >= state.revision,
 state.revoked ==> result.revoked && result.revision == state.revision,
 match event {
 ControlEvent::Revoke => result.revoked && result.revision == state.revision,
 ControlEvent::Publish { now, until } => {
 result.revoked == (state.revoked || now >= until || state.revision % 2 != 0 || state.revision >= u64::MAX - 1)
 && (!result.revoked ==> result.revision % 2 == 0 && result.revision as int == state.revision as int + 2)
 && (result.revoked ==> result.revision == state.revision)
 },
 }''',
}
if original.count('pub(crate) fn ') != len(contracts) or original.count('fn ') != len(contracts):
 raise SystemExit('Session decision inventory changed; review independent contracts')
source = original.replace('pub(crate)', 'pub')
for name, contract in contracts.items():
 start = source.index('pub fn ' + name + '(')
 brace = source.index('{', start)
 signature = source[start:brace]
 before, output = signature.split('->')
 source = source[:start] + source[start:].replace(signature, before + '-> (result: ' + output.strip() + ')\n ensures ' + contract + ',\n', 1)
def body(text, name):
 start = text.index('{', text.index('fn ' + name + '(')); depth = 0
 for end in range(start, len(text)):
  depth += (text[end] == '{') - (text[end] == '}')
  if depth == 0:return text[start:end+1]
 raise SystemExit('Unbalanced session body')
for name in contracts:
 # Contracts can contain braces; select body after the generated ensures terminator.
 marker = ' ensures ' + contracts[name] + ',\n'
 at = source.index(marker, source.index('fn ' + name + '(')) + len(marker)
 depth = 0; begin = source.index('{',at)
 for end in range(begin,len(source)):
  depth += (source[end]=='{')-(source[end]=='}')
  if depth==0:break
 if source[begin:end+1] != body(original,name):raise SystemExit('Session adapter changed production body: '+name)
lines = source.splitlines()
while lines and lines[0].startswith('//!'):lines.pop(0)
lemma = '''
pub open spec fn terminal_step(a: ControlState, b: ControlState) -> bool {
 a.revoked ==> b.revoked && b.revision == a.revision
}
pub proof fn terminal_history(states: Seq<ControlState>, n: int)
 requires 0 <= n < states.len(), states[0].revoked,
          forall|i: int| 0 <= i < states.len()-1 ==> #[trigger] terminal_step(states[i], states[i+1]),
 ensures states[n].revoked, states[n].revision == states[0].revision,
 decreases n,
{
 if n > 0 {
  terminal_history(states, n-1);
  let i = n - 1;
  assert(0 <= i < states.len()-1);
  assert(terminal_step(states[i], states[i+1]));
  assert(states[i+1] == states[n]);
 }
}
'''
# Model individual steps of the single-writer publication protocol. Verus reasons over
# arbitrary interleavings of the abstract steps, and further down proves that every
# history of the writer machine is one; compiled_bindings.py ties the machine to the
# concrete stores, and Loom exercises the memory model both rest on.
lemma += r'''
pub enum PublicationStep { Begin, Store, Commit, Other }

pub open spec fn publication_step(step: PublicationStep, before: u64, after: u64) -> bool {
 match step {
  PublicationStep::Begin => before % 2 == 0 && after as int == before as int + 1,
  PublicationStep::Store => before % 2 == 1 && after == before,
  PublicationStep::Commit => before % 2 == 1 && after as int == before as int + 1,
  PublicationStep::Other => after == before,
 }
}

pub open spec fn follows_publication(epochs: Seq<u64>, steps: Seq<PublicationStep>) -> bool {
 epochs.len() == steps.len() + 1 &&
 forall|i: int| 0 <= i < steps.len()
   ==> publication_step(#[trigger] steps[i], epochs[i], epochs[i+1])
}

proof fn revision_order(epochs: Seq<u64>, steps: Seq<PublicationStep>, lo: int, hi: int)
 requires follows_publication(epochs, steps), 0 <= lo <= hi < epochs.len(),
 ensures epochs[lo] <= epochs[hi],
 decreases hi - lo,
{
 if lo < hi {
  revision_order(epochs, steps, lo, hi - 1);
  let i = hi - 1;
  assert(0 <= i < steps.len());
  assert(publication_step(steps[i], epochs[i], epochs[i+1]));
 }
}

pub proof fn stable_even_interval(
 epochs: Seq<u64>, steps: Seq<PublicationStep>, lo: int, hi: int,
)
 requires follows_publication(epochs, steps),
          0 <= lo <= hi < epochs.len(), epochs[lo] == epochs[hi], epochs[lo] % 2 == 0,
 ensures forall|k: int| lo <= k <= hi ==> #[trigger] epochs[k] == epochs[lo] && epochs[k] % 2 == 0,
         forall|k: int| lo <= k < hi ==> #[trigger] steps[k] is Other,
{
 assert forall|k: int| lo <= k <= hi implies #[trigger] epochs[k] == epochs[lo] && epochs[k] % 2 == 0 by {
  revision_order(epochs, steps, lo, k);
  revision_order(epochs, steps, k, hi);
 }
 assert forall|k: int| lo <= k < hi implies #[trigger] steps[k] is Other by {
  assert(epochs[k] == epochs[k+1] && epochs[k] % 2 == 0);
  assert(publication_step(steps[k], epochs[k], epochs[k+1]));
 }
}

// A payload contains the deadline and any number of base/temporary grant words.
// Only a publication store can change it in the SC abstraction.
pub open spec fn follows_payload(steps: Seq<PublicationStep>, payload: Seq<Seq<u64>>) -> bool {
 payload.len() == steps.len() + 1 &&
 forall|i: int| 0 <= i < steps.len() && !(steps[i] is Store)
   ==> #[trigger] payload[i+1] == payload[i]
}

proof fn payload_preserved(payload: Seq<Seq<u64>>, steps: Seq<PublicationStep>, lo: int, hi: int)
 requires follows_payload(steps, payload), 0 <= lo <= hi < payload.len(),
          forall|i: int| lo <= i < hi ==> #[trigger] steps[i] is Other,
 ensures payload[lo] == payload[hi],
 decreases hi - lo,
{
 if lo < hi {
  payload_preserved(payload, steps, lo, hi - 1);
  let i = hi - 1;
  assert(0 <= i < steps.len());
  assert(steps[i] is Other);
  assert(payload[i+1] == payload[i]);
 }
}

// Use the contract of the production observation decision to obtain the stable
// interval. Values read at distinct points in an accepted observation all belong
// to the same payload, even for arbitrarily many reads and publications.
pub fn observe_coherent_payload(
 revoked: bool, before: u64, after: u64, now: u64, until: u64,
 Ghost(epochs): Ghost<Seq<u64>>, Ghost(steps): Ghost<Seq<PublicationStep>>,
 Ghost(payload): Ghost<Seq<Seq<u64>>>, Ghost(lo): Ghost<int>, Ghost(hi): Ghost<int>,
 Ghost(deadline_read): Ghost<int>,
) -> (observed: Observation)
 requires follows_publication(epochs, steps), follows_payload(steps, payload),
          0 <= lo <= hi < epochs.len(), before == epochs[lo], after == epochs[hi],
          lo <= deadline_read <= hi, payload[deadline_read].len() > 0,
          until == payload[deadline_read][0],
 ensures observed is Active ==> !revoked && now < until
          && payload[lo].len() > 0 && now < payload[lo][0]
          && forall|i: int| lo <= i <= hi ==> #[trigger] payload[i] == payload[lo],
{
 let observed = observe(revoked, before, after, now, until);
 proof {
  if observed is Active {
   stable_even_interval(epochs, steps, lo, hi);
   assert forall|i: int| lo <= i <= hi implies #[trigger] payload[i] == payload[lo] by {
    payload_preserved(payload, steps, lo, i);
   }
   assert(payload[deadline_read] == payload[lo]);
  }
 }
 observed
}

// The writer as a machine. One thread runs it, because every function that stores holds
// the controller exclusively, and under sequential consistency its stores are then the
// only changes to this state: a load by anyone, a store to the revoked flag and a refused
// publication are Quiet. `committing` is the revision the open publication will commit.
pub struct World { pub revision: u64, pub committing: Option<u64>, pub payload: Seq<u64> }

pub enum WriterOp {
 Begin { writing: u64, committed: u64 },
 Store { payload: Seq<u64> },
 Commit,
 Quiet,
}

pub open spec fn writer_inv(w: World) -> bool {
 match w.committing {
  None => w.revision % 2 == 0,
  Some(c) => w.revision % 2 == 1 && c as int == w.revision as int + 1,
 }
}

pub open spec fn writer_step(a: World, op: WriterOp, b: World) -> bool {
 match op {
  WriterOp::Begin { writing, committed } => a.committing is None && a.revision % 2 == 0
    && writing as int == a.revision as int + 1 && committed as int == a.revision as int + 2
    && b.revision == writing && b.committing == Some(committed) && b.payload == a.payload,
  WriterOp::Store { payload } => a.committing is Some && b.committing == a.committing
    && b.revision == a.revision && b.payload == payload,
  WriterOp::Commit => a.committing is Some && b.revision == a.committing->0
    && b.committing is None && b.payload == a.payload,
  WriterOp::Quiet => b == a,
 }
}

pub open spec fn step_of(op: WriterOp) -> PublicationStep {
 match op {
  WriterOp::Begin { .. } => PublicationStep::Begin,
  WriterOp::Store { .. } => PublicationStep::Store,
  WriterOp::Commit => PublicationStep::Commit,
  WriterOp::Quiet => PublicationStep::Other,
 }
}

pub open spec fn writer_history(worlds: Seq<World>, ops: Seq<WriterOp>) -> bool {
 worlds.len() == ops.len() + 1 && writer_inv(worlds[0]) &&
 forall|i: int| 0 <= i < ops.len() ==> #[trigger] writer_step(worlds[i], ops[i], worlds[i+1])
}

proof fn writer_inv_holds(worlds: Seq<World>, ops: Seq<WriterOp>, n: int)
 requires writer_history(worlds, ops), 0 <= n < worlds.len(),
 ensures writer_inv(worlds[n]),
 decreases n,
{
 if n > 0 {
  writer_inv_holds(worlds, ops, n - 1);
  let i = n - 1;
  assert(writer_step(worlds[i], ops[i], worlds[i+1]));
 }
}

// The production revision step, when it prepares a publication, is the Begin of this
// machine from any world whose revision is the one it was handed.
pub fn begin_is_a_writer_step(state: ControlState, now: u64, until: u64, Ghost(a): Ghost<World>)
 -> (result: Option<PublicationRevision>)
 requires a.revision == state.revision, a.committing is None,
 ensures match result {
  Some(r) => writer_step(a, WriterOp::Begin { writing: r.writing, committed: r.committed },
    World { revision: r.writing, committing: Some(r.committed), payload: a.payload }),
  None => true,
 },
{
 prepare_publication(state, now, until)
}

// Any history of the machine, of any length and with the Quiet steps of any number of
// readers anywhere in it, is a history of the publication protocol.
pub proof fn writer_machine_follows_protocol(worlds: Seq<World>, ops: Seq<WriterOp>)
 requires writer_history(worlds, ops),
 ensures
  follows_publication(Seq::new(worlds.len(), |i: int| worlds[i].revision), Seq::new(ops.len(), |i: int| step_of(ops[i]))),
  follows_payload(Seq::new(ops.len(), |i: int| step_of(ops[i])), Seq::new(worlds.len(), |i: int| worlds[i].payload)),
  forall|i: int| 0 <= i < worlds.len() ==> #[trigger] writer_inv(worlds[i]),
{
 let epochs = Seq::new(worlds.len(), |i: int| worlds[i].revision);
 let steps = Seq::new(ops.len(), |i: int| step_of(ops[i]));
 let payload = Seq::new(worlds.len(), |i: int| worlds[i].payload);
 assert forall|i: int| 0 <= i < worlds.len() implies #[trigger] writer_inv(worlds[i]) by {
  writer_inv_holds(worlds, ops, i);
 }
 assert forall|i: int| 0 <= i < steps.len() implies publication_step(#[trigger] steps[i], epochs[i], epochs[i+1]) by {
  writer_inv_holds(worlds, ops, i);
  assert(writer_step(worlds[i], ops[i], worlds[i+1]));
 }
 assert forall|i: int| 0 <= i < steps.len() && !(steps[i] is Store) implies #[trigger] payload[i+1] == payload[i] by {
  assert(writer_step(worlds[i], ops[i], worlds[i+1]));
 }
}

// A reader among them: its first revision load at `lo`, its last at `hi`, its deadline
// load anywhere between. If the production decision accepts, every world it could have
// read from holds one payload, and no publication was open in any of them.
pub fn observe_under_the_writer(
 revoked: bool, before: u64, after: u64, now: u64, until: u64,
 Ghost(worlds): Ghost<Seq<World>>, Ghost(ops): Ghost<Seq<WriterOp>>,
 Ghost(lo): Ghost<int>, Ghost(hi): Ghost<int>, Ghost(deadline_read): Ghost<int>,
) -> (observed: Observation)
 requires writer_history(worlds, ops), 0 <= lo <= hi < worlds.len(),
          before == worlds[lo].revision, after == worlds[hi].revision,
          lo <= deadline_read <= hi, worlds[deadline_read].payload.len() > 0,
          until == worlds[deadline_read].payload[0],
 ensures observed is Active ==> !revoked && now < until
          && forall|i: int| lo <= i <= hi ==> #[trigger] worlds[i].payload == worlds[lo].payload
               && worlds[i].committing is None && worlds[i].revision == before,
{
 let observed = observe(revoked, before, after, now, until);
 proof {
  writer_machine_follows_protocol(worlds, ops);
  let epochs = Seq::new(worlds.len(), |i: int| worlds[i].revision);
  let steps = Seq::new(ops.len(), |i: int| step_of(ops[i]));
  let payload = Seq::new(worlds.len(), |i: int| worlds[i].payload);
  if observed is Active {
   assert(epochs[lo] == before && epochs[hi] == after);
   stable_even_interval(epochs, steps, lo, hi);
   assert forall|i: int| lo <= i <= hi implies #[trigger] worlds[i].payload == worlds[lo].payload
     && worlds[i].committing is None && worlds[i].revision == before by {
    payload_preserved(payload, steps, lo, i);
    assert(payload[i] == worlds[i].payload && payload[lo] == worlds[lo].payload);
    assert(epochs[i] == epochs[lo] && epochs[i] % 2 == 0);
    assert(writer_inv(worlds[i]));
   }
  }
 }
 observed
}
'''
a.output.parent.mkdir(parents=True, exist_ok=True)
a.output.write_text('use vstd::prelude::*;\nverus! {\n'+'\n'.join(lines)+'\n'+lemma+'\n}\n')
subprocess.run([os.environ['VERUS'], '--crate-type=lib', str(a.output)],check=True)
