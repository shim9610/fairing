#!/usr/bin/env python3
"""Verify the production ancestor walk for arbitrary finite borrowed paths.

The two production stamp reads are mapped to independent observations. Gate
checks may reject nondeterministically, and their results constrain the grant set
only when the first and last observations match a live stamp.
"""
import argparse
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
from validation import PATH_INPUTS, require

OUT = ROOT / 'target/assurance/central-mediation'


def function(text, marker):
    start = text.index(marker)
    opening = text.index('{', start)
    depth = 1
    end = opening + 1
    while depth:
        depth += (text[end] == '{') - (text[end] == '}')
        end += 1
    return text[start:end]


SUPPORT = '''use vstd::prelude::*;
verus! {
type Stamp = (u64, u64);
// Grant identities model normalized strings; no permission vocabulary is bounded.
struct Gate { ghost key: int }
struct Cx<'a> { token: bool, first: Option<Stamp>, last: Option<Stamp>, grants: &'a Ghost<Set<int>> }
impl Cx<'_> {
    fn uses_session_tokens(&self) -> (r: bool) ensures r == self.token, { self.token }
    fn first_authority_stamp(&self) -> (r: Option<Stamp>) ensures r == self.first, { self.first }
    fn last_authority_stamp(&self) -> (r: Option<Stamp>) ensures r == self.last, { self.last }
    #[verifier::external_body]
    fn allows(&self, gate: &Gate) -> (r: bool)
        ensures r && self.first.is_some() && self.first == self.last
            ==> self.grants@.contains(gate.key),
    { unimplemented!() }
}
struct AuthorityPath<'a> { gate: &'a Gate, stamp: Stamp, parent: Option<&'a AuthorityPath<'a>> }
impl<'a> AuthorityPath<'a> {
    spec fn height(&self) -> nat decreases self,
    { match self.parent { None => 1, Some(p) => 1 + p.height() } }
    spec fn entries(&self) -> Set<(Stamp, int)> decreases self,
    {
        match self.parent {
            None => Set::empty().insert((self.stamp, self.gate.key)),
            Some(p) => p.entries().insert((self.stamp, self.gate.key)),
        }
    }
    spec fn valid_entry(entry: (Stamp, int), stamp: Stamp, cx: &Cx<'_>) -> bool {
        entry.0 == stamp && cx.grants@.contains(entry.1)
    }
'''


