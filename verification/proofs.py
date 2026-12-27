#!/usr/bin/env python3
"""Run source-bound component proofs and require both verifiers to reject a broken acknowledgement check."""
from concurrent.futures import Future, ThreadPoolExecutor
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import sys

import install

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target/assurance/proofs"
OUT.mkdir(parents=True, exist_ok=True)
pool = ThreadPoolExecutor(3)


def execute(name, command, env, expected_failure=False, marker=""):
    """Run one proof or control. Kani's controls are the slow ones and stand alone: they go to `pool`."""
    if expected_failure and command[0] == kani:
        return pool.submit(run, name, command, env, expected_failure, marker)
    return run(name, command, env, expected_failure, marker)


def run(name, command, env, expected_failure, marker):
    log = OUT / (name + ".log")
    with log.open("w") as output:
        result = subprocess.run(list(map(str, command)), cwd=ROOT, env=env, stdout=output, stderr=subprocess.STDOUT)
    content = log.read_text()
    if expected_failure:
        if result.returncode == 0 or marker not in content:
            raise SystemExit(f"Negative control did not fail semantically: {log}")
        if name in BOUND or command[0] == kani or name.startswith("verus-"):
            broken = broke(content)
            if name not in BOUND or broken != BOUND[name]:
                raise SystemExit(f"Negative control {name} broke {broken}, not the property it is bound to: {log}")
    elif result.returncode:
        print(content[-12000:], file=sys.stderr)
        raise SystemExit(f"Proof failed: {log}")
    elif UNREACHED.search(content):
        # An assertion no path reaches proves nothing, whatever the verdict says.
        raise SystemExit(f"Proof passed with an assertion it never reached: {log}")
    print(f"{name}: {'rejected contract violation' if expected_failure else 'verified'}", flush=True)
    return {"name": name, "exit_code": result.returncode, "expected_failure": expected_failure, "log": str(log)}


def broke(content):
    """The named properties a refused control broke: Kani's failed harnesses, or the
    functions whose contract Verus could not prove."""
    failed = set(re.findall(r"Verification failed for - (\S+)", content))
    for found in re.finditer(r"^error: (?!aborting)[^\n]*\n\s*--> ([^\n:]+):(\d+):\d+", content, re.M):
        lines = Path(found.group(1)).read_text().split("\n")[:int(found.group(2))]
        owner = next((m.group(1) for m in (re.search(r"\bfn\s+(\w+)", line) for line in reversed(lines)) if m), "?")
        failed.add(owner)
    return sorted(failed)


BOUND = json.loads((ROOT / "verification/control-bindings.json").read_text())["controls"]


def hashes(paths):
    return {str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest() for path in paths}


DRIVER = [ROOT / "verification" / name for name in ("proofs.py", "tools.json", "install.py", "control-bindings.json")]
UNREACHED = re.compile(r'Status: UNREACHABLE\n\t - Description: "assertion failed')
receipts = {}
for stale in OUT.glob("*-receipt.json"):
    # A receipt is this run's or nobody's: one left by an earlier run would outlive a failure.
    stale.unlink()


def receipt(name, paths, before=None):
    """Note what was proved. It is written only after every control has been refused."""
    inputs = hashes(paths)
    if before is not None and before != inputs:
        raise SystemExit("Proof inputs changed during verification: " + name)
    receipts[name] = inputs


verus = install.tool("verus")
kani = install.tool("kani")
environment = dict(os.environ, VERUS=str(verus))
results = [execute("verus", [sys.executable, ROOT / "verification/verus/prove.py"], environment)]
sysroot = subprocess.check_output(["rustup", "run", install.PINS["kani_toolchain"], "rustc", "--print", "sysroot"], text=True).strip()
kani_env = dict(os.environ, RUSTUP_TOOLCHAIN=install.PINS["kani_toolchain"])
kani_env["PATH"] = str(kani.parent) + os.pathsep + kani_env.get("PATH", "")
kani_env["LD_LIBRARY_PATH"] = os.pathsep.join(path for path in [str(Path(sysroot) / "lib"), kani_env.get("LD_LIBRARY_PATH", "")] if path)
results.append(execute("kani", [kani, ROOT / "verification/kani.rs"], kani_env))
results.append(execute("verus-access", [sys.executable, ROOT / "verification/verus/access.py"], environment))
results.append(execute("kani-access", [kani, ROOT / "verification/kani_access.rs"], kani_env))
results.append(execute("verus-memory", [sys.executable, ROOT / "verification/verus/memory.py"], environment))
results.append(execute("kani-memory", [kani, ROOT / "verification/kani_memory.rs"], kani_env))
results.append(execute("verus-display", [sys.executable, ROOT / "verification/verus/display.py"], environment))
results.append(execute("verus-input", [sys.executable, ROOT / "verification/verus/input.py"], environment))
results.append(execute("kani-input", [kani, ROOT / "verification/kani_input.rs"], kani_env))
back_checked_source = ROOT / "crates/fairing/src/shell/back_route.rs"
back_digest = hashlib.sha256(back_checked_source.read_bytes()).hexdigest()
results.append(execute("verus-back", [sys.executable, ROOT / "verification/verus/back.py"], environment))
results.append(execute("kani-back", [kani, ROOT / "verification/kani_back.rs"], kani_env))
if hashlib.sha256(back_checked_source.read_bytes()).hexdigest() != back_digest:
    raise SystemExit("Back source changed while proofs were running")
