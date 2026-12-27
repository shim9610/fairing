# Formal operability obligations

The target theorem is stronger than a regression campaign:

1. Every reachable concrete state belongs to exactly one specified state group.
2. Each group has an independently defined set of promised interactions.
3. Every valid invocation of a promised interaction reaches its specified outcome;
   previous interaction history cannot leave a hidden blocker.

**The whole-application theorem has open proof obligations**, listed in
`target/assurance/proofs/state-obligations.json`.
`python3 verification/proof_obligations.py --require-whole-app` fails with
`OPEN_PROOF_OBLIGATIONS`; `--require-components` checks the implemented component
contracts.

The [issuer-controlled session component](session-tokens.md#security-evidence-and-assumptions)
also has exact decision proofs, terminal-history induction and a conditional sequentially consistent (SC) trace
lemma. Bounded Loom scenarios exercise its concrete atomics, and the production
bindings are checked on compiled bodies.

The [compiler-derived callback mediation verifier](callback-mediation.md) checks
for paths outside the local dispatcher. Protected-builder validation rejects the
unauthenticated custom-painter route found by that verifier. Untyped hook
families are rejected, and protected callbacks cannot persist icon/widget painters
in shared shell stores. Regression and mutation controls cover those repairs.
The [common mediation gate](protected-contracts.md) proves the shared monitor
and automatically checks all library-managed protected payload entries. The broad
legacy diagnostic still reports conservative candidates outside that certificate.

## Statement and required proof order

Let `S` include the shell, widgets, egui memory/areas/focus/capture and application
callback state, not only visible screen names. Let `R` be reachable states and
`C_g(s)` be the specification's group predicates. Coverage/disjointness requires:

`for every s in R: exactly one g satisfies C_g(s)`.

Define `Promised(g, a)` from the operation specification. It must not be inferred
from implementation refusal, missing hit targets or a stale disabled flag. Otherwise
an inaccessible control could simply be declared unavailable, making the theorem
vacuous. Every declared operation and supported variant must be accounted for.

Next prove that every concrete transition preserves the abstraction relation and
that the renderer/input implementation realizes the abstract invocation. Finally,
prove the operation's outcome or progress bound for every permitted invocation.
Input delivery, frame opportunities and required external response contracts must
be explicit. An internal stale blocker cannot be excluded as an environment failure.

Current headless pointer witnesses exercise the concrete correspondence on finite
configurations. They do not replace this refinement proof. Likewise, modeling a
callback as immediately returning assumes termination; the library accepts ordinary
Rust callbacks and has not proved their termination or effects.

## Discharged component: typed callback admission

Typed application declarations require `Protected<P, D>`, whose private binding
stores the application value and its normalized grant identifier. `build_protected`
requires token mode and exposes no mutable legacy registration. Let `A` be the current token/policy permission observation.
The production admission predicate satisfies `entry = token_mode && A`.
The actual generic dispatch branch returns `None` without invoking its body when
entry is false. Kani checks that branch with arbitrary u64 effect/payload clients,
and Verus checks the exact admission predicate. Compiler clients establish the
registration/type boundary, including mandatory external element metadata; checks on
compiled bodies and product witnesses cover erased screen/action/chrome/tile adapters and the post-factory recheck. The common mediation gate also consumes source-bound
kernel proofs and compiler-discovered carrier, declaration and routing contracts.

The resulting component contract is absence of a new callback invocation through
denied protected dispatch. It does not classify arbitrary app data, erase prior
outputs, cancel work already admitted or prove every raw UI/backend call mediated.
Admitted callbacks retain their original UI/app/backend context. The protected
adapters and the complete renderer do not have a full Rust/egui refinement proof.
See [typed requirements](session-tokens.md#typed-permission-requirements).

## Discharged component: Back dispatch partition

`Shell::back_in` reads an explicit `BackState` and calls the exact production
classifier/dispatcher in `shell/back_route.rs`. It retains the original priority:

| Group | Independent membership condition after higher priorities are excluded | Back dispatch contract |
| --- | --- | --- |
| Faulted | Fault quarantine is set | No normal dispatch |
| Locked | Prompt open and lock purpose | Back intentionally ignored |
| Unlock | Prompt open and unlock purpose | Cancel prompt |
| Info | Icon information popover open | Close popover |
| Overlay | Overlay not closed | Request overlay close |
| Keyboard | Keyboard shown | Request keyboard hide |
| Overview | Overview open | Request overview close |
| Home | Workspace at home | Back intentionally ignored |
| Workspace | Remaining operational cases | Invoke workspace Back handling |

These are **nine groups of the Back projection**, not nine groups covering the
entire application's interaction semantics. The raw projection has eight independent
Boolean predicates. Kani covers all 256 valuations, including inconsistent/dominated
combinations. It proves:

- Exactly one independent specification predicate holds and the classifier returns it.
- Every specification-permitted Back selects the specified handler, never Ignore.
- Once higher owners are absent, arbitrary old predicate values cannot latch the
  classifier into a previous owner.

Verus checks the unchanged executable classifier/dispatcher bodies against independent
membership and target specifications. Its classifier contract also proves uniqueness.
The enums have exhaustive matches; a new group cannot silently fall through a
wildcard. The coverage audit checks the complete field set and the actual product
field bindings. The source receipt prevents reporting an old proof for modified code.

Both verifiers must reject removal of the keyboard group and refusal of its promised
Back operation. Native controls separately break the live keyboard predicate and
omit the actual hide call; a real field/keyboard test must reject each mutation.

This proves handler selection. It does not prove animation completion, a pointer's
arrival at the Back control, or arbitrary `Screen::on_back` behavior. A callback can
consume Back by design; its own promised outcome requires a separate contract.

## Discharged component: retained interaction ownership

`fairing-widgets/src/interaction/rules.rs` is the production lifecycle kernel.
Its four raw predicates are independent: `present`, `enabled`, `continuous` and
`active`. The proof includes all sixteen valuations without a reachable-state
precondition.

| Group | Independent membership predicate | Promised operations |
| --- | --- | --- |
| Absent | `!present` | Observe, Cancel |
| Disabled | `present && !enabled` | Observe, Cancel |
| Expired | `present && enabled && !continuous` | Observe, Cancel, Start |
| Idle | `present && enabled && continuous && !active` | Observe, Cancel, Start |
| Active | `present && enabled && continuous && active` | Observe, Cancel, Start, Continue, Finish |

Kani checks all 16 raw valuations and all five operations. Verus verifies the
unchanged executable bodies against independent membership, admission and outcome
specifications; membership is both complete and unique. `Start` depends only on
present/enabled, so stale history cannot make a promised start unavailable.
`Finish` ends an active continuous operation. `Cancel` always retires activity.
The outcome is computed immediately without a retry loop or external callback.
Since these properties quantify over arbitrary raw predecessor states, they also
hold after any history projected into this protocol; the theorem is not restricted
to the finite histories run by the native tests.

Both verifiers also cover every pair of u64 timestamps. Ownership lasts through the
same pass and its immediate successor; future timestamps and counter wrap cannot
revive it. A fresh press retires an earlier press-scoped session, while mounted
regions remain valid for their one-pass observation window. Four separate mutations
must be rejected by both tools: accepting future timestamps, preserving an expired
owner, refusing a new start because of old state, and keeping activity after finish.

The egui adapter stores a last-seen stamp with each payload. Reading does not renew
ownership: only the drawing owner stores it again. It rejects expired/disabled
payloads before cloning, and removes them. Product bindings cover:

- Dropdown open/query sessions, search focus and retired popup areas.
- Pattern stroke capture, row long-press suppression and button hold completion.
- Numeric drafts, wheel animation, keyboard requests and password reveal state.
- Press-scoped drag claims and mounted drag-exclusion rectangles.

Numeric drafts additionally bind to the exact original f64 bits and displayed seed.
A caller update, including one too small to change the displayed decimal, supersedes
an older draft. Disabling a field through a parent UI also retires editing state.
These changes keep public API signatures and caller-owned selections/buffers intact.

## Concrete carrier correspondence

The product now stores the types in `interaction/concrete.rs` directly:
`Session<T>` contains the real last-seen stamp and payload; `Pass` contains the
current pass, enablement, scope and fresh-press observation. `HoldPhase` is the
actual cached hold state. `Capture<T>` contains the actual input ownership bit
and the complete animation/value payload. These are not verifier-only replicas.

Both tools verify twelve unchanged production function bodies. Lease membership
is independently specified with integer arithmetic over every pair of u64 values,
including future stamps, gaps and the maximum value. The timestamped capture has
exactly one of seven groups: Disabled, Missing, Future, Expired, ReplacedPress,
Idle or Captured. Restoration yields the original borrowed payload exactly when
its lease is live; it does not renew the stamp or clone a payload.

The actual hold phase and six pointer observations are converted to protocol
states/operations by verified functions. Admission is not inferred from cache
presence or implementation refusal. The independent promise allows a fresh owned
start regardless of old storage, requires active ownership for continuation or
completion, and cancels previous ownership on a fresh unowned press even when
stale dragged/stopped flags coexist. Kani found the latter combination during
refinement; both affected harnesses pass after the production operation mapping
was corrected.

Completion stays latched for an admitted press independently of later animation
progress. A native witness changes the actual ring animation after completion;
a precise mutation restoring the old progress-dependent latch must refire and
fail. This avoids assuming monotonic animation progress in the input contract.

Verus proves noninterference for arbitrary payload **types**, not a finite set of
sample animation values. Equal input ownership gives equal admission irrespective
of all animation/value data, and applying a capture result preserves that payload.
It also proves total/unique membership for sequences of timestamped captures of
arbitrary length and all their joint state combinations. This composition theorem
does not establish that egui's heterogeneous map has been mapped to those sequences.
The joint-state proof below checks the adapter that reads and writes that map.

The egui storage lookup/downcast/clone, response observation and actual assignment
of the result are concrete integration boundaries. Miri exercises the real storage
adapter. Native mutations bypass restoration, corrupt the fresh-press binding and
omit capture-result application; matching public widget witnesses must reject them.
The derived Clone implementations are not called by the Verus proof and have no
Verus Clone specification; the proof covers borrowed selection and value moves.

## Compiler-derived type inventory

`verification/state_schema.py` asks the pinned compiler for private and hidden type
metadata for both product crates, with minimal and all features on Linux x86_64.
It compares module-level named struct/enum/union/type-alias declarations, generic bounds,
field type and variant payload against `verification/state-schema.json`. No numeric
compiler IDs or source positions are kept. Added/removed fields or variants fail
CI until their state correspondence is reviewed; stripped or unresolved metadata
fails extraction rather than silently omitting an entry.

The current profiles contain 920 and 776 declarations respectively; 112 and 93 of them
are inputs to a proof, and 808 and 683 are unmapped: pinned by hash, with no proof behind
them. The inventory detects a changed or new named type. It does not see a `static`, a
thread-local, a tuple or a closure capture, so state kept in one of those is outside it. These counts describe
type declarations, not reachable states or verified application behavior. Other
declarations remain explicitly unmapped. The inventory includes configuration,
rendering and builder types as well as retained state and does not enumerate
function-local types and anonymous callback environments, arbitrary integrator types or upstream internals.
The inventory tracks declarations that need state correspondence. Compiler runs
record the exact source inputs; local `--skip-build` reports identify reused builds.

## Backend inventory and concrete witnesses

`verification/retained-state.json` classifies the retained egui backend sites in the
widget crate. `retained_state.py` rejects changes in source-text access/lifecycle
call-pattern counts until that inventory is reviewed. It does not resolve Rust calls
and can also match comments or string literals. The inventory explicitly records
geometry state in expandable content and paint-only caches as separate categories.

Native witnesses exercise all seven dropdown trigger forms, all four openers and
all 16 ordered pairs of outside-dismissal, owner withdrawal, own disabling and
parent disabling: 448 histories, with the promised peer click/reopen/selection
suffix checked after both prefixes (896 suffix probes). The same context and ids
survive every prefix; the harness never clears hidden memory between probes.
These probes allow layout and animation frames to settle before input assertions.
Other witnesses check stale numeric drafts (including update concurrent with blur
and changes below displayed precision), interrupted pattern completion/restart,
keyboard request expiry/disable, a new hold after an old completed hold, and
a still-held pointer while a button is withdrawn or disabled. A returning button
requires a fresh Start; an idle cached entry cannot authorize Continue. Zero-duration
holds complete exactly once per fresh press. A wheel keeps animation and input
capture separate; an old held drag cannot change a returning wheel, while a fresh
drag still works.
Adapter unit tests check that consumers cannot renew absent owners, expired payloads
are not cloned, and fresh press/mount lifetimes differ as specified.

Native mutation controls separately bypass the actual lease, remove numeric
caller-value validation, treat an idle hold entry as active, and bypass wheel
capture admission. These adapter mutations must fail their concrete contract tests
independently of the abstract proof results. Generated protocol histories, Miri
and the shell fuzzer also check the production kernel.

## Evidence gates and remaining boundaries

`proof_obligations.py --require-components` must pass after both verifiers run. It
checks receipts against the current product source **and** independent verifier
specifications, the exact raw predicate fields and Back product bindings, and the
backend inventory. A stale receipt or changed inventory fails CI. The status report
records the discharged Back/protocol obligations separately from concrete carrier
partition/refinement, unbounded capture-product partition and payload noninterference.

### Authentication of the routed shell

[`kani_auth_shell.rs`](../verification/kani_auth_shell.rs), run by `joint_state.py --auth`,
takes the production bodies that write the shell's authentication state the same way. Each
proof starts from any consistent shell and runs one operation, so what it shows holds after a
history of any length.

- The prompt on show and the pending request are one operation. Work waits only behind a lock
  screen, nobody is signed in under one, and a running lockout is on show.
- An answer to any other request changes nothing. A refusal leaves the level and the lock
  screen as they are. A grant runs the action asked for with that request, or what waited
  behind the lock screen if it passes its gate now, and nothing else.
- A lock, a logout, a new subject, a new authenticator and a cancel retire the request before
  them. A cancel, a logout, a deadline and a late refusal leave a lock screen up, whatever the
  authenticator offers at that moment. It goes for a grant, its Continue, a subject above the
  starting one, and, with the host told, for a new authenticator or a new lock request while
  no method is offered.
- No credential goes to the authenticator while a lockout it set is running.

The authenticator, the access policy and the token issuer are arbitrary: each answers anything,
each time. A launched action is taken by induction on its depth. `auth_shell` in
`compiled_bindings.py` checks on the compiled product that no other body writes this state,
that the rest of the product enters only through proved operations, and that a new shell is
consistent. The structs are declared by hand, as below. An operation that panics half way
leaves a quarantined shell, which runs none of these.

### Joint shell state

[`joint_state.py`](../verification/joint_state.py) copies production function bodies into
[`kani_joint_state.rs`](../verification/kani_joint_state.rs) and runs Kani on them. A missing
or ambiguous body stops the run. The bodies stand in structs declared by hand in that file;
the Back handler is represented by two of its statements, and what the bodies call outside
the copied set is a stub (the clearing of the prompt is one). A change to a copied body
reaches the proof; a change to a stubbed one does not. Each proof runs alone with Kani's
full output, and a run in which an assertion is never reached fails. Distances, easing and spring values are arbitrary, so the
results do not depend on widget geometry. The split's geometry is proved on its own, below.

- Every joint value of the fault, prompt, popover, shade, keyboard, overview and view state
  has one Back owner. Back starts putting that owner away and changes none of the other
  fields the proof compares. Gesture
  regions are in play only with no overlay, prompt or overview up.
- A closing shade, popover, keyboard, overview, thrown card or split has finished or is
  still animating, with any motion tokens. A tween starts with no time spent and no step
  takes time away, whatever the step (not a number, negative and infinite included), so the
  time spent is never below zero. From there a running tween of up to an hour, on a step of
  1 ms to 1 s, ends or advances by at least half of the step as the motion system clamps it
  (to 0.05 s), and it goes on only while the time spent is below its duration. A bound of
  `2 * duration / min(dt, 0.05 s)` ticks follows from those three by arithmetic; that last
  step is not checked.
- A lifted press returns the gesture engine to idle from every recognizer state, with any
  gesture current and any end held over from a cancel. Idle takes every fresh pointer press
  while the keyboard does not own the pointer. A cancelled gesture is reported by the call
  that cancels it and owns nothing afterwards, and an end held over is what the next update
  says, where gestures are on, and is held no longer.
- The egui memory adapter returns a payload only for its own id and only while its lease is
  live. A refused or taken entry is gone.

- Two panes and their divider tile the content on either axis, for any ratio and any lengths
  of up to 1e9 px: no overlap and no gap at rest. While a pane comes or goes the three
  spans meet and the staying pane is inside the content. A screen smaller than its minimum
  is laid out from its pane's outer edge; on the screen grid (up to 16384 px in 64ths) it
  is then at least its minimum long, which `f32` does not give for every length. The targets
  of a release and of equalising are inside the bounds, and the divider is kept within two
  rounding steps of them unless it is dragged or moving. Only a finger lifted at an end
  closes a pane.

The split's motion proof runs over the results proved for the functions it calls. It assumes
that `egui` lerps between the two ends it is given and that the enter and leave curves stay in
`0..=1`; the ones `[motion.panes]` sets do.

One part is tested, not proved: that a ratio inside the bounds gives both panes their
minimums. Kani does not finish on that division at panel sizes. A test in `split.rs` runs every
whole length up to 4096 px with every whole minimum, at both ends of the bounds, to 0.01 px.
Between the ends it follows, because each rounded operation keeps order. Fractional lengths
rest on a rounding estimate: a few operations, each off by at most one part in 2^24 of a
coordinate, stay under 0.01 px at these sizes.

The overview and split phase results use an invariant. A source check requires every write to its
fields to lie inside a proved body. That the stubbed helpers leave modelled fields alone is
checked on the compiled bodies. For the overview it also pairs each writing body with a harness that takes it from any
valid overview to a valid one, and stops on a body with none. The release of a drag is taken
at a finite speed; a tick that reports the return leaves an overview the workspace drops. Each proof has at least one injected defect that Kani must reject by failing one of
the proof's own assertions, the source checks have three, and the check that a control fails its
own assertion has one.

This proof found defects: with `[motion.overview]` or `[motion.panes]` durations of 0 and
`reduce` off, a closing overview, a thrown card or a split never finished, and Back stayed on
the overview; and a step that was not a number made the time a tween or a spring had spent
not a number, after which it never ended (the regression test is in `motion/mod.rs`). The split's geometry had another: in content shorter than the divider, two edges
could round past each other and `clamp` panicked. The regression tests are in
`m7_workspace_fixes.rs`.

### Workspace states

[`reachable.rs`](../crates/fairing/src/workspace/reachable.rs) runs the production `Workspace`
from its first state through every launch, back, home, finish, eviction, revocation, split,
overview and gesture call, until no new state appears. Each call is made at rest, with any
set of motions under way, and at the one sample a held drag has; a motion is not stopped
between its start and its end. Running motions may end in any order. For each step it checks:

- the panes, tasks and focus agree, and no task is empty or in two panes;
- exactly the screens asked to end do end, each one buried is told `Destroyed` last and once,
  and what was asked for is on show, in the pane it was asked for where a screen in a split
  opens another;
- a revoked screen is off the glass at once, on its way out or not;
- at rest, a screen on show is `Resumed`, a covered one `Paused` and any other `Stopped`.

The search is complete for three declared screens and three live instances, with animations on
and with `reduce`. It is a bounded check and proves nothing about more. Cards
thrown by a finger are left to the joint-state proof. The order of calls the
shell makes is written out in the search, and `m7_workspace_fixes.rs` checks it on the real
shell. The test suite runs the search with two live instances.
[`workspace_states.py`](../verification/workspace_states.py) runs it with three, then requires
it to refuse thirty-three injected defects, each by the statement the script names. The script
stops on a statement of a search that no defect is refused by. One defect needs four screens
alive, a back swipe put back onto a task that took its pane meanwhile; one history of four is
run for it.

The search and the review that led to it found defects where something was asked during a
transition. They are listed in the changelog.

A second check, [`consistent.rs`](../crates/fairing/src/workspace/reachable/consistent.rs),
does not start from the first state. It writes out every consistent workspace of up to four
tasks, three screens deep, with six screens in them, and what is on its way out besides: which
are on show and in which pane, what is moving, the cards up or not, and what each screen last
heard. That is 322,920 states. The production workspace is put in each and asked for
everything the shell can ask, with every set of screens losing its gate, those on their way out included as one, with every screen in
turn the one a launch names or one that is never split, and with animations on and with
`reduce`: 158,092,700 steps. Each step must do what it was asked, leave a consistent workspace and,
within those sizes, lead to a state on the list. The first state is on the list. So by induction
on the steps, the statements hold after a history of any length, as long as it never has more
tasks, deeper tasks or more screens than that at once. For more it proves nothing.

What the list leaves out is fixed or sampled: positions along a motion (a motion runs or ends,
alone or on the same tick as the others), the order tasks were last used in, more than one card
in the air, and screen sizes (two panes fit or they do not). With five or six screens a launch
names one of them at a time; up to four, every set of them.

[`workspace_states.py steps`](../verification/workspace_states.py) runs it whole and requires it
to refuse twenty-two injected defects, at least one for each statement. The test suite runs a
sample. `workspace` in [`compiled_bindings.py`](../verification/compiled_bindings.py) reads the
compiled product for the other half of the argument: only the workspace module writes this
state, every call from outside that can change it is one these checks start or is made of
those, only the module tells a screen where it stands, and drawing changes none of it except
through those operations.

It found the defects listed under workspace transitions in the changelog that need a card in
the air, a screen that ends under the cards, a task whose first screen has closed, or a
swap between two destinations of the rail.

The desktop has a search of its own, [`desktop/reachable.rs`](../crates/fairing/src/desktop/reachable.rs),
run and challenged by the same script. It has two parts.

- **Placement.** Every way three icons can be declared (`.desktop()`, `.desktop_at`, `.dock()`)
  and configured (`[[desktop.pages]]` with and without a cell, `desktop.dock`), on every grid up
  to two by two, goes through the production `rebuild`. The result is held to a separate
  statement of where each icon belongs: the dock holds what was asked in order, every other
  icon asked for is on the grid once, a pinned icon is in its cell unless an earlier one took
  it, and the rest fill the first page with room from their own page on. That is 3,538,944
  placements.
- **Paging.** The production view runs from its first state through a frame's layout and
  finger, a tick, `set_page`, `swipe_to`, the shell's settle and a rebuild with one to four
  icons, until no new state appears. After each step the settled page exists, a page is
  drawn, the page heads for a page there is, and at rest the settled page is the one on show.
  A dragged page follows the finger: the same drag the other way never leaves it further
  along, and between the first page and the last leaves it behind. A release far faster than
  any threshold heads for the next page that way, or the end. From each state, every page can
  be gone to and comes to rest there.

Placement is complete within its bounds. Paging is complete only for its samples: three
widths, nine finger distances, five release velocities and 60 Hz ticks, with states told
apart by the page position to an eighth of a page. It proves nothing about positions and
frame times between them, more icons, or larger grids.

[`workspace_states.py`](../verification/workspace_states.py) requires the two parts to refuse
twenty-three injected defects, at least one for each statement checked.

The paging search found one defect: an automatic grid that grew until its icons took fewer
pages left the desktop on a page that was gone, with nothing drawn.

The notifications have a search too, [`notify/reachable.rs`](../crates/fairing/src/notify/reachable.rs),
with three parts on the production types.

- **The centre.** Up to three rows of four ids from three sources, persistent or not, through
  every push, dismissal, clear-all and opening of the shade. Each step is held to a separate
  statement of the rows and the unread count it leaves, and the centre's own readings
  (`groups`, `group_len`, `unread`, `get`) to the rows it holds. That is 37,105 states,
  exhaustive within those bounds.
- **The toasts.** Two places and two waiting, five texts of which one has no timed expiry,
  with both overflow policies: a push, a tap, a frame, and a sleep until the next deadline.
  Toasts come up in their order with their whole hold, go only when their time is up or they
  were tapped, an older one is lifted by each one after it, every toast gets its turn, and a
  sleep the queue allows leaves it as every frame in between would have.
- **The banner.** Shown, updated, absorbed and dismissed, with a finger that rests, drags,
  lets go and taps, and a layout that keeps it off the screen. The hold runs down unless a
  finger rests on it, a release follows the third-of-the-way and fling rule, a banner goes
  only by leaving, one no finger is on is moving or on its clock, and it goes when left alone
  or kept off the screen. It says what it was shown with, or what an update of its own
  notification brought; another notification's update leaves its words.

The toasts and the banner run on whole 16 ms frames with two-frame tweens and holds of three
and four frames, with animations on and with `reduce`. A state is told apart by the frames
left on a hold and a position to an eighth of its travel; the drags and release velocities
are three samples each. The searches are complete for those and prove nothing about other
durations, frame times or fingers.

The shell joins the three to the shade. `m7_notify_fixes.rs` runs every history of five asks
— two notifications, their dismissal, the shade and time — through the real shell, 7,776
histories: a banner is up only for a notification that is held and never under the shade, a
new notification is the one on the banner, and the unread count is what arrived since the
shade was last opened.

[`workspace_states.py`](../verification/workspace_states.py) requires these to refuse
forty-seven injected defects, at least one for each statement checked.

The built-in prompt has one too, [`auth_histories.rs`](../crates/fairing/tests/auth_histories.rs).
It runs every history of five asks through the real shell in `prompt` mode with three levels,
371,293 histories: two actions behind different gates, a key into the prompt, the
authenticator granting each level or denying, an answer for a request long retired, lock,
logout, the host's cancel, and a wait of a second less and a second more than the session
timeout. After each ask six things are held to a separate statement: what ran, the level
held, the lock screen, the prompt, how many grants the shell told the authenticator it turned
down, and that no credential stays with the authenticator once its prompt has gone. An action
runs only at or above its gate, once, and after a grant only if it is the one that grant was
asked for; a grant counts only for the request that is current; lock, logout and the timeout
put the session back and drop what waited; the timeout runs from the last key or grant taken,
and not a second early. Every history of four asks, 28,561 of them, runs again with an
authenticator that answers a credential as it is handed over: with a refusal, and with each
level above the start.

`workspace_states.py access` requires it to refuse fifteen injected defects, each by the
statement and after the ask that the script names. The search found one defect: the host's
`cancel_authentication` took the lock screen down with no answer. It covers the default
`temporary` unlock within its hold, one authenticator with one method, and no token sessions,
lockout, idle lock, subject replacement or authenticator replacement;
`verification/src/sessions.rs` samples the routed token flow. The statement of the timeout
for a session nobody signed in to (the prompt stays) was written from what the shell does.

The notification searches found four defects: a notification the host dismissed kept its banner; a toast stayed
lifted after the one above it had gone; with `reduce` a tapped toast kept its place, and the
next one waiting, until some other frame came; and a banner a layout took off the screen
under a resting finger never timed out.

### What the proved functions are handed

A proof of `session_rules::transition` or `back_route::classify` says nothing about the
product until the product is shown to call it with its own state and to use what comes
back. That used to be checked by looking for text in the sources, which a comment or a
shadowed name satisfies. [`compiled_bindings.py`](../verification/compiled_bindings.py)
reads the compiled bodies of both profiles in the mediation run instead, following each
value back to the arguments, fields and calls it is made of:

- **Session.** Every atomic store in `session_shared` is listed with its field and value:
  `revoked` takes the proved revocation step's result, `revision` the two revisions
  `prepare_publication` returns, and the grant cells the pairs of the publication. The
  fields are private to the module, so nothing else writes them. A reader takes the
  revision, the grant, the deadline, the revocation and the revision again, each read
  after the one before on every path, and gives exactly those to `observe` and
  `permission_allows`; it is live only on `observe`'s `Ok`.
- **Authority.** `session_rules::authorize` has its three callers. Each reads the token
  again after the host's policy can have run, and with a token session there is no way to
  an answer around it. A queued operation is released only by `redeem`, on the live check.
  A controller cannot be cloned and ends its session when dropped.
- **Challenge.** An identity is the old value of one checked increment and is made nowhere
  else. The pending request is written from an issue, as nothing, or as what the proved
  response step hands back.
- **Back.** The eight predicates are the shell's own fields, read on each call; nothing
  else runs before the verdict; each verdict runs its one action.
- **No latch.** The deferral of ordinary input is written once a frame from that frame's
  readings, and a protected call is admitted on the context of that call.

- **Cleared prompt.** The joint-state proof stands `Open::clear` in as "nothing typed is
  left". The compiled body empties every `String` and `Vec<u8>` field of the prompt on its
  one path, and those fields are the five that take input.

- **Stubbed helpers.** The joint-state proof puts stubs in for six keyboard helpers and
  three workspace helpers and assumes each leaves the modelled state alone. Of every body
  each can run in the compiled product, none writes or lends for writing a visibility field
  of the keyboard, none replaces the overview or reaches a body that ends it, and a released
  press lets the key go on every path. The stand-in structs of that harness are still
  declared by hand.

- **The end of a session.** A token the shell reads as revoked, expired or on another clock
  is reset, and a reset takes the token out on every path; a busy reading keeps it. A
  reading on another clock is refused before the session is looked at. With token sessions
  the levels are never open, and the legacy grant is refused before the level rule is asked.
- **Declarations.** The token, the controller, the deadline, the session time and the
  pending request hold the fields the bindings rely on, and nothing outside their module
  can name them. Adding or removing a declaration cancels the request made for it. A
  protected value holds its requirement and its body, and no stored answer; it answers
  from the calling context each time, in token mode only.
- **The protected builder.** The fields of the builder that can hold a host callback are
  taken from the types the compiler lists, not from a list kept here; each is asked about,
  and a set one never reaches the passing return. A wallpaper is refused when its variant
  holds a callback or either half of a themed pair does. `build_protected` reads
  `session_tokens` first and builds only past the review. A protected shell is made in
  one function, wrapped only by the builder, and nothing returns the shell inside it.

- **Registration and deferred work.** A binding takes its gate from the value the
  application hands it and is made in one function. A protected shell passes a
  declaration to the shell inside only through its own `add`, which takes a protected
  value; the screen and element entries end there. A tile panel put behind a binding
  keeps only the wrapped body. A screen made by a factory is asked for under its
  requirement and run under it again. A protected callback is lent an icon set and
  painters made for that call, never the shell's. A queued setting is applied with the
  admission it was redeemed under, and a deferred one is sent under the origin of its
  latest request. The controller refuses a time from another clock before anything else.

- **The events of the challenge model.** Each write of the pending request is named as an
  event of `challenge_step`: an issue is `Issue`, and its counter is a static inside the
  issuing function, which no other function can name; a write of nothing is `Invalidate`;
  an answer is `Answer`, matched on the first field of the identity as the model is, and
  it leaves the pending request on `Ignored`, the same request on `Waiting` and nothing
  on `Completed`; no other body writes or borrows the slot, which is `Other`. The model
  is still hand-written: that `active` is the first field of the pending identity is a
  definition, not a theorem.

- **The writer machine.** [`verus/session.py`](../verification/verus/session.py) proves,
  for histories of any length and any number of readers, that a writer which only
  begins, stores a payload and commits, in that order, produces a history of the
  publication protocol, that the production revision step is its begin, and that an
  accepted observation whose loads fall anywhere in such a history read one payload with
  no publication open. Its premises are checked here: every function that stores to a
  session is entered with the controller held exclusively, a publication runs begin,
  write and commit in that order and does nothing after a refusal, and a controller is
  made in one place around a session made there, so no two hold one session. Four
  mutations of the machine (begin while a publication is open, a store that moves the
  revision, a commit of another revision, a begin on a stale revision) each break the
  lemma they are bound to.

  Two things are assumed, not proved. Atomic accesses with the sequentially consistent
  ordering have one total order in which a load returns the latest store: that is the
  memory model of the language, and it is what the bounded Loom scenarios exercise. And
  a reader's loads take their places in that order in program order. `unchanged_since`
  and `next_deadline` have no theorem of their own; the first follows from the same
  interval lemma, the second is not an authorization decision.

- **The pending slot.** [`verus/access.py`](../verification/verus/access.py) proves that
  every history of a machine holding what the product holds (the identity counter and the
  first field of the pending identity), stepped by the writes checked above, is a history
  of the lifecycle model, for any length; that the production response transition applied
  as the product applies it is its answer step; and that an identity the slot has let go
  is never held again. The lifecycle state is a stated function of the slot, no longer a
  definition beside it. Four mutations of the machine each break the lemma they are bound
  to. Assumed: the counter is read and stepped as one atomic operation.

- **The attempt count.** [`verus/access.py`](../verification/verus/access.py) proves, for
  the built-in table and histories of any length: in a stretch with no lockout and no
  grant of the table's highest level, fewer wrong attempts than the limit are answered as
  denied, whatever lower credentials are granted in between, because the next one locks; and a locked table grants nothing, right or wrong, before the time it names. The
  production counting and limit rules applied as the table applies them are the step of
  that machine. On the compiled table: the count, the set-aside count and the lock time
  are written only by those steps; a table still locked answers before it compares
  anything; a right credential sets the count aside only where its level is the highest any PIN or
  pattern of the table grants; a refused grant puts the set-aside count back and counts.
  Five mutations of the machine and six compiled defects are refused. Not proved: that adding the lock
  to the time does not overflow. The clock of the shell only goes forward (next item); a caller
  that uses the table outside the shell must give it such a time. The cost of
  counting this way: wrong tries by holders of lower credentials add up across their
  sessions until a lockout or a login at the highest level, and a holder of the highest
  credential can still empty the count for anyone.

- **Timeout, idle lock and the order of an update.** On the compiled kernel: a session
  whose quiet time has reached the timeout while away from the starting subject is reset,
  with the quiet time measured from the last recorded activity; the idle lock is asked
  for when the quiet time reaches its setting and then not again until activity clears
  the mark, which nothing else sets. On the compiled shell: the timeout and the idle lock
  are asked only from the stage that ends overdue sessions; that stage runs before
  commands are drained, pending settings reconciled and activity recorded; and a frame
  runs only the six reviewed preparations before it. The clock those stages are given
  only goes forward: both of its writes add a length of time to it. A time of activity
  later than now, which an integrator can stamp from the wall clock, is read as now, and
  [`verus/access.py`](../verification/verus/access.py) proves that then, whatever was
  stamped before, a session no one touches from one tick on is ended by any tick the
  timeout past it. Five compiled defects and two mutations are refused.
  Not shown: that the host's frame times add up to real time, or that reported activity
  was real input.

- **The level a session holds.** The same file proves, for a level-mode session in either
  unlock mode and histories of any length: the end of a temporary unlock never raises the
  level and leaves none that has run out; a switch session never holds one; however many
  temporary unlocks are stacked, the level that comes back is the one from before the
  first; and the level rises only by a grant the production rule allows, by the
  integrator, or by a reset to a higher starting level. On the compiled bodies: the
  subject and the temporary unlock are written only by those steps, by the configured
  mode, and the shell takes a grant only past the grant rule asked of the level held and
  the level granted. Four mutations and five compiled defects are refused.

- **Progress.** Every loop of the compiled product, in both profiles, is taken apart: each
  way round must use something up that nothing on that way puts back. Almost all go
  through a finite standard iterator made outside the loop. The rest are named with what
  they spend: a parent of a borrowed path, an item of their own list, a lower drawing
  tier, a counter, or an exchange that fails only when another thread's succeeded (so
  those three are lock-free, not bounded). Two loops run over an iterator the caller hands
  over, and reading a configuration ends when the input does. An update, a frame and the
  settling of requests go through all of their stages in order on every way to their
  return; the one frame that stops early is the one still waiting for its fonts. Six
  compiled defects are refused. Not covered: the loops of dependencies
  and of host callbacks, and that a promised interaction is taken within a bounded number
  of frames.

- **Recursion.** [`recursion.py`](../verification/recursion.py) builds the call graph of
  both compiled crates and errs towards too many edges: a call on a type parameter goes to
  every implementation the types named on the way can stand for, one through a trait object
  to every implementation of the trait, a stored function to every function stored under
  its signature wherever one is handed over, a library call to every library trait of the
  types handed to it, and a dropped value to its destructors. Each cycle left must end for
  one of four checked reasons. Seven hand themselves only a proper part of the value they
  were given or count their depth against a constant (element trees, wallpaper pairs, shape
  groups, the font folder walk). A gate is entered once and comes back as a path. What a
  lock put off is taken out before it is launched, and nothing between that launch and the
  next time it is asked for puts anything in, so a launch made from there launches nothing
  further. Writing airplane mode no longer calls itself for its two radios. Eleven compiled
  defects are refused, one for each reason and each kind of edge. A method called on a type
  parameter acts on a type inside the caller's own, and the compiler accepts only finitely
  many types, so such steps alone cannot go on. Not covered: the depth of a structure the
  host nests, which costs stack in proportion, and what dependencies and host code call.

- **Panics.** [`panics.py`](../verification/panics.py) reads every compiled body of both
  crates, built with overflow checks, and refuses one that can panic. The compiler's own
  assertions (overflow, a zero divisor, an index, a shift) must be impossible for every value
  the operands can hold; those values are followed from where they are made, and a value that
  is not understood can be anything its type allows. A standard-library function must be
  listed in [`panic-calls.json`](../verification/panic-calls.json): it returns for every
  argument, or it can panic and names the rule that each call is held to (an index compared
  with the length of the same list, constant bounds in order, a divisor of at least one, a
  borrow around which nothing borrows again). An unlisted one is refused, which is also how
  `unwrap`, `panic!`, slicing by an index and `RefCell::borrow` are kept out.
  [`test_panics.py`](../verification/test_panics.py) compiles thirty-one ways to panic into
  the product at once and requires each to be named and nothing else. Assumed: a 64-bit
  target, and no list or count of 2^63 steps; memory for what is asked of the allocator; a
  thread that is not being torn down; and that egui, the other dependencies and host code
  return. egui checks some arguments in builds with debug assertions only (a colour factor
  that is negative, a rectangle that is not a number) and looks a text style up in the
  installed style; those are egui's conditions and are not checked here. Where a panic comes
  from there after all, the frame contains it and the shell is quarantined.

- **Work that waits.** The places that hold a request, a command, stamped work or a
  stamp are read from the type inventory and must be the reviewed ones; a new holder is
  refused. Nothing a request or a command can hold, through any product type, is an
  executable or a verdict. Requests are taken out in one body and commands in one, and
  each reads the session immediately before it looks at an item. Stamped work has no
  reader but its redemption, so an arm that skips it only drops the work. Unstamped
  work is handed to the reviewed operations and to nothing else; that each of those
  decides for itself is the compiled-effect certificate's claim, not this one's. What
  follows a lock is stored only by the request for it, dropped before a session is
  reset on logout, and run only after the access rule is asked again.

[`test_compiled_bindings.py`](../verification/test_compiled_bindings.py) compiles ninety-one
defects into the product and requires the refusal that names each. `session_bindings.py`
and `protected_bindings.py` no longer match text; they only list the files the receipts
depend on.

### Changes to the access kernel's state

The protected-contract check finds every call from outside `fairing::access` to a kernel
body that writes `Access`, from the compiled MIR and whatever the method is called
([`effect_gate.py`](../verification/effect_gate.py)). Each call is then settled by what it
hands over ([`auth_flow.py`](../verification/auth_flow.py)):

- `Access::unlock` is given the completed outcome's subject, on the true side of the branch
  on `rules::grant_allowed` for that subject's level, and nowhere else.
- A subject or policy comes from the host's own public method or command queue; a credential
  batch is what the kernel's admission returned.
- Every other call hands over a time and at most a constant reason. For those,
  [`kernel_frame.py`](../verification/kernel_frame.py) reads the compiled body of the
  method and of each kernel method it passes `self` to, and accepts it only when every write
  is in its table: the subject set to the starting subject or to the one kept in the
  session's own elevation; the token, the elevation or the pending subject change emptied;
  quarantine or mediation set; a clock field set from the caller's time; or a field that no
  compiled decision function (`allows`, `allows_name`, `still_allows_operation`,
  `authority_stamp`) reads. The two id counters are accepted when their one atomic
  operation is a `fetch_update` whose step is a `checked_add`.

So a call that carries no authority leaves the session at the subject it had, the starting
subject, or the subject held before a temporary unlock, with no token it did not have. The
methods that do grant (`unlock`, `set_subject_at`, `install_session`, `set_policy`) are
refused by the same table and stand on their call-site findings. Injected defects
(`KernelFrameControls` in [`test_effect_gate.py`](../verification/test_effect_gate.py))
cover a subject from the caller, quarantine lifted, a token put back, the policy, the
starting subject or an elevation written, a clock set from stored state, the state handed
to other code or borrowed out of sight, a decision function that starts to read a
bookkeeping field, and a counter that wraps or is set.

Not shown: that the times the host reports add up to real time, or that reported activity was
real input. That the clock of the shell only goes forward, and the order in which the shell
calls these methods, are checked under "Timeout, idle lock and the order of an update".

### Trust boundaries and what is left to prove

The report keeps two lists apart. `trust_boundaries` is what Fairing does not implement:
each entry names the party, the assumption made about it, what Fairing checks on its own side
of the call, and the evidence for that check. A trust boundary is not a proof and discharges
nothing. `unproved_boundaries` is Fairing's own code that is not proved yet.

| Trust boundary | Assumed | Fairing's side |
|---|---|---|
| Application callback bodies, host hooks, destructors | A body returns and does what its author intends with what it was handed | A protected callback is entered only through an admission checked for that call; a denied dispatch runs no body; a panic is contained |
| Authenticators, credential administration, session issuers | Credentials are verified and only entitled permissions are granted | An answer counts only for the current request and consumes it; grants follow the level and lock rules; a request is retired before anything else is accepted |
| Standard library atomics, the clock, the scheduler | SeqCst is sequentially consistent, the clock does not go back, a woken host runs a frame | One session clock, foreign samples refused, single-writer publication |
| egui | Hit testing, layout, clipping, z-order, focus and capture deliver input to the widget acted on; memory keeps one entry per type and id | Admission only for a live lease and a fresh press; a payload returns only for its id; raw input reaches a protected field only through the kernel |

Fairing's own code still to prove:

- Of its deferred work, only the outputs: an event already handed to the host is not recalled
  when the session ends. The queues themselves are checked on the compiled product (see
  "Work that waits" above).
- Of the authentication lifecycle, that the authenticator hears of the right refusals and is
  left with the right credential after histories longer than those searched. The shell's own
  state, the pending slot, the attempt count (one count for PINs and patterns), the timeout
  and the held level in both unlock modes are proved for histories of any length.
- For its atomic publication, only what the memory model is assumed to give: one total order
  of sequentially consistent accesses, with a reader's loads in program order. Given that,
  the writer machine above is proved for histories of any length; Loom covers bounded scenarios
  of the assumption itself.
- The rest of the joint abstraction: task and stack transitions with more than four tasks, six
  screens or a task more than three deep (up to that they are checked for histories of any length), desktop placement and paging beyond the bounds above, notifications beyond the
  bounds above, per-widget state beyond the retained-owner protocol, caller fields,
  and spring convergence in `f32`.
- Its adapter from egui responses and events to kernel admissions, as operability: that a
  promised input reaches its operation, for every response. This needs a model of egui's hit
  testing. The safety direction (no response reaches a protected effect unadmitted) is the
  sealed dispatch shape and the compiled-effect certificate, checked in the mediation run.
- That every promised interaction is taken within a bounded number of frames. Loops,
  recursions, panics and the stages of each update and frame are checked (see "Progress",
  "Recursion" and "Panics" above).

`--require-whole-app` reports `OPEN_PROOF_OBLIGATIONS` for these missing contracts,
separately from Kani/Verus proof results.
