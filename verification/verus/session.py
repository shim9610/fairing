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
# Model individual steps of the single-writer publication protocol. The source
# wiring checks and Loom tie these steps to concrete stores; Verus reasons over
# arbitrary interleavings of the abstract steps.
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
'''
a.output.parent.mkdir(parents=True, exist_ok=True)
a.output.write_text('use vstd::prelude::*;\nverus! {\n'+'\n'.join(lines)+'\n'+lemma+'\n}\n')
subprocess.run([os.environ['VERUS'], '--crate-type=lib', str(a.output)],check=True)