from joint_state import AUTH_TEMPLATE, inputs as joint_inputs

joint_before = hashes(joint_inputs())
results.append(execute("joint-state", [sys.executable, ROOT / "verification/joint_state.py"], dict(kani_env, KANI=str(kani))))
receipt("joint-state", joint_inputs(), joint_before)
auth_before = hashes(joint_inputs(AUTH_TEMPLATE))
results.append(execute("auth-shell", [sys.executable, ROOT / "verification/joint_state.py", "--auth"], dict(kani_env, KANI=str(kani))))
receipt("auth-shell", joint_inputs(AUTH_TEMPLATE), auth_before)
receipt("back", [back_checked_source, ROOT / "verification/kani_back.rs", ROOT / "verification/verus/back.py"])
interaction_source = ROOT / "crates/fairing-widgets/src/interaction/rules.rs"
interaction_digest = hashlib.sha256(interaction_source.read_bytes()).hexdigest()
results.append(execute("verus-interaction", [sys.executable, ROOT / "verification/verus/interaction.py"], environment))
results.append(execute("kani-interaction", [kani, ROOT / "verification/kani_interaction.rs"], kani_env))
if hashlib.sha256(interaction_source.read_bytes()).hexdigest() != interaction_digest:
    raise SystemExit("Interaction source changed while proofs were running")
receipt("interaction", [interaction_source, ROOT / "verification/kani_interaction.rs", ROOT / "verification/verus/interaction.py"])

concrete_source = ROOT / "crates/fairing-widgets/src/interaction/concrete.rs"
concrete_inputs = [concrete_source, interaction_source, ROOT / "verification/kani_concrete.rs",
                   ROOT / "verification/verus/concrete.py", ROOT / "verification/verus/interaction.py",
                   ROOT / "verification/state-schema.json"]
concrete_before = hashes(concrete_inputs)
results.append(execute("verus-concrete", [sys.executable, ROOT / "verification/verus/concrete.py"], environment))
results.append(execute("kani-concrete", [kani, ROOT / "verification/kani_concrete.rs"], kani_env))
receipt("concrete", concrete_inputs, concrete_before)


# Split session capabilities: exact executable decisions plus independent contracts.
from session_bindings import audit as audit_sessions, inputs as session_inputs

audit_sessions()
session_before = hashes(session_inputs())
results.append(execute("verus-session", [sys.executable, ROOT / "verification/verus/session.py"], environment))
results.append(execute("kani-session", [kani, ROOT / "verification/kani_session.rs"], kani_env))
results.append(execute("session-capability-types", ["cargo", "test", "--locked", "-p", "fairing", "--no-default-features", "--doc", "access::session::"], environment))
if "test result: ok. 5 passed;" not in (OUT / "session-capability-types.log").read_text():
    raise SystemExit("Expected one positive and four compile-fail session capability clients")
receipt("session", session_inputs(), session_before)

