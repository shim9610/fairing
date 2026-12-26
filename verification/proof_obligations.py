#!/usr/bin/env python3
"""Report discharged and open obligations without promoting component proofs to a whole-app theorem."""
import argparse
import hashlib
import json
from pathlib import Path
import re

from joint_state import inputs as joint_inputs
from protected_bindings import audit as audit_protected, inputs as protected_inputs
from retained_state import audit
from session_bindings import audit as audit_sessions, inputs as session_inputs

ROOT = Path(__file__).resolve().parents[1]
p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--require-whole-app', action='store_true')
p.add_argument('--require-components', action='store_true', help='Require all implemented component proofs and source inventory')
a = p.parse_args()
source = ROOT / 'crates/fairing/src/shell/back_route.rs'
def proved(name, paths):
 receipt_path = ROOT / ('target/assurance/proofs/' + name + '-receipt.json')
 receipt = json.loads(receipt_path.read_text()) if receipt_path.exists() else {}
 expected = {str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest() for path in paths}
 driver = {'verification/' + n: hashlib.sha256((ROOT / 'verification' / n).read_bytes()).hexdigest() for n in ('proofs.py', 'tools.json', 'install.py', 'control-bindings.json')}
 # A receipt stands for one whole run of this driver: its proofs ran and its controls were refused.
 return receipt.get('inputs') == expected and receipt.get('driver') == driver and bool(receipt.get('ran')) and bool(receipt.get('refused'))

checked = proved('back', [source, ROOT / 'verification/kani_back.rs', ROOT / 'verification/verus/back.py'])
protocol = ROOT / 'crates/fairing-widgets/src/interaction/rules.rs'
raw_fields = re.findall(r'pub (\w+): bool,', protocol.read_text().split('pub(crate) enum Group')[0])
if len(raw_fields) != 4 or set(raw_fields) != {'present', 'enabled', 'continuous', 'active'}:
 raise SystemExit('Interaction projection changed; review the independent specification before proving operations')