def generate(text):
    constructor = function(text, "fn new(gate: &'a Gate")
    signature_new = "fn new(gate: &'a Gate, stamp: Stamp, parent: Option<&'a Self>) -> Self"
    contract_new = """fn new(gate: &'a Gate, stamp: Stamp, parent: Option<&'a Self>) -> (result: Self)
        ensures result.entries() == match parent {
            None => Set::empty().insert((stamp, gate.key)),
            Some(p) => p.entries().insert((stamp, gate.key)),
        },
    """
    require(constructor.startswith(signature_new), 'Assurance condition failed: constructor.startswith(signature_new)')
    checked_constructor = constructor.replace(signature_new, contract_new, 1)
    require(checked_constructor.replace(contract_new, signature_new, 1) == constructor, 'Assurance condition failed: checked_constructor.replace(contract_new, signature_new, 1) == constructor')
    original = function(text, 'pub(crate) fn allows_access(&self, cx: &super::Access')
    signature = "pub(crate) fn allows_access(&self, cx: &super::Access) -> bool"
    require(original.startswith(signature), 'Assurance condition failed: original.startswith(signature)')
    contract = '''fn allows(&self, cx: &Cx<'_>) -> (allowed: bool)
        ensures allowed ==> cx.token && cx.first == Some(self.stamp) && cx.last == cx.first
            && forall |e:(Stamp,int)| #[trigger] self.entries().contains(e)
                ==> Self::valid_entry(e, self.stamp, cx),
    '''
    adapted = original.replace(signature, contract, 1)
    observations = (
        ('cx.authority_stamp() !=', 'cx.first_authority_stamp() !='),
        ('cx.authority_stamp() ==', 'cx.last_authority_stamp() =='),
    )
    for read, model in observations:
        require(adapted.count(read) <= 1, 'Ambiguous authority stamp read: ' + read)
        adapted = adapted.replace(read, model)
    require('cx.authority_stamp()' not in adapted, 'Unmodeled authority stamp read')
    loop = 'while next.is_some() {'
    invariant = '''while next.is_some()
            invariant
                cx.token, cx.first == Some(self.stamp),
                forall |e:(Stamp,int)| #[trigger] self.entries().contains(e)
                    && !match next { Some(p) => p.entries().contains(e), None => false }
                    ==> e.0 == self.stamp
                        && (cx.last == cx.first ==> cx.grants@.contains(e.1)),
            decreases match next { Some(p) => p.height(), None => 0 },
        {'''
    require(adapted.count(loop) == 1, 'Assurance condition failed: adapted.count(loop) == 1')
    adapted = adapted.replace(loop, invariant, 1)
    # The complete executable body must round-trip after removing the proof
    # annotations and restoring the real observer at both call sites.
    restored = adapted.replace(contract, signature, 1).replace(invariant, loop, 1)
    for read, model in observations:
        restored = restored.replace(model, read)
    require(restored == original, 'Assurance condition failed: restored == original')
    entry, checked_entry = entry_contract(text)
    return (SUPPORT + checked_constructor + '\n' + adapted + '\n' + checked_entry + '\n' + COMPOSITION + '\n}\n}\n',
            constructor + '\n' + original + '\n' + entry)


# Nested kernel scopes each run allows_entry on their own node, possibly at
# different times. Granted holds the (revision, gate) pairs some scope saw
# granted while it observed that revision. By induction over any finite chain:
# if every scope admitted, all nodes share the innermost revision and every
# gate was granted on it, which is what the full walk's contract guarantees.
COMPOSITION = '''
    spec fn entry_holds(&self, seen: Option<Stamp>, granted: Set<(Stamp, int)>) -> bool {
        seen == Some(self.stamp) && granted.contains((self.stamp, self.gate.key))
            && match self.parent { Some(p) => p.stamp == self.stamp, None => true }
    }
    spec fn chain_holds(&self, seen: spec_fn(nat) -> Option<Stamp>, granted: Set<(Stamp, int)>) -> bool
        decreases self,
    {
        self.entry_holds(seen(self.height()), granted)
            && match self.parent { Some(p) => p.chain_holds(seen, granted), None => true }
    }
    // An admitting allows_entry gives entry_holds for the pairs its observation granted.
    proof fn admitted_entry_holds(&self, cx: &Cx<'_>, granted: Set<(Stamp, int)>)
        requires cx.token && cx.first == Some(self.stamp) && cx.last == cx.first
            && cx.grants@.contains(self.gate.key)
            && match self.parent { Some(p) => p.stamp == self.stamp, None => true },
            forall |k: int| #[trigger] cx.grants@.contains(k) ==> granted.contains((self.stamp, k)),
        ensures self.entry_holds(cx.first, granted),
    {}
    proof fn nested_entries_give_the_walk(&self, seen: spec_fn(nat) -> Option<Stamp>, granted: Set<(Stamp, int)>)
        requires self.chain_holds(seen, granted),
        ensures forall |e: (Stamp, int)| #[trigger] self.entries().contains(e)
            ==> e.0 == self.stamp && granted.contains((self.stamp, e.1)),
        decreases self,
    {
        match self.parent {
            None => {}
            Some(p) => {
                p.nested_entries_give_the_walk(seen, granted);
                assert forall |e: (Stamp, int)| #[trigger] self.entries().contains(e)
                    implies e.0 == self.stamp && granted.contains((self.stamp, e.1)) by {
                    if e != (self.stamp, self.gate.key) {
                        assert(p.entries().contains(e));
                    }
                }
            }
        }
    }
'''