for name, generated, before, after, marker in [
    ("challenge-identity-reuse", "verus-access.rs",
     "b.last_issued > a.last_issued", "b.last_issued >= a.last_issued", "failed this postcondition"),
    ("session-store-in-even-epoch", "verus-session.rs",
     "PublicationStep::Store => before % 2 == 1 && after == before",
     "PublicationStep::Store => after == before", "assertion failed"),
    ("auth-terminal-retention", "verus-access.rs",
     "                ResponseTransition::Completed(request, outcome)",
     "                ResponseTransition::Waiting(request)", "failed this postcondition"),
    ("session-even-writing-stage", "verus-session.rs",
     "writing: state.revision.wrapping_add(1),", "writing: state.revision,", "failed this postcondition"),
    # The attempt count must need its steps: without them the bound on wrong attempts fails.
    ("lockout-one-attempt-late", "verus-access.rs",
     "    if count >= limit {\n        (Attempts { failures: 0,", "    if count > limit {\n        (Attempts { failures: 0,", "failed this postcondition"),
    ("lockout-grant-keeps-count-twice", "verus-access.rs",
     "(Attempts { failures: 0, cleared: a.failures, locked_until: None }, Verdict::Granted)",
     "(Attempts { failures: a.failures, cleared: a.failures, locked_until: None }, Verdict::Granted)", "failed this postcondition"),
    ("quiet-tick-believes-the-future", "verus-access.rs",
     "let last = if a.last <= now { a.last } else { now };", "let last = a.last;", "failed this postcondition"),
    ("quiet-timeout-one-tick-late", "verus-access.rs",
     "ended: a.ended || now - last >= timeout }", "ended: a.ended || now - last > timeout }", "failed this postcondition"),
    # The held level must need its steps.
    ("held-restore-follows-last-unlock", "verus-access.rs",
     "let restore = match a.elevation { Some(e) => e.0, None => a.level };",
     "let restore = a.level;", "failed this postcondition"),
    ("held-expiry-one-tick-late", "verus-access.rs",
     "Some(e) => if now >= e.1 { Held { level: e.0, elevation: None } } else { a },",
     "Some(e) => if now > e.1 { Held { level: e.0, elevation: None } } else { a },", "failed this postcondition"),
    ("held-unlock-takes-a-lower-level", "verus-access.rs",
     "if !(granted > a.level || (lock && granted == a.level)) { a }", "if false { a }", "failed this postcondition"),
    ("held-product-skips-the-grant-rule", "verus-access.rs",
     "    grant_allowed(true, lock, held, granted)\n}", "    let _ = grant_allowed(true, lock, held, granted);\n    true\n}", "failed this postcondition"),
    ("lockout-lower-grant-empties-count", "verus-access.rs",
     "(Attempts { failures: a.failures, cleared: 0, locked_until: None }, Verdict::Granted)",
     "(Attempts { failures: 0, cleared: 0, locked_until: None }, Verdict::Granted)", "failed this postcondition"),
    ("lockout-check-ignores-lock", "verus-access.rs",
     "            if a.locked_until.is_some() && now < a.locked_until.unwrap() {\n                (Attempts",
     "            if false {\n                (Attempts", "failed this postcondition"),
    ("lockout-product-keeps-count", "verus-access.rs",
     "    if lockout_reached(count, Some(limit)) { (0, true) } else { (count, false) }",
     "    if lockout_reached(count, Some(limit)) { (count, true) } else { (count, false) }", "failed this postcondition"),
    # The pending slot must need its steps: without them it is not the lifecycle model.
    ("slot-issue-reuses-identity", "verus-access.rs",
     "b.next == a.next + 1 && b.pending == Some(a.next)", "b.next == a.next && b.pending == Some(a.next)", "failed this postcondition"),
    ("slot-clear-keeps-request", "verus-access.rs",
     "SlotOp::Clear => b.next == a.next && b.pending.is_none(),", "SlotOp::Clear => b.next == a.next,", "failed this postcondition"),
    ("slot-completed-answer-keeps-request", "verus-access.rs",
     "ResponseTransition::Completed(_, _) => None,\n            }\n        },\n        SlotOp::Quiet",
     "ResponseTransition::Completed(_, _) => a.pending,\n            }\n        },\n        SlotOp::Quiet", "failed this postcondition"),
    ("slot-product-keeps-completed-request", "verus-access.rs",
     "        ResponseTransition::Completed(_, _) => None,\n    }\n}", "        ResponseTransition::Completed(_, _) => pending,\n    }\n}", "failed this postcondition"),
    # The writer machine must need its conditions: without them the protocol does not follow.
    ("writer-begins-while-open", "verus-session.rs",
     "a.committing is None && a.revision % 2 == 0\n    && writing as int", "writing as int", "assertion failed"),
    ("writer-store-moves-revision", "verus-session.rs",
     " && b.revision == a.revision && b.payload == payload", " && b.payload == payload", "assertion failed"),
    ("writer-begins-on-a-stale-revision", "verus-session.rs",
     " requires a.revision == state.revision, a.committing is None,", " requires a.committing is None,", "failed this postcondition"),
    ("writer-commits-another-revision", "verus-session.rs",
     "a.committing is Some && b.revision == a.committing->0", "a.committing is Some", "assertion failed"),
]:
    source = (OUT.parent / generated).read_text()
    if source.count(before) != 1:
        raise SystemExit("Review abstract protocol mutation: " + name)
    mutant = OUT / (name + ".rs")
    mutant.write_text(source.replace(before, after, 1))
    results.append(execute("verus-" + name, [verus, "--crate-type=lib", mutant], environment,
                           expected_failure=True, marker=marker))