interaction_checked = proved('interaction', [protocol, ROOT / 'verification/kani_interaction.rs', ROOT / 'verification/verus/interaction.py'])
concrete_checked = proved('concrete', [
 ROOT / 'crates/fairing-widgets/src/interaction/concrete.rs', protocol,
 ROOT / 'verification/kani_concrete.rs', ROOT / 'verification/verus/concrete.py',
 ROOT / 'verification/verus/interaction.py', ROOT / 'verification/state-schema.json',
])
inventory = audit()
session_bindings = audit_sessions()
session_checked = proved("session", session_inputs())
protected_bindings = audit_protected()
protected_checked = proved("protected", protected_inputs())
joint_checked = proved("joint-state", joint_inputs())
obligations = [
 {"id": "typed-callback-admission", "status": "discharged" if protected_checked else "open", "scope": "Exact token-mode admission predicate in Kani/Verus, actual generic callback branch in Kani with arbitrary u64 effect/payload clients; denied dispatch preserves client state and yields no callback payload. Sealed registration and positive/compile-fail API clients bind the type boundary; the adapter wiring is checked on compiled bodies (registration and builder in compiled_bindings.py) and product witnesses support this component receipt. The shared kernel and compiler confinement have separate evidence; no complete Rust/egui refinement is claimed."},
 {"id": "session-authority-decisions", "status": "discharged" if session_checked else "open", "scope": "Exact production identity/revision, observation, grant expiry, policy intersection, terminal transitions and typed publisher revision preparation. Kani also checks the actual sequential atomic storage with two permission cells."},
 {"id": "session-terminal-induction", "status": "discharged" if session_checked else "open", "scope": "Induction over an abstract history of any length in which every step is assumed to satisfy the terminal-step relation, and SC payload coherence for accepted observations using the exact observation decision. Both hold of the model, and that the product changes this state only by those steps is checked on its compiled bodies (compiled_bindings, in the mediation run): every atomic store of the module puts the stated field of a proved step's result into the session's own field, sequentially consistent, a publication commits the revision that step prepared, and a reader hands the proved decisions its one reading of those fields in the proved order. Interleaving is proved for histories of any length with any number of readers: the writer is a machine (begin, payload stores, commit, and steps that change nothing), the production revision step is its Begin, every history of the machine is a history of the protocol, and an accepted observation whose loads fall anywhere in such a history read one payload with no publication open. That the product is this machine is checked on its compiled bodies (writer in compiled_bindings): every function that stores is entered with the controller held exclusively, a publication runs begin, write and commit in that order, and a controller is made in one place around a session made there. What is assumed and not proved: that atomic accesses with the sequentially consistent ordering have one total order in which a load returns the latest store, which is the memory model of the language and is what bounded Loom exercises; and that a reader's loads take their places in that order in program order."},
 {"id": "authentication-challenge-retirement", "status": "discharged" if session_checked else "open", "scope": "The production response transition transfers the owned request and terminal outcome. The arbitrary-length lifecycle lemma is about a hand-written step model that shares that contract in which each issued identity is greater than the last. On the compiled bodies (compiled_bindings) the one issuing function returns the old value of a checked increment of one counter, nothing else makes an identity, and the pending request is written only from an issue, as nothing, or as what the production response transition hands back. Which write is which event of the model is stated and checked there: an issue is the Issue event, with a counter that is a static no other function can name; a write of nothing is Invalidate; an answer is the Answer event, matched on the first field of the identity as the model is, and leaves the pending request on Ignored, the same request on Waiting and nothing on Completed; no other body writes or borrows the slot. The model is tied to the product by a second machine whose state is what the product holds, the counter and the first field of the pending identity, and whose steps are those writes: every history of that machine, of any length, is proved to be a history of the lifecycle model under a stated function of its state, the production response transition applied as the product applies it is proved to be its Answer step, and an identity the slot has let go is proved never to be held again. Assumed, not proved: that the counter is read and stepped as one operation, which is the atomic update the issuing function uses. Routed-shell histories and mutations check concrete invalidation and consumption within their bounds."},
 {'id': 'back-dispatch-partition', 'status': 'discharged' if checked else 'open',
  'scope': 'All 256 valuations of eight Back predicates, nine disjoint groups and specified handler selection. On the compiled handler (compiled_bindings) those predicates are read from the shell\'s own fields on every call, nothing else runs before the verdict, and each verdict runs its one action; only the last reaches a screen. No verdict is kept between calls.'},
 {'id': 'retained-owner-partition', 'status': 'discharged' if interaction_checked else 'open',
  'scope': 'All 16 raw valuations of present/enabled/continuous/active, five independent disjoint groups.'},
 {'id': 'retained-owner-operations', 'status': 'discharged' if interaction_checked else 'open',
  'scope': 'All five independently specified operations in every raw protocol state: immediate specified result, no refusal of a promised operation, start and finish after arbitrary prior protocol state.'},
 {'id': 'retained-owner-lifetime', 'status': 'discharged' if interaction_checked else 'open',
  'scope': 'All pairs of u64 timestamps and both scope/fresh-press predicates; future and wrapped timestamps never revive ownership.'},
 {'id': 'concrete-retained-partition', 'status': 'discharged' if concrete_checked else 'open',
  'scope': 'Exact product Session<Capture<T>>, Pass and Lifetime types; all stored timestamps and enum variants, seven independent concrete groups, arbitrary payload type T. The Verus lemma that every carrier of a sequence of any length is in exactly one group follows from it one carrier at a time and says nothing between two carriers; it is an aid here, not evidence of its own.'},
 {'id': 'concrete-admission-refinement', 'status': 'discharged' if concrete_checked else 'open',
  'scope': 'Actual lease restoration and HoldPhase decoding, for every value of the six boolean pointer observations, refine protocol admission; fresh unowned presses cannot reuse old capture; completion stays latched under arbitrary progress changes. The pass and the pointer are independent: no relation between the fresh press each reports is assumed. The function that makes those observations from an egui response is outside it.'},
 {'id': 'shell-joint-state', 'status': 'discharged' if joint_checked else 'open',
  'scope': 'Kani on production bodies taken from the sources at proof time, set in hand-declared Shell, Prompt, Osk and Workspace structs, with two statements of the Back handler in place of the whole (compiled_bindings checks that the compiled handler is those two and one action for each verdict) and stubs for what they call (the clearing of the prompt is one; compiled_bindings checks that the body in the product clears every field that holds typed input, and that nothing a stubbed keyboard or workspace helper can run in the compiled product writes the modelled keyboard state or replaces the overview): every joint value of the fault, prompt, popover, shade, keyboard, overview and view state has one Back owner, Back starts putting away that owner and changes none of the other fields the harness compares, and gesture regions are in play only with no overlay, prompt or overview up. Geometry, easing and spring values are arbitrary. Assumes the overview invariant: each body that writes one of its fields is paired with a harness that takes it from any valid overview to a valid one, and the run stops on a writing body with no such harness. The release of a drag is taken at a finite speed, a tick that reports the return leaves an overview the workspace drops, and the finger that moves a card is taken where the product calls it, with a card held.'},
 {'id': 'split-geometry', 'status': 'discharged' if joint_checked else 'open',
  'scope': 'Kani on production bodies, for any lengths of up to 1e9 px, both axes and any ratio: at rest the panes and the divider tile the content with no overlap or gap, and while a pane comes or goes the three spans meet and the staying pane is inside the content, with the three layout helpers replaced there by contracts written from their own proofs; a screen smaller than its minimum is laid out from the outer edge of its pane by the stated formula, and on the screen grid (up to 16384 px in 64ths) it is then at least its minimum long, which f32 does not give for every length; the targets of a release and of equalising are inside the bounds, and the divider is kept within two rounding steps of them unless it is dragged or moving; only a finger lifted at an end closes a pane. That a ratio inside the bounds gives both panes their minimums is tested at every whole length up to 4096 px, not proved. Assumes that egui lerps between its two ends and that the enter and leave curves stay in 0..=1.'},
 {'id': 'closing-state-completion', 'status': 'discharged' if joint_checked else 'open',
  'scope': 'A closing shade, popover, keyboard, overview, thrown card or split either finishes or is still animating, for any motion tokens, 0 ms included. A tween starts with no time spent, and no step takes time away, one that is not a number, negative or infinite included, so the time spent is never below zero. From there a running tween of up to an hour, on a step of 1 ms to 1 s, ends or advances by at least half of the step as the motion system clamps it (to 0.05 s), and it goes on only while the time spent is below its duration. That it therefore ends within 2 * duration / min(dt, 0.05 s) ticks is arithmetic on those three facts, not a checked statement.'},
 {'id': 'gesture-owner-release', 'status': 'discharged' if joint_checked else 'open',
  'scope': 'From every recognizer state, with any gesture current and any end held over from a cancel: a lifted press returns the engine to idle; idle takes every fresh pointer press while the keyboard does not own the pointer; a cancelled gesture is reported by the call that cancels it and owns nothing afterwards; and an end held over is what the next update says, where gestures are on, and is held no longer.'},
 {'id': 'retained-map-adapter', 'status': 'discharged' if joint_checked else 'open',
  'scope': 'The production load, store and take bodies over a typed-map contract (one entry per type and id): a payload returns only for its id and only while its lease is live, a refused or taken entry is gone, and another id is untouched. egui is assumed to implement that contract.'},
 {'id': 'capture-payload-noninterference', 'status': 'discharged' if concrete_checked else 'open',
  'scope': 'Generic in both payload types: equal input ownership yields equal admission regardless of all animation/value data; actual capture application preserves the payload.'},
]
components_complete = all(item['status'] == 'discharged' for item in obligations)
# What Fairing does not implement is a trust boundary: the assumption is written down with what
# Fairing checks on its own side of the call, and the evidence for that check. A trust boundary
# is not a proof and discharges nothing; it says whose contract the claim rests on.
trust_boundaries = [
 {'id': 'application-callback-bodies', 'party': 'The application: screen, painter, backend, action and on_back callback bodies, host hooks and destructors',
  'assumption': 'A callback body returns, and does only what its own author intends with the egui UI, the app and backend references and the data it was handed. Its effects, information flow and termination are not checked.',
  'fairing_side': 'A protected callback is entered only through an admission checked against the live session for that call; a denied dispatch runs no body and yields no payload; a panic in a body is contained.',
  'evidence': ['typed-callback-admission', 'mediation.py --require-proved', 'contract_controls.py']},
 {'id': 'authenticator-and-credential-admin', 'party': 'Authenticator, CredentialAdmin and session issuer implementations outside Fairing',
  'assumption': 'An authenticator verifies credentials and grants only what the person is entitled to; an issuer publishes only authorized permissions.',
  'fairing_side': 'An answer counts only for the request that is current and consumes it; a grant is applied by the level and lock rules; replacement, cancellation, lock, logout and expiry retire the request before anything else is accepted.',
  'evidence': ['authentication-challenge-retirement', 'session-authority-decisions', 'session-terminal-induction', 'auth_flow.py', 'workspace_states.py access']},
 {'id': 'platform-atomics-clock-scheduler', 'party': 'The Rust standard library, the operating system clock and scheduler',
  'assumption': 'SeqCst atomics are sequentially consistent, the monotonic clock does not go back, and a woken host runs a frame.',
  'fairing_side': 'Deadlines are compared against one session clock; a foreign clock sample is refused; publication follows the single-writer discipline the proof assumes.',
  'evidence': ['session-authority-decisions', 'session-terminal-induction', 'properties-and-loom']},
 {'id': 'egui-input-layout-memory', 'party': 'egui',
  'assumption': 'Hit testing, layout, clipping, z-order, focus and capture deliver a pointer or key to the widget the person acted on; the memory keeps one entry per type and id; lerp stays between its ends.',
  'fairing_side': 'An interaction is admitted only for the owner whose lease is live and whose press is fresh; a retained payload returns only for its id; raw input reaches a protected field only through the kernel.',
  'evidence': ['retained-map-adapter', 'concrete-admission-refinement', 'capture-payload-noninterference', 'mediation.py --require-proved']},
]
known = {item['id'] for item in obligations}
for boundary in trust_boundaries:
 if not all(boundary.get(key) for key in ('party', 'assumption', 'fairing_side', 'evidence')):
  raise SystemExit('Trust boundary without a party, an assumption, a Fairing-side check or evidence: ' + boundary['id'])
 for evidence in boundary['evidence']:
  if not (evidence in known or evidence.split()[0].endswith('.py') or evidence == 'properties-and-loom'):
   raise SystemExit('Trust boundary cites evidence that is not an obligation, a script or a CI job: ' + evidence)
