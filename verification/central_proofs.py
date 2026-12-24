#!/usr/bin/env python3
"""Check the exact common admission kernel and the unbounded ancestor walk."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

import install
from validation import KERNEL_INPUTS, require
sys.path.insert(0, str(Path(__file__).resolve().parent / 'verus'))
from mediation_path import function

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'target/assurance/central-mediation'
SUPPORT = '''#![allow(dead_code)]
use std::cell::Cell;
#[path = "@DISPATCH@"] mod protected_dispatch;
type Stamp = (u64,u64);
#[derive(Clone)] struct Gate { key: u64 }
struct Cx<'a> {
    token: bool, strict: bool, grant: bool, stamp: Option<Stamp>, parent_allowed: bool,
    path: Option<&'a AuthorityPath<'a>>, resource_entries: &'a Cell<u8>,
}
impl<'a> Cx<'a> {
    fn security(&self) -> fairing_widgets::kernel::SecurityContext<'static> {
        fairing_widgets::kernel::security()
    }
    fn token_mode(&self) -> bool { self.token }
    fn requires_mediation(&self) -> bool { self.strict }
    fn allows_gate(&self, _: &Gate) -> bool { self.grant }
    fn authority_stamp(&self) -> Option<Stamp> { self.stamp }
    fn authority_path(&self) -> Option<&'a AuthorityPath<'a>> { self.path }
    fn with_protected_resources<R>(&mut self, path: &AuthorityPath<'_>, operation: fairing_widgets::kernel::Callback<impl FnOnce(&mut Cx<'_>) -> R>) -> Option<R> {
        self.resource_entries.set(self.resource_entries.get()+1);
        let mut scoped = Cx { token: self.token, strict: self.strict, grant: self.grant,
            stamp: self.stamp, parent_allowed: self.parent_allowed, path: Some(path), resource_entries: self.resource_entries };
        operation.call1(self.security(), &mut scoped)
    }
}
struct AuthorityPath<'a> { gate: &'a Gate, stamp: Stamp, parent: Option<&'a AuthorityPath<'a>> }
impl AuthorityPath<'_> {
    // Summary of the separately verified arbitrary ancestor walk under a stable
    // observation contract. The inherited prefix is not enumerated here.
    fn allows(&self, cx: &Cx<'_>) -> bool {
        cx.token && cx.stamp == Some(self.stamp) && cx.grant && cx.parent_allowed
    }
}
'''
CARRIER_CLIENT = r"""
#[derive(Clone)] enum Requirement { Legacy, Required(Gate) }
@REQUIREMENT@
trait Permission {}
impl Permission for u8 {}
struct PermissionBinding<P:Permission> { gate:Gate, marker:std::marker::PhantomData<P> }
impl<P:Permission> PermissionBinding<P> { fn into_gate(self)->Gate { self.gate } }
struct Callback<T: ?Sized> { body: Box<T>, requirement: Requirement }
impl<T: ?Sized> Callback<T> { @SELECTOR@ @BINDING@ }
#[kani::proof]
fn every_payload_selector_uses_its_own_requirement() {
 let resources=Cell::new(0u8);let stamp:Stamp=kani::any();let key:u64=kani::any();let original_key:u64=kani::any();
 let legacy:bool=kani::any();let value:u64=kani::any();
 let mut carrier=Callback{body:Box::new(value),requirement:if legacy{Requirement::Legacy}else{Requirement::Required(Gate{key:original_key})}};
 let bind:bool=kani::any();
 if bind { carrier=carrier.required(PermissionBinding{gate:Gate{key},marker:std::marker::PhantomData::<u8>}); }
 let legacy=legacy && !bind;
 let key=if bind{key}else{original_key};
 let mut cx=Cx{token:kani::any(),strict:kani::any(),grant:kani::any(),stamp:if kani::any(){Some(stamp)}else{None},parent_allowed:kani::any(),path:None,resource_entries:&resources};
 let current=fairing_widgets::kernel::sample();
 let allowed=current && if legacy{!cx.strict}else{cx.token && cx.grant && cx.stamp.is_some() && cx.parent_allowed};
 let before:u64=kani::any();let mut effect=before;let mut entered=false;
 let result=carrier.invoke(&mut cx,fairing_widgets::kernel::Callback::new(|body:&mut u64,scoped:&mut Cx<'_>|{
  entered=true;effect=*body;
  assert!(legacy || scoped.authority_path().is_some_and(|path|path.gate.key==key),"payload requirement identity changed");
  *body
 }));
 assert_eq!(entered,allowed,"payload selector bypassed its requirement");
 assert_eq!(result,if allowed{Some(value)}else{None},"payload selector exposed a denied result");
 assert_eq!(effect,if allowed{value}else{before},"payload selector exposed a denied effect");
}
"""

CLIENT = '''
#[kani::proof]
fn common_admission_is_necessary_for_every_operation() {
    let class: u8 = kani::any(); kani::assume(class < 3);
    let current: Stamp = kani::any(); let expected_stamp: Stamp = kani::any();
    let has_session: bool = kani::any(); let has_parent: bool = kani::any();
    let parent_gate = Gate { key: 1 }; let gate = Gate { key: 2 };
    let parent = AuthorityPath::new(&parent_gate, current, None);
    let resources = Cell::new(0u8);
    let mut cx = Cx { token: kani::any(), strict: kani::any(), grant: kani::any(),
        stamp: if has_session { Some(current) } else { None },
        parent_allowed: !has_parent || kani::any(),
        path: if has_parent { Some(&parent) } else { None }, resource_entries: &resources };
    let issued = if class == 0 { !cx.strict }
        else { cx.token && has_session && cx.grant && cx.parent_allowed && (class == 1 || expected_stamp == current) };
    let current_scope=fairing_widgets::kernel::sample();
    let expected=issued && current_scope;
    let before: u64 = kani::any(); let secret: u64 = kani::any();
    let mut effect = before; let mut entries = 0u8; let mut inherited = false;
    let operation = |scoped: &mut Cx<'_>| {
        entries += 1; effect = secret;
        inherited = scoped.authority_path().is_some_and(|path| path.gate.key == gate.key
            && path.stamp == current && path.parent.is_some() == has_parent
            && path.parent.is_none_or(|parent| parent.gate.key == parent_gate.key));
        secret
    };
    let result = match class {
        0 => invoke(Admission::Legacy, &mut cx, operation),
        1 => invoke(Admission::Gate(&gate), &mut cx, operation),
        _ => invoke_requirement(&gate, expected_stamp, &mut cx, operation),
    };
    assert_eq!(entries, u8::from(expected), "common admission was bypassed or duplicated");
    assert_eq!(result, if expected { Some(secret) } else { None }, "denied dispatch exposed a result");
    assert_eq!(effect, if expected { secret } else { before }, "denied dispatch produced an effect");
    assert_eq!(resources.get(), u8::from(issued && class != 0), "protected resources were bypassed");
    assert!(!expected || class == 0 || inherited, "ancestor context was not inherited");
}
'''

PATH_CLIENT = '''
mod changing_authority {
    use std::cell::Cell;
    type Stamp = (u64, u64);
    struct Gate(usize);
    struct Cx<'a> {
        token: bool,
        first: Option<Stamp>,
        last: Option<Stamp>,
        grants: &'a [bool],
        observed: Cell<bool>,
    }
    impl Cx<'_> {
        fn uses_session_tokens(&self) -> bool { self.token }
        fn authority_stamp(&self) -> Option<Stamp> {
            if self.observed.replace(true) { self.last } else { self.first }
        }
        fn allows(&self, gate: &Gate) -> bool { self.grants[gate.0] }
    }
    struct AuthorityPath<'a> {
        gate: &'a Gate, stamp: Stamp, parent: Option<&'a AuthorityPath<'a>>,
    }
    impl<'a> AuthorityPath<'a> {
        @CONSTRUCTOR@
        @WALK@
        @ENTRY@
    }

    // Each kernel scope checks only its own node, and the kernel asks every
    // live scope on each call. Under one stable observation the conjunction of
    // the nested scope checks must equal the full walk from the innermost node.
    #[kani::proof]
    #[kani::unwind(5)]
    fn nested_scope_checks_equal_the_full_walk() {
        let grants: [bool; 3] = kani::any();
        let token: bool = kani::any();
        let observed: Option<Stamp> = kani::any();
        let stamps: [Stamp; 3] = kani::any();
        let gates = [Gate(0), Gate(1), Gate(2)];
        let root = AuthorityPath::new(&gates[0], stamps[0], None);
        let middle = AuthorityPath::new(&gates[1], stamps[1], Some(&root));
        let leaf = AuthorityPath::new(&gates[2], stamps[2], Some(&middle));
        let stable = || Cx { token, first: observed, last: observed, grants: &grants, observed: Cell::new(false) };
        let scopes = [root.allows_entry(&stable()), middle.allows_entry(&stable()), leaf.allows_entry(&stable())];
        assert_eq!(scopes[0], root.allows_access(&stable()), "a root scope check differs from its walk");
        assert_eq!(scopes[0] && scopes[1], middle.allows_access(&stable()), "nested scope checks differ from the walk");
        assert_eq!(scopes[0] && scopes[1] && scopes[2], leaf.allows_access(&stable()),
            "nested scope checks differ from the walk");
        // The kernel asks the scopes one after another, so a publication can fall
        // between them. Admitting all of them must still mean one revision.
        let seen: [Option<Stamp>; 3] = kani::any();
        let at = |i: usize| Cx { token, first: seen[i], last: seen[i], grants: &grants, observed: Cell::new(false) };
        let mixed = root.allows_entry(&at(0)) && middle.allows_entry(&at(1)) && leaf.allows_entry(&at(2));
        assert!(!mixed || seen == [Some(stamps[2]); 3] && leaf.allows_access(&at(2)),
            "nested scope checks accepted mixed revisions");
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn path_requires_a_fresh_authority_observation_after_all_gates() {
        let stamp: Stamp = kani::any();
        let parent_stamp: Stamp = kani::any();
        let grants: [bool; 2] = kani::any();
        let token: bool = kani::any();
        let first: Option<Stamp> = if kani::any() { Some(stamp) } else { kani::any() };
        let last: Option<Stamp> = if kani::any() { Some(stamp) } else { kani::any() };
        let cx = Cx { token, first, last, grants: &grants, observed: Cell::new(false) };
        let parent = AuthorityPath::new(&Gate(0), parent_stamp, None);
        let has_parent: bool = kani::any();
        let path = AuthorityPath::new(&Gate(1), stamp, has_parent.then_some(&parent));
        let expected = token && first == Some(stamp) && grants[1]
            && (!has_parent || parent_stamp == stamp && grants[0]) && last == Some(stamp);
        assert_eq!(path.allows_access(&cx), expected, "path accepted a stale final authority observation");
    }
}
'''


ONCE_CLIENT = r"""
mod once_client {
 use super::{Cx, Gate, AuthorityPath, Stamp, Cell};
 trait PermissionValue {}
 impl PermissionValue for u8 {}
 @BINDING_TYPE@
 impl<P:PermissionValue> PermissionBinding<P> { @BIND_ONCE@ }
 @ONCE_TYPE@
 @EXECUTE@
 #[path="@ACTION@"] mod action;
 struct TestAction<'a>(&'a Cell<u8>, u64, u64);
 impl action::OnceAction for TestAction<'_> {
    type Output = u64;
    fn perform(call: action::AdmittedOnce<'_, '_, Self>) -> u64 {
        let (Self(entries, expected, value), cx) = call.into_parts();
        entries.set(entries.get()+1);
        assert!(cx.path.is_some_and(|p|p.gate.key==expected && Some(p.stamp)==cx.stamp),
                "once invoked with a detached requirement");
        value
    }
 }
 #[kani::proof]
 fn each_bound_invocation_checks_live_authority() {
    let key:u64=kani::any(); let value:u64=kani::any();
    let binding=PermissionBinding{gate:Gate{key},required:0u8};
    let calls=Cell::new(0u8); let scopes=Cell::new(0u8);
    let first=binding.bind_action(TestAction(&calls,key,value));
    let second=binding.bind_action(TestAction(&calls,key,!value));
    let stamp:Stamp=kani::any();
    let parent_gate=Gate{key:kani::any()};
    let parent=AuthorityPath::new(&parent_gate,stamp,None);
    let mut cx=Cx{token:kani::any(), strict:kani::any(), grant:kani::any(),
        stamp:if kani::any(){Some(stamp)}else{None},parent_allowed:kani::any(),
        path:Some(&parent),resource_entries:&scopes};
    let issued=cx.token && cx.grant && cx.stamp.is_some() && cx.parent_allowed;
    let allow=super::fairing_widgets::kernel::sample() && issued;
    let result=first.execute(&mut cx);
    assert_eq!(calls.get(),u8::from(allow),"once entry count disagrees with live policy");
    assert_eq!(result,allow.then_some(value),"once result disagrees with live policy");
    cx.token=kani::any();cx.grant=kani::any();cx.parent_allowed=kani::any();
    cx.stamp=if kani::any(){Some(stamp)}else{None};
    let renewed=cx.token && cx.grant && cx.stamp.is_some() && cx.parent_allowed;
    let again=super::fairing_widgets::kernel::sample() && renewed;
    let result=second.execute(&mut cx);
    assert_eq!(calls.get(),u8::from(allow)+u8::from(again),"once reused an earlier decision");
    assert_eq!(result,again.then_some(!value),"once exposed a denied result");
    assert_eq!(scopes.get(),u8::from(issued)+u8::from(renewed),"once escaped resource isolation");
 }
}
"""

def once_client(text):
    p = (ROOT/'crates/fairing/src/access/protected.rs').read_text()
    carrier = function(p, "pub struct AuthorizedFnOnce<").replace(" : F {", " {")
    return (function(text, 'fn invoke_gate<R>(') + ONCE_CLIENT
            .replace('@BINDING_TYPE@',function(p,'pub struct PermissionBinding<'))
            .replace('@BIND_ONCE@',function(p,'pub fn bind_once<'))
            .replace('@ONCE_TYPE@',carrier)
            .replace('@EXECUTE@',function(p,"impl<F> AuthorizedFnOnce<"))
            .replace('@ACTION@',str(ROOT/'crates/fairing/src/access/once.rs')))


def generate(text, path):
    enum_start = text.index("enum Admission<'a>")
    enum_end = text.index('\n}', enum_start) + 2
    admission = function(text[text.index("impl Admission<'_>"):], 'fn allows(&self, cx: &Cx')
    invoke = function(text, 'fn invoke<R>(')
    source = SUPPORT.replace('@DISPATCH@', str(ROOT / 'crates/fairing/src/access/protected_dispatch.rs'))
    # Include the deployed Callback, dispatcher and policy walk. The TLS
    # interface supplies a stable scope here. The separate scoped harness
    # varies its decisions, absence, reentrancy and inherited policies.
    import widget_proof
    widget = widget_proof.generate().split('#[kani::proof]')[0]
    # Keep one stable identity for the duration of the harness.
    widget = widget.replace("static BOUND: Policy<'static> = const { Policy { check: &|| LIVE.get() } };",
        "static BOUND: &'static Policy<'static> = Box::leak(Box::new(Policy::new(&|| LIVE.get())));")
    source += widget.replace('mod controls {', 'mod fairing_widgets { pub mod kernel {').replace(
        'controls::SecurityContext','fairing_widgets::kernel::SecurityContext').replace(
        'use super::egui;', 'use crate::egui;') + '''
        pub fn sample()->bool {
            let child:bool=kani::any();
            let parent:bool=kani::any();
            LIVE.set(child);
            PARENT.set(parent);
            child && parent
        }
        pub fn security()->SecurityContext<'static>{ BOUND.with(|policy|(*policy).context().security()) }
    }}
    '''
    constructor = function(text, "fn new(gate: &'a Gate")
    source += "impl<'a> AuthorityPath<'a> {\n" + constructor + '\n}\n'
    source += text[enum_start:enum_end] + "\nimpl Admission<'_> {\n" + admission + '\n}\n' + invoke + '\n'
    source += function(text, 'fn invoke_bound<R>(') + '\n' + function(text, 'pub(crate) fn invoke_requirement<R>(') + '\n' + CLIENT + CARRIER_CLIENT.replace('@REQUIREMENT@', 'impl Requirement { '+function(text[text.index('impl Requirement {'):], 'fn admission(')+' }').replace('@SELECTOR@',function((ROOT/'crates/fairing/src/access/mediation/execution.rs').read_text().split('impl<T: ?Sized> Callback<T>')[1], 'fn invoke<R>(')).replace('@BINDING@',function((ROOT/'crates/fairing/src/access/mediation/contract.rs').read_text(),'pub(crate) fn required<P:'))
    source += once_client(text)
    source += PATH_CLIENT.replace('@CONSTRUCTOR@', constructor).replace(
        '@WALK@', function(text, 'pub(crate) fn allows_access(&self, cx: &super::Access').replace('&super::Access', "&Cx<'_>")).replace(
        '@ENTRY@', function(text, 'pub(crate) fn allows_entry(&self, cx: &super::Access').replace('&super::Access', "&Cx<'_>"))
    path.write_text(source)
    return path


def execute(path, env, kani):
    result = subprocess.run([str(kani), str(path)], cwd=ROOT, env=env, capture_output=True, text=True)
    path.with_suffix('.log').write_text(result.stdout + result.stderr)
    return result


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    receipt = OUT / 'kernel-proof.json'; receipt.unlink(missing_ok=True)
    paths = [ROOT / p for p in KERNEL_INPUTS]
    def hashes(): return {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
    before = hashes()
    subprocess.run([sys.executable, ROOT / 'verification/verus/mediation_path.py'], cwd=ROOT, check=True)
    subprocess.run([sys.executable, ROOT / 'verification/verus/scope_chain.py'], cwd=ROOT, check=True)
    channel = install.PINS['kani_toolchain']
    sysroot = Path(subprocess.check_output(['rustup', 'run', channel, 'rustc', '--print', 'sysroot'], text=True).strip())
    kani = install.tool('kani')
    env = dict(os.environ, RUSTUP_TOOLCHAIN=channel)
    env['PATH'] = str(kani.parent) + os.pathsep + env.get('PATH', '')
    env['LD_LIBRARY_PATH'] = os.pathsep.join([str(sysroot / 'lib'), env.get('LD_LIBRARY_PATH', '')])
    source = paths[0].read_text()
    result = execute(generate(source, OUT / 'kernel.rs'), env, kani)
    if result.returncode or '5 successfully verified harnesses, 0 failures, 5 total' not in result.stdout + result.stderr:
        raise SystemExit((result.stdout + result.stderr)[-12000:])
    import policy_boundary
    controls = policy_boundary.prove(OUT, lambda path: execute(path, env, kani))
    # The credential kernel keeps its own receipt: it exists only in the settings build.
    import credential_writes
    credential_writes.prove(lambda path: execute(path, env, kani))
    import setting_writes
    setting_writes.prove(lambda path: execute(path, env, kani))
    for name, replacement, marker in [
        ('unchecked-once', 'Some((self.operation)(cx))', 'once invoked with a detached requirement'),
        ('disabled-once', 'None', 'once entry count disagrees with live policy'),
    ]:
        body = (OUT / 'kernel.rs').read_text()
        call = 'super::invoke_gate(self.gate, cx, self.operation)'
        require(body.count(call) == 1, 'Missing actual AuthorizedFnOnce dispatcher')
        mutant = OUT / (name + '.rs')
        mutant.write_text(body.replace(call, replacement))
        rejected = execute(mutant, env, kani)
        failures = re.findall(r'Status: FAILURE\n\s*- Description: ([^\n]*)', rejected.stdout + rejected.stderr)
        require(rejected.returncode and any(f.strip('"') == marker for f in failures),
                'Unconfirmed once mutation: ' + name + str(failures)[:500])
        controls.append({'case': name, 'status':'security-assertion-rejected'})
    import widget_proof
    widget_proof.check(OUT, lambda path: execute(path, env, kani))
    controls.extend({'case': case, 'status': 'security-assertion-rejected'}
                    for case in ('layout-revocation', 'widget-bypass', 'scope-absent', 'scope-swapped', 'scope-parent', 'scope-reentry'))
    for label, old, new, assertion in [
        ('bypass-admission', 'let allowed = admission.allows(cx);', 'let allowed = true;', 'common admission was bypassed or duplicated'),
        ('legacy-in-protected-mode', 'Self::Legacy => !cx.requires_mediation(),', 'Self::Legacy => true,', 'common admission was bypassed or duplicated'),
        ('skip-resource-isolation', 'cx.with_protected_resources(path, fairing_widgets::kernel::Callback::new(operation))', 'Some(operation(cx))', 'protected resources were bypassed'),
        ('discard-parent-at-entry', 'AuthorityPath::new(gate, stamp, cx.authority_path())', 'AuthorityPath::new(gate, stamp, None)', 'ancestor context was not inherited'),
        ('omit-final-path-observation', '        cx.authority_stamp() == Some(self.stamp)', '        true', 'path accepted a stale final authority observation'),
        ('scope-entry-ignores-parent-revision', 'Some(parent) => parent.stamp == self.stamp,', 'Some(_) => true,', 'nested scope checks accepted mixed revisions'),
        ('scope-entry-ignores-gate', '            && cx.allows(self.gate)\n', '\n', 'nested scope checks differ from the walk'),
    ]:
        require(source.count(old) == 1, 'Assurance condition failed: source.count(old) == 1')
        result = execute(generate(source.replace(old, new, 1), OUT / (label + '-kani.rs')), env, kani)
        content = result.stdout + result.stderr
        # The security assertion itself must be FAILURE, not merely mentioned in
        # a proof summary after an unrelated failure/undetermined result.
        failed = re.findall(r'Status: FAILURE\n\s*- Description: ([^\n]*)', content)
        require(result.returncode and any(text.strip('"') == assertion for text in failed), 'Mutation did not fail its security assertion: ' + label)
        controls.append({'case': label, 'status': 'security-assertion-rejected'})
    require(before == hashes(), 'Proof inputs changed during checking')
    receipt.write_text(json.dumps({'status': 'shared-production-admission-kernel-verified', 'inputs': before, 'controls': controls,
        'assumptions': 'Policy answers, token snapshots and credential currency are observations. Gate identity and queued all-gates checks use separate source bindings. Cx methods satisfy their observation and invocation-resource contracts. The ancestor walk uses separate Verus depth and Kani changing-observation contracts, the latter with up to two gates. Under one stable observation, the per-node scope checks of a three-node chain conjoin to the full walk at every depth; with a separate observation per scope, admitting all of them still requires one revision; the unbounded composition, the kernel walk at any depth and the scope-stack invariant are separate Verus obligations (mediation_path.py, scope_chain.py) tied to code by MIR pins. Kernel source bodies and branch predicates are unchanged. Widget dispatch assumes a live Boolean policy observer. Concrete Cx resource storage, full atomic trace refinement and whole-library routing are separate obligations.',
        'role': 'kernel-contract'}, indent=2) + '\n')
    print('shared-production-admission-kernel-verified (semantic mutation controls rejected)')


if __name__ == '__main__': main()