# Complete external implementations isolate the sealed/private/type boundaries.
for name, fragment in [
    ("sealed-host-types", "shell::host::HostedShell"),
    ("private-observer-types", "shell::observation::ShellView"),
    ("protected-replacement-types", "shell::protected::ProtectedShell"),
]:
    results.append(execute(name, ["cargo", "test", "--locked", "-p", "fairing", "--no-default-features", "--doc", fragment], environment))
    log = (OUT / (name + ".log")).read_text()
    if "test result: ok. 1 passed;" not in log or "compile fail ... ok" not in log:
        raise SystemExit("Expected one external boundary rejection: " + name)


# Typed declarations and the exact callback branch are independently checked.
from protected_bindings import audit as audit_protected, inputs as protected_inputs

audit_protected()
protected_before = hashes(protected_inputs())
results.append(execute("verus-protected", [sys.executable, ROOT / "verification/verus/protected.py"], environment))
results.append(execute("kani-protected", [kani, ROOT / "verification/kani_protected.rs"], kani_env))
results.append(execute("protected-capability-types", ["cargo", "test", "--locked", "-p", "fairing", "--no-default-features", "--doc", "access::mediation::protected"], environment))
if "test result: ok. 8 passed;" not in (OUT / "protected-capability-types.log").read_text():
    raise SystemExit("Expected one positive and seven compile-fail protected clients")
results.append(execute("element-contract-types", ["cargo", "test", "--locked", "-p", "fairing", "--no-default-features", "--doc", "elements"], environment))
if "test result: ok. 5 passed;" not in (OUT / "element-contract-types.log").read_text():
    raise SystemExit("Expected one positive and four compile-fail element clients")
receipt("protected", protected_inputs(), protected_before)
protected_source = (ROOT / "crates/fairing/src/access/protected_dispatch.rs").read_text()
protected_harness = (ROOT / "verification/kani_protected.rs").read_text()
protected_declaration = '#[path = "../crates/fairing/src/access/protected_dispatch.rs"]\nmod protected_dispatch;'
if protected_harness.count(protected_declaration) != 1: raise SystemExit("Review protected callback binding")
for name, old, new in [
    ("protected-token-mode", "token_mode && allowed", "allowed"),
    ("protected-permission", "token_mode && allowed", "token_mode"),
    ("protected-invocation", "if allowed {", "if true || allowed {"),
]:
    if protected_source.count(old) != 1: raise SystemExit("Review protected mutation: " + name)
    mutant = protected_source.replace(old, new, 1)
    source_path = OUT / (name + "-source.rs"); source_path.write_text(mutant)
    harness_path = OUT / (name + "-kani.rs")
    harness_path.write_text(protected_harness.replace(protected_declaration, "mod protected_dispatch {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name, [kani, harness_path], kani_env, expected_failure=True, marker="VERIFICATION:- FAILED"))
    if name != "protected-invocation":
        results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/protected.py", "--source", source_path, "--output", OUT / (name + "-verus.rs")], environment, expected_failure=True, marker="postcondition not satisfied"))

session_source = (ROOT / "crates/fairing/src/access/session_rules.rs").read_text()
session_harness = (ROOT / "verification/kani_session.rs").read_text()
session_declaration = '#[path = "../crates/fairing/src/access/session_rules.rs"]\nmod session_rules;'
shared_declaration = '#[path = "../crates/fairing/src/access/session_shared.rs"]\nmod session_shared;'
if session_harness.count(shared_declaration) != 1: raise SystemExit("Review actual session storage binding")
recall_declaration = '#[path = "../crates/fairing/src/access/session_recall.rs"]\nmod session_recall;'
if session_harness.count(recall_declaration) != 1: raise SystemExit("Review token answer recall binding")
# Mutants are written elsewhere, so the recall storage is bound by absolute path.
session_harness = session_harness.replace(recall_declaration, '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_recall.rs')) + ']\nmod session_recall;')
session_mutation_harness = session_harness.replace(shared_declaration, '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_shared.rs')) + ']\nmod session_shared;')