ENTRY_SIGNATURE = "pub(crate) fn allows_entry(&self, cx: &super::Access) -> bool"
# A kernel scope checks only its own node. Its ancestors are checked by their
# own live scopes, so this node must hold the gate on the observed revision and
# stay on the revision of its parent.
ENTRY_CONTRACT = '''fn allows_entry(&self, cx: &Cx<'_>) -> (allowed: bool)
        ensures allowed ==> cx.token && cx.first == Some(self.stamp) && cx.last == cx.first
            && cx.grants@.contains(self.gate.key)
            && match self.parent { Some(p) => p.stamp == self.stamp, None => true },
    '''


def entry_contract(text):
    original = function(text, ENTRY_SIGNATURE)
    adapted = original.replace(ENTRY_SIGNATURE, ENTRY_CONTRACT, 1)
    read = 'cx.authority_stamp() =='
    require(adapted.count(read) == 2, 'Entry check must observe the stamp before and after its gate')
    first = adapted.index(read)
    adapted = adapted[:first] + 'cx.first_authority_stamp() ==' + adapted[first + len(read):]
    adapted = adapted.replace(read, 'cx.last_authority_stamp() ==', 1)
    require('cx.authority_stamp()' not in adapted, 'Unmodeled authority stamp read')
    restored = adapted.replace(ENTRY_CONTRACT, ENTRY_SIGNATURE, 1)
    restored = restored.replace('cx.first_authority_stamp() ==', read).replace('cx.last_authority_stamp() ==', read)
    require(restored == original, 'Assurance condition failed: entry body round-trip')
    return original, adapted