# Fairing's own code that is not proved. These are actual unverified obligations, not verifier
# errors, discharged claims or trust boundaries.
boundaries = [
 {'id': 'typed-callback-effects', 'scope': 'Fairing\'s own deferred work. The queues are checked on the compiled product (deferred in compiled_bindings): the holders of requests, commands, stamped work and stamps are the reviewed ones by the type inventory, none can hold an executable or a verdict, each drain reads the session immediately before it looks at an item, unstamped work goes to the reviewed operations only, and what follows a lock is dropped before a logout resets the session and run only after the access rule is asked again. Not covered: that each reviewed operation decides for itself is the compiled-effect certificate, a search and not a theorem; and outputs and data already handed to the host are not recalled when the session ends.'},
 {'id': 'session-external-trust-and-concurrency', 'scope': 'Fairing\'s use of atomics for session publication. The writer machine is proved for histories of any length and tied to the compiled product; what is trusted is the memory model under it, that sequentially consistent accesses have one total order in which a load returns the latest store and that a reader meets it in program order. Loom exhausts bounded publication scenarios of that assumption.'},
 {'id': 'authentication-lifecycle-refinement', 'scope': 'The abstract lifecycle invariant covers arbitrary histories. Native tests exercise the concrete routed-shell transitions under bounded histories, and every history of five asks of the built-in prompt (grants, denials, retired answers, lock, logout, cancel, a wait just short of the timeout and one just past it) is held to a separate statement of the level, the lock screen, the prompt, what ran, the refusals the authenticator heard of and the credential left with it; that is a bounded check, not a proof. The attempt count of the built-in table is proved for histories of any length (verus/access.py, lockout in compiled_bindings): fewer wrong attempts than the limit between lockouts and grants of the highest level of the table, lower grants not counting as a fresh start, and no grant under a lock. The level a level-mode session holds, in either unlock mode, with the expiry of temporary unlocks, and the end of a quiet session are proved likewise (held and idle in compiled_bindings). Still open: longer histories of the routed shell as a whole, the prompt under a lockout, subject and authenticator replacement in the prompt, and token sessions beyond the sampled routed histories.'},
 {'id': 'complete-concrete-abstraction',
  'scope': 'The shell-joint-state, split-geometry, closing-state-completion, gesture-owner-release and retained-map-adapter obligations cover the shell owners, their closing states, the gesture recognizer and the egui memory adapter. The workspace-states search exhausts task, stack, split, overview and gesture transitions with up to three screens alive, every placement of up to three desktop icons on grids up to two by two, and desktop paging over sampled fingers, velocities and widths with the position kept to an eighth of a page, and the notification centre with three rows, the toast queue and the heads-up banner on whole frames with sampled fingers, joined to the shade by every shell history of five asks; these are bounded checks, not proofs. Still open: those transitions with more screens, more desktop icons and larger grids, page positions and frame times between the samples, more notification rows, other toast and banner durations, frame times and fingers, per-widget state beyond the retained-owner protocol, caller fields, spring convergence in f32, and the frame order that runs each tick.'},
 {'id': 'input-realization',
  'scope': 'Fairing\'s adapter from egui responses and events to kernel admissions, as a statement about operability: that an input the specification promises reaches the operation it names. Headless pointer and keyboard witnesses and production-wiring mutations test it; it is not proved for every response, and a proof would need a model of the hit testing of egui, which is outside Fairing. The safety direction is not open here: that no response reaches a protected effect without an admission is the sealed dispatch shape of every compiled GUI entry (widget_gate) and the compiled-effect certificate, both in the mediation run.'},
 {'id': 'kernel-time-and-activity',
  'scope': 'kernel_frame.py reads the compiled body of each access-kernel method that outside code reaches with only a time, and accepts it when every write is one of: the subject set to the starting subject or to the one kept in the elevation of the session, the token or elevation emptied, quarantine or mediation set, a clock field set from the time the caller gave, or a field no decision function reads. On the compiled bodies (idle in compiled_bindings) a session past its timeout is reset, the idle lock is asked for once per quiet stretch, and each update ends overdue sessions before it drains commands, records activity or draws. It does not show that the time the shell passes is the present or never goes back, or that the activity it reports was real input.'},
 {'id': 'callback-progress',
  'scope': 'Fairing\'s own progress given callbacks that return: every loop of the compiled product uses something up each time round, every cycle of its call graph ends for a checked reason (recursion.py), no compiled body panics given memory, a live thread and dependencies and host code that return (panics.py), and every update and frame goes through its stages in order (progress in compiled_bindings; lock-free exchanges and iterators handed over by a caller are named there). Open: that every promised interaction is taken within a bounded number of frames, which is tested and searched within bounds.'},
]
report = {'target_guarantee': 'Every reachable state is covered, and every specification-permitted interaction is always executable with its promised outcome.',
          'whole_app_status': 'incomplete', 'implemented_components_status': 'proved' if components_complete else 'incomplete',
          'obligations': obligations, 'backend_inventory': inventory, 'session_bindings': session_bindings, 'protected_bindings': protected_bindings, 'trust_boundaries': trust_boundaries, 'unproved_boundaries': boundaries,
          'type_inventory_scope': 'Compiler-derived named product declarations in minimal/all feature Linux builds; declarations outside the concrete-carrier/protocol models remain unproved'}
out = ROOT / 'target/assurance/proofs/state-obligations.json'
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps(report, indent=2) + '\n')
print(json.dumps(report, indent=2))
if a.require_components and not components_complete:
 raise SystemExit('MISSING_COMPONENT_EVIDENCE: rerun both verifiers on current product and specification inputs')
if a.require_whole_app:
 raise SystemExit('OPEN_PROOF_OBLIGATIONS: ' + ', '.join(item['id'] for item in boundaries) + ' remain unproved')