if session_harness.count(session_declaration) != 1: raise SystemExit("Review session harness binding")
for name, old, new in [
    ("session-revocation", "if revoked {", "if false && revoked {"),
    ("session-expiry", "} else if now >= until {", "} else if now > until {"),
    ("session-publication", "before != after || before % 2 != 0", "before % 2 != 0"),
    ("session-live-authority", "live && (now < base_until", "true && (now < base_until"),
    ("session-temporary-expiry", "now < temporary_until", "temporary_until != 0"),
    ("session-policy", "!quarantined && issued && policy", "!quarantined && issued"),
    ("session-quarantine", "!quarantined && issued && policy", "issued && policy"),
    ("session-terminal", "if state.revoked || now >= until", "if now >= until"),
    ("session-revision", "Some(current + 2)", "Some(current)"),
    ("session-identity", "Some(current + 1)", "Some(current)"),
]:
    if session_source.count(old) != 1: raise SystemExit("Review session mutation: " + name)
    mutant = session_source.replace(old, new, 1)
    source_path = OUT / (name + "-source.rs"); source_path.write_text(mutant)
    results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/session.py", "--source", source_path, "--output", OUT / (name + "-verus.rs")], environment, expected_failure=True, marker="postcondition not satisfied"))
    harness_path = OUT / (name + "-kani.rs"); harness_path.write_text(session_mutation_harness.replace(session_declaration, "mod session_rules {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name, [kani, harness_path], kani_env, expected_failure=True, marker="VERIFICATION:- FAILED"))

# Kani also compiles the real atomic storage. These defects leave the pure kernel
# unchanged and therefore require the concrete-storage harnesses to reject them.
shared_source = (ROOT / "crates/fairing/src/access/session_shared.rs").read_text()
for name, old, new in [
    ("session-storage-revocation", "self.revoked.store(next.revoked, Ordering::SeqCst);", "self.revoked.store(false, Ordering::SeqCst);"),
    ("session-storage-epoch", ".store(self.commit_revision, Ordering::SeqCst);", ".store(self.commit_revision - 2, Ordering::SeqCst);"),
    ("session-storage-permission", "let temporary = cell.temporary.load(Ordering::SeqCst);", "let temporary = cell.base.load(Ordering::SeqCst);"),
    ("session-unchanged-revocation", "== revision && !self.revoked.load(Ordering::SeqCst)", "== revision"),
    ("session-unchanged-publication", "self.revision.load(Ordering::SeqCst) == revision && ", ""),
]:
    if shared_source.count(old) != 1: raise SystemExit("Review concrete storage mutation: " + name)
    mutant = shared_source.replace(old, new, 1)
    harness = session_harness.replace(shared_declaration, "mod session_shared {\n" + mutant + "\n}")
    harness = harness.replace(session_declaration, '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_rules.rs')) + ']\nmod session_rules;')
    path = OUT / (name + "-kani.rs"); path.write_text(harness)
    results.append(execute("kani-" + name, [kani, path], kani_env, expected_failure=True, marker="VERIFICATION:- FAILED"))

# Token answer recall storage. Each defect returns a kept answer it must not.
recall_source = (ROOT / "crates/fairing/src/access/session_recall.rs").read_text()
recall_binding = '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_recall.rs')) + ']\nmod session_recall;'
for name, old, new in [
    ("session-recall-key", "if self.key != Some(key) {\n            return None;", "if false {\n            return None;"),
    ("session-recall-address", ".find(|slot| slot.address == address)\n            .map(", ".find(|_| true)\n            .map("),
    ("session-recall-reset", "self.key = Some(key);\n            self.len = 0;", "self.key = Some(key);"),
    ("session-recall-overflow", "} else if let Some(slot) = self.slots.get_mut(len) {", "} else if let Some(slot) = self.slots.get_mut(len.min(SLOTS - 1)) {"),
]:
    if recall_source.count(old) != 1: raise SystemExit("Review token answer recall mutation: " + name)
    harness = session_harness.replace(recall_binding, "mod session_recall {\n" + recall_source.replace(old, new, 1) + "\n}")
    harness = harness.replace(shared_declaration, '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_shared.rs')) + ']\nmod session_shared;')
    harness = harness.replace(session_declaration, '#[path = ' + json.dumps(str(ROOT / 'crates/fairing/src/access/session_rules.rs')) + ']\nmod session_rules;')
    path = OUT / (name + "-kani.rs"); path.write_text(harness)
    results.append(execute("kani-" + name, [kani, path], kani_env, expected_failure=True, marker="VERIFICATION:- FAILED"))