def verify(source, output, verus):
    generated, original = generate(source.read_text())
    output.write_text(generated)
    command = [str(verus), '--crate-type=lib', str(output)]
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    output.with_suffix('.log').write_text(result.stdout + result.stderr)
    return result, original, command


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', type=Path, default=ROOT / 'crates/fairing/src/access/mediation.rs')
    args = parser.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    receipt = OUT / 'path-proof.json'
    receipt.unlink(missing_ok=True)
    paths = [args.source, *(ROOT / p for p in PATH_INPUTS[1:])]
    def hashes():
        return {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    before = hashes()
    verus = Path(os.environ['VERUS']) if 'VERUS' in os.environ else install.tool('verus')
    result, body, command = verify(args.source, OUT / 'authority-path.rs', verus)
    if result.returncode:
        raise SystemExit((result.stdout + result.stderr)[-12000:])
    source = args.source.read_text()
    controls = []
    for label, old, new in [
        ('omit-parent-at-construction', '            parent,', '            parent: None,'),
        ('skip-ancestor', 'next = path.parent;', 'next = None;'),
        ('omit-grant', 'path.stamp != self.stamp || !cx.allows(path.gate)', 'path.stamp != self.stamp'),
        ('omit-ancestor-revision', 'path.stamp != self.stamp || !cx.allows(path.gate)', '!cx.allows(path.gate)'),
        ('omit-token-mode', '!cx.uses_session_tokens() || cx.authority_stamp() != Some(self.stamp)', 'cx.authority_stamp() != Some(self.stamp)'),
        ('omit-first-path-observation', '!cx.uses_session_tokens() || cx.authority_stamp() != Some(self.stamp)', '!cx.uses_session_tokens()'),
        ('omit-last-path-observation', '        cx.authority_stamp() == Some(self.stamp)', '        true'),
        ('entry-omit-parent-link', 'Some(parent) => parent.stamp == self.stamp,', 'Some(_) => true,'),
        ('entry-omit-token-mode', '&& cx.uses_session_tokens()', '&& true'),
        ('entry-omit-gate', '&& cx.allows(self.gate)', '&& true'),
        # The observation stays in place so the generator still maps both reads;
        # only its verdict is discarded.
        ('entry-ignore-first-observation', '&& cx.authority_stamp() == Some(self.stamp)\n            && cx.allows', '&& (cx.authority_stamp() == Some(self.stamp) || true)\n            && cx.allows'),
        ('entry-ignore-last-observation', 'cx.allows(self.gate)\n            && cx.authority_stamp() == Some(self.stamp)', 'cx.allows(self.gate)\n            && (cx.authority_stamp() == Some(self.stamp) || true)'),
    ]:
        # Target the production function under proof. Other permission walks
        # may legitimately have the same traversal statement.
        marker = ("fn new(gate: &'a Gate" if label == 'omit-parent-at-construction'
                  else ENTRY_SIGNATURE if label.startswith('entry-')
                  else 'pub(crate) fn allows_access(&self, cx: &super::Access')
        body_to_mutate = function(source, marker)
        require(source.count(body_to_mutate) == 1 and body_to_mutate.count(old) == 1,
                f'Control no longer names one statement in its production function: {label}')
        mutant = OUT / (label + '-source.rs')
        mutant.write_text(source.replace(body_to_mutate, body_to_mutate.replace(old, new, 1), 1))
        result, _, _ = verify(mutant, OUT / (label + '.rs'), verus)
        diagnostic = result.stdout + result.stderr
        require(result.returncode and ('postcondition not satisfied' in diagnostic or 'invariant not satisfied' in diagnostic), 'Control did not fail a proof obligation: ' + label)
        controls.append({'case': label, 'status': 'proof-obligation-rejected'})
    # The composition lemma must depend on each premise it states.
    generated = (OUT / 'authority-path.rs').read_text()
    for label, old, new in [
        ('composition-without-parent-link',
         '&& match self.parent { Some(p) => p.stamp == self.stamp, None => true }\n    }\n    spec fn chain_holds',
         '\n    }\n    spec fn chain_holds'),
        ('composition-without-gate',
         'seen == Some(self.stamp) && granted.contains((self.stamp, self.gate.key))', 'seen == Some(self.stamp)'),
        ('composition-without-ancestors',
         '&& match self.parent { Some(p) => p.chain_holds(seen, granted), None => true }', ''),
    ]:
        require(generated.count(old) == 1, 'Composition control no longer names one premise: ' + label)
        mutant = OUT / (label + '.rs')
        mutant.write_text(generated.replace(old, new, 1))
        result = subprocess.run([str(verus), '--crate-type=lib', str(mutant)], cwd=ROOT, capture_output=True, text=True)
        diagnostic = result.stdout + result.stderr
        mutant.with_suffix('.log').write_text(diagnostic)
        # A proof obligation, not a parse or type error, must reject the mutant.
        failed = re.search(r'verification results:: \d+ verified, ([1-9]\d*) errors', diagnostic)
        require(result.returncode and failed is not None and any(kind in diagnostic for kind in
                ('postcondition not satisfied', 'precondition not satisfied', 'assertion failed')),
                'Composition control did not fail a proof obligation: ' + label)
        controls.append({'case': label, 'status': 'proof-obligation-rejected'})
    require(hashes() == before, 'Proof sources changed during verification')
    report = {'status': 'unbounded-production-path-verified', 'inputs': before,
        'production_body_sha256': hashlib.sha256(body.encode()).hexdigest(), 'command': command,
        'controls': controls, 'property': 'For any finite borrowed ancestor chain, admission requires both observations to equal the path stamp, token mode, and every entry to be granted. A scope entry check requires the same of its own node and the stamp of its parent, and for any finite chain the admitted entry checks of all its nodes give the walk guarantee.',
        'assumptions': 'Matching live stamps imply that successful gate checks within that interval refer to one grant set. Grant identities model normalized strings. Standard Rust borrowing and Option semantics apply. Concrete atomic executions and policy behavior have separate evidence.',
        'role': 'kernel-path-contract'}
    receipt.write_text(json.dumps(report, indent=2) + '\n')
    print(report['status'], '(arbitrary finite depth; semantic mutation controls rejected)')


if __name__ == '__main__':
    main()