source = (ROOT / "crates/fairing/src/shell/bool_ack.rs").read_text()
needle = "if reported == Some(sent)"
if source.count(needle) != 1:
    raise SystemExit("Review the production acknowledgement-check mutation")
mutant = source.replace(needle, "if reported != Some(sent)", 1)
generated = (ROOT / "target/assurance/verus-bool-ack.rs").read_text()
if generated.count(needle) != 1:
    raise SystemExit("Review the Verus negative control")
verus_mutant = OUT / "verus-mutant.rs"
verus_mutant.write_text(generated.replace(needle, "if reported != Some(sent)", 1))
results.append(execute("verus-negative", [verus, "--crate-type=lib", verus_mutant], environment,
                       expected_failure=True, marker="postcondition not satisfied"))
kani_source = (ROOT / "verification/kani.rs").read_text()
declaration = '#[path = "../crates/fairing/src/shell/bool_ack.rs"]\nmod bool_ack;'
if kani_source.count(declaration) != 1:
    raise SystemExit("Review the Kani negative control")
kani_mutant = OUT / "kani-mutant.rs"
kani_mutant.write_text(kani_source.replace(declaration, "mod bool_ack {\n" + mutant + "\n}"))
results.append(execute("kani-negative", [kani, kani_mutant], kani_env,
                       expected_failure=True, marker="VERIFICATION:- FAILED"))
access_source = (ROOT / "crates/fairing/src/access/rules.rs").read_text()
access_harness = (ROOT / "verification/kani_access.rs").read_text()
declaration = '#[path = "../crates/fairing/src/access/rules.rs"]\nmod rules;'
if access_harness.count(declaration) != 1:
    raise SystemExit("Review the access mutation harness")
for name, old, new in [
    ("stale-response", "active == Some(response)", "active.is_some()"),
    ("level-order", "held >= required", "held <= required"),
    ("unknown-grant", "known\n        &&", "true\n        &&"),
    ("counter-wrap", "current.saturating_add(1)", "current.wrapping_add(1)"),
    ("lockout-boundary", "failures >= limit", "failures > limit"),
]:
    if access_source.count(old) != 1:
        raise SystemExit(f"Review the access mutation: {name}")
    mutant = access_source.replace(old, new, 1)
    source_path = OUT / (name + "-source.rs")
    source_path.write_text(mutant)
    results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/access.py",
                           "--source", source_path, "--output", OUT / (name + "-verus.rs")], environment,
                           expected_failure=True, marker="postcondition not satisfied"))
    harness_path = OUT / (name + "-kani.rs")
    harness_path.write_text(access_harness.replace(declaration, "mod rules {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name, [kani, harness_path], kani_env,
                           expected_failure=True, marker="VERIFICATION:- FAILED"))
memory_source = (ROOT / "crates/fairing-widgets/src/memory.rs").read_text()
needle = "current.checked_add(1)"
if memory_source.count(needle) != 1:
    raise SystemExit("Review the generation negative control")
mutant = memory_source.replace(needle, "Some(current.wrapping_add(1))", 1)
# Generated inline modules keep their production child-module source path.
display_source = ROOT / "crates/fairing-widgets/src/memory/display.rs"
mutant = mutant.replace('#[path = "memory/display.rs"]\nmod display;', '#[path = ' + json.dumps(str(display_source)) + ']\nmod display;')
source_path = OUT / "memory-wrap-source.rs"
source_path.write_text(mutant)
results.append(execute("verus-memory-wrap", [sys.executable, ROOT / "verification/verus/memory.py",
                       "--source", source_path, "--output", OUT / "memory-wrap-verus.rs"], environment,
                       expected_failure=True, marker="postcondition not satisfied"))
harness = (ROOT / "verification/kani_memory.rs").read_text()
declaration = '#[path = "../crates/fairing-widgets/src/memory.rs"]\nmod memory;'
if harness.count(declaration) != 1:
    raise SystemExit("Review the generation Kani mutation adapter")
harness_path = OUT / "memory-wrap-kani.rs"
harness_path.write_text(harness.replace(declaration, "mod memory {\n" + mutant + "\n}"))
results.append(execute("kani-memory-wrap", [kani, harness_path], kani_env,
                       expected_failure=True, marker="VERIFICATION:- FAILED"))
# A viewport must select the newest bounded suffix, not the older full window.
display_text = display_source.read_text()
needle = "retained - limit"
if display_text.count(needle) != 1: raise SystemExit("Review display-clipping mutation")
display_mutant = OUT / "display-clip-source.rs"
display_mutant.write_text(display_text.replace(needle, "0", 1))
results.append(execute("verus-display-clip", [sys.executable, ROOT / "verification/verus/display.py",
                       "--source", display_mutant, "--output", OUT / "display-clip-verus.rs"], environment,
                       expected_failure=True, marker="postcondition not satisfied"))
inline = memory_source.replace('#[path = "memory/display.rs"]\nmod display;',
                               '#[path = ' + json.dumps(str(display_mutant)) + ']\nmod display;')
clip_harness = OUT / "display-clip-kani.rs"
clip_harness.write_text(harness.replace(declaration, "mod memory {\n" + inline + "\n}"))
results.append(execute("kani-display-clip", [kani, clip_harness], kani_env,
                       expected_failure=True, marker="VERIFICATION:- FAILED"))
# Reject over-deferral and modal capture in both source-bound input verifiers.
input_source = (ROOT / "crates/fairing/src/shell/input_route.rs").read_text()
input_harness = (ROOT / "verification/kani_input.rs").read_text()
declaration = '#[path = "../crates/fairing/src/shell/input_route.rs"]\nmod input_route;'
if input_harness.count(declaration) != 1:
    raise SystemExit("Review input Kani source binding")
for name, old, new in [
    ("edit-owner", "target == focus && issued == current", "issued == current"),
    ("edit-scope", "target == focus && issued == current", "target == focus"),
    ("edit-redirect", "active && !redirect", "active"),
    ("input-route", "geometry_changed && fresh_primary_press && region_claimed", "geometry_changed || fresh_primary_press || region_claimed"),
    ("modal-capture", "overlay_closed && !prompt_open && !overview_open", "overlay_closed && !overview_open"),
]:
    if input_source.count(old) != 1:
        raise SystemExit("Review input mutation: " + name)
    mutant = input_source.replace(old, new, 1)
    input_mutant = OUT / (name + "-source.rs")
    input_mutant.write_text(mutant)
    results.append(execute("verus-" + name + "-negative", [sys.executable, ROOT / "verification/verus/input.py",
                           "--source", input_mutant, "--output", OUT / (name + "-verus.rs")], environment,
                           expected_failure=True, marker="postcondition not satisfied"))
    input_control = OUT / (name + "-kani.rs")
    input_control.write_text(input_harness.replace(declaration, "mod input_route {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name + "-negative", [kani, input_control], kani_env,
                           expected_failure=True, marker="VERIFICATION:- FAILED"))
# Neither a missing state group nor dropping an allowed operation may pass.
back_source = (ROOT / "crates/fairing/src/shell/back_route.rs").read_text()
back_harness = (ROOT / "verification/kani_back.rs").read_text()
declaration = '#[path = "../crates/fairing/src/shell/back_route.rs"]\nmod back_route;'
if back_harness.count(declaration) != 1: raise SystemExit("Review Back source binding")
for name, old, new in [
    ("missing-keyboard-group", "else if s.keyboard", "else if false"),
    ("blocked-keyboard-operation", "BackGroup::Keyboard => BackTarget::HideKeyboard", "BackGroup::Keyboard => BackTarget::Ignore"),
]:
    if back_source.count(old) != 1: raise SystemExit("Review Back mutation: " + name)
    mutant = back_source.replace(old, new, 1)
    source_path = OUT / (name + "-source.rs")
    source_path.write_text(mutant)
    results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/back.py", "--source", source_path,
                           "--output", OUT / (name + "-verus.rs")], environment,
                           expected_failure=True, marker="postcondition not satisfied"))
    harness = OUT / (name + "-kani.rs")
    harness.write_text(back_harness.replace(declaration, "mod back_route {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name, [kani, harness], kani_env,
                           expected_failure=True, marker="VERIFICATION:- FAILED"))

interaction_source_text = interaction_source.read_text()
interaction_harness = (ROOT / "verification/kani_interaction.rs").read_text()
declaration = '#[path = "../crates/fairing-widgets/src/interaction/rules.rs"]\nmod rules;'
if interaction_harness.count(declaration) != 1: raise SystemExit("Review interaction source binding")
for name, old, new in [
    ("lifetime-future", "seen == now || seen.checked_add(1) == Some(now)", "seen >= now || seen.checked_add(1) == Some(now)"),
    ("expired-owner", "else if !s.continuous", "else if false"),
    ("stale-blocks-start", "Operation::Start => s.present && s.enabled", "Operation::Start => s.present && s.enabled && s.continuous"),
    ("finish-stays-active", "active: false,\n                    effect: Effect::Completed", "active: true,\n                    effect: Effect::Completed"),
]:
    if interaction_source_text.count(old) != 1: raise SystemExit("Review lifecycle mutation: " + name)
    mutant = interaction_source_text.replace(old, new, 1)
    path = OUT / (name + "-source.rs"); path.write_text(mutant)
    results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/interaction.py", "--source", path,
                           "--output", OUT / (name + "-verus.rs")], environment,
                           expected_failure=True, marker="postcondition not satisfied"))
    path = OUT / (name + "-kani.rs")
    path.write_text(interaction_harness.replace(declaration, "mod rules {\n" + mutant + "\n}"))
    results.append(execute("kani-" + name, [kani, path], kani_env,
                           expected_failure=True, marker="VERIFICATION:- FAILED"))

concrete_text = concrete_source.read_text()
concrete_harness = (ROOT / "verification/kani_concrete.rs").read_text()
declaration = '#[path = "../crates/fairing-widgets/src/interaction/concrete.rs"]\nmod concrete;'
rules_declaration = '#[path = "../crates/fairing-widgets/src/interaction/rules.rs"]\nmod rules;'
if concrete_harness.count(declaration) != 1 or concrete_harness.count(rules_declaration) != 1:
    raise SystemExit("Review concrete carrier source bindings")
for name, old, new in [
    ("concrete-disabled", "if !pass.enabled", "if false"),
    ("concrete-hold-alias", "Some(HoldPhase::Armed | HoldPhase::Done)", "Some(HoldPhase::Idle | HoldPhase::Armed | HoldPhase::Done)"),
    ("concrete-fresh-boundary", "if pointer.fresh {\n        if pointer.held || pointer.clicked {\n            Operation::Start\n        } else {\n            Operation::Cancel\n        }\n    } else if pointer.stopped", "if pointer.fresh && (pointer.held || pointer.clicked) {\n        Operation::Start\n    } else if pointer.stopped"),
    ("concrete-completion-latch", "else if matches!(previous, HoldPhase::Done)", "else if false"),
    ("concrete-animation-alias", "Some(saved) => saved.captured,", "Some(_saved) => true,"),
]:
    if concrete_text.count(old) != 1: raise SystemExit("Review concrete mutation: " + name)
    mutant = concrete_text.replace(old, new, 1)
    source_path = OUT / (name + "-source.rs"); source_path.write_text(mutant)
    results.append(execute("verus-" + name, [sys.executable, ROOT / "verification/verus/concrete.py", "--source", source_path,
                           "--output", OUT / (name + "-verus.rs")], environment,
                           expected_failure=True, marker="postcondition not satisfied"))
    path = OUT / (name + "-kani.rs")
    harness = concrete_harness.replace(declaration, "mod concrete {\n" + mutant + "\n}")
    harness = harness.replace(rules_declaration, '#[path = ' + json.dumps(str(interaction_source)) + ']\nmod rules;')
    path.write_text(harness)
    results.append(execute("kani-" + name, [kani, path], kani_env,
                           expected_failure=True, marker="VERIFICATION:- FAILED"))
# Every control has to end refused; `result` raises for one that did not.
results = [r.result() if isinstance(r, Future) else r for r in results]
(OUT / "summary.json").write_text(json.dumps(results, indent=2) + "\n")
for name, inputs in receipts.items():
    if hashes(list(map(ROOT.__truediv__, inputs))) != inputs:
        raise SystemExit("Proof inputs changed during verification: " + name)
    (OUT / (name + "-receipt.json")).write_text(json.dumps({
        "inputs": inputs, "driver": hashes(DRIVER),
        "ran": sorted(r["name"] for r in results if not r["expected_failure"]),
        "refused": sorted(r["name"] for r in results if r["expected_failure"])}, indent=2) + "\n")

# Keep component-proof status separate from the whole-application theorem.
subprocess.run([sys.executable, ROOT / "verification/proof_obligations.py", "--require-components"], check=True)
results.append(execute("whole-app-claim-guard", [sys.executable, ROOT / "verification/proof_obligations.py", "--require-whole-app"],
                       environment, expected_failure=True, marker="OPEN_PROOF_OBLIGATIONS"))
(OUT / "summary.json").write_text(json.dumps(results, indent=2) + "\n")
