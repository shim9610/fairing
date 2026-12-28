# Public API contracts and verification

The [memory guide](memory-limits.md) defines the owned storage and CPU raster paths
covered by the resource-failure contracts below.

The assurance suite checks the contracts below against the production sources
and public APIs. The table distinguishes exhaustive decision proofs from
generated or bounded executions. Production mutation controls check verifier
rejection or failed native tests with expected diagnostic markers, as described below.

Open whole-application proof obligations are listed in
[formal operability](formal-operability.md).

## Contract map

| Documented contract | Production path | Executable evidence |
| --- | --- | --- |
| Typed application elements require a permission binding; denied protected dispatch does not invoke the body or return its payload | `ProtectedShell::add`, `Protected<P, T>`, `PermissionBinding`, `protected_dispatch::admitted/invoke` ([typed requirements](session-tokens.md#typed-permission-requirements)) | Exact admission predicate in Kani/Verus; source-bound Kani clients check actual callback branches; the [common mediation contract](protected-contracts.md) connects the shared kernel to all compiler-discovered protected entries. Positive/compile-fail binding and external-element clients; guarded adapter witnesses, independent fixed/generated value-based dispatch histories, Miri scope and production mutation controls. Raw effects inside admitted callbacks remain trusted. |
| Application-owned permission values govern library-owned element measurement, layout and paint; denied children reserve no space or gaps, and stale authority/metadata plans do not paint | `PermissionKey`, `ElementTree::prepare`, `Plan::validate/paint`, `ProtectedShell::add_screen/add_elements`, token-mode nav placement | External enum/trait integration, nested reflow and identity witnesses, measurement/paint revocation, revision/metadata drift and invalid-size regressions. Eight connected production mutations test this refactor. Five source-bound layout-token harnesses, eleven proof mutations and compiled verdict-use checks cover the frame/time/authority binding. The restricted metadata checker covers selected workspace implementations; the [common mediation contract](protected-contracts.md) separately proves the shared kernel and checks all compiler-discovered protected entry paths. |
| Permission declaration/mapping methods return metadata without effects or divergence in the accepted subset | `verification/check_extension.py`, compiled-MIR metadata driver ([usage and scope](permission-metadata-check.md)) | Production workspace methods and available helpers checked; one accepted external enum/field client and six rejected effect/divergence/missing-method clients. Imported implementation crates, business mappings and callback coverage require separate evidence. |
| Optional application transport traits support ownership transfer/refusal, caller-scoped borrows and trait objects without imposed Clone/Send/Sync/static bounds | `bridge::CommandSink`, `UpdateSource` ([service guide](guide/06-services.md#application-owned-uibusiness-boundary)) | `tests/bridge.rs`: three public-API tests use caller adapters to check non-Clone/non-Send payload ownership and buffer identity, borrowed mutable messages, and empty/closed receive distinctions. These establish interface usability, not arbitrary adapter delivery, lock freedom or timing guarantees. |
| Issuer-owned sessions expose read-only tokens, independent explicit permissions, terminal revocation and exact grant deadlines | `access::SessionController` / `SessionToken`, token-mode `Access::allows`, shell auth/update/dispatch | Seven production functions checked with Kani and Verus, including revision preparation for the typed publisher. Verus trace lemmas, three Loom scenarios using actual atomics, capability and history tests, Miri, fuzzing and product mutation checks also cover this contract. [Scope and assumptions](session-tokens.md#security-evidence-and-assumptions). |
| Runtime unwind faults latch dispatch off, deny gates and discard partial viewport/platform output; no automatic callback replay | Shell runtime boundaries, runner adapters, Access quarantine, BoundedInbox::close_admission | runtime_faults integration tests inject UI/borrowed-state/direct/queued/backend faults; runner tests inject event/raw-UI faults; approved-payload cleanup and subprocess controls for aborting/double-panicking unknown destructors. Requires unwind; no business rollback or universal OOM claim. |
| Shell replacement closes old admission before construction, never replays old work, and leaves dispatch blocked on failure; recovery UI and restart policy are independent | Shell::restart_with, RecoveryUi, runner recovery callbacks | runtime_faults exercises factory errors/unwinds, rejected replacements, old-shell disposal faults and real button input; runner tests exercise automatic, request-based and failing recovery callbacks. No business/context rollback; unwind-only boundary. |
| Icon storage failure reclaims older cache entries or omits the path; dismissal event allocation failure preserves notification/unread state; failed command factories release their slot | try_flatten, IconCache::try_get, Shell::try_dismiss_notification, ShellHandle::try_send_fallible_with | Real 16/64 MiB one-byte-exhaustion tests exercise zero-allocation cache hits, cold-icon refusal, reclamation, dismissal retry and no rejection logger calls. Stock-egui frame exhaustion is a separate failing negative control, not an acceptance result. |
| Legacy level mode: ordered gates, explicit assignments and unknown-gate defaults; a single configured level or off mode bypasses the legacy policy | `Access::allows`, `LevelPolicy::allows/required` ([access guide §1–4](guide/05-access-control.md)) | Kani `ordered_gates_are_monotone_and_reflexive`; Verus `level_allows`; generated `public_access` includes Unicode/empty/unknown names and real level names preceding top/bottom aliases |
| A grant must name an existing level, cannot demote an unlock session, and may equal the current level only on a lock screen | `Shell::apply_auth_completion` → `access::rules::grant_allowed` ([access guide §5](guide/05-access-control.md)) | Kani `grants_cannot_use_unknown_or_lower_levels`; Verus `grant_allowed`; `public_grants` exercises actual table lookup, prompt purpose and continuation dispatch |
| Direct and queued actions, screens and setting writes check their gate when executed; changing policy revokes open screens | `Shell::launch/set_setting`, `ShellHandle`, `revalidate_access` ([access guide §2.3](guide/05-access-control.md)) | `public_shell_ordering` tracks independent expected action counts/settings through up to 32 operations; same-sender subject/launch order; gate-bypass mutation must fail screen revocation |
| Authentication continuation re-enters the launch gate; request identity, gate and exact continuation remain one pending authorization; a changed continuation, named declaration replacement or session boundary cancels the old check before polling | `PendingAuthorization`, `ResponseTransition`, `CompletedAuthorization`, `cancel_authorization_for_decl`, `observe_subject_change` ([access guide §5](guide/05-access-control.md)) | Kani and Verus check the production transfer of the owned request and terminal answer. `timing_access_regressions` and routed state histories check shell-side retention, cancellation and completion. |
| Overdue session timeout, temporary elevation and idle lock precede queued privileged work and fresh input | Frame state/expiry and access timers ([access guide §7](guide/05-access-control.md)) | `public_expiry` and fixed cases at deadline −1 ms, exactly at the deadline and +1 ms, with and without fresh input; check action refusal, unchanged setting and screen eviction |
| Correlated replies cannot complete a canceled/replaced challenge, target a different continuation or replay a continuation; queue batches preserve execution-time gates and FIFO admission | `AuthRequestId::transition` → `transition_response`, `PendingAuthorization`, `Shell::drain_commands/tick_access` | Kani/Verus check the identity-and-current-target decision and consumption of a matching terminal reply. Product mutation checks cover omitted correlation, same-gate target rebinding, host-lock cancellation and deferred work after declaration replacement or removal. The `transitions` suite compares the real shell with an independent oracle across 8,748 matrix traces and 128 generated traces, with a Miri replay and twelve deadline cases. |
| PIN and pattern attempts share the stricter allowance and longer lockout; refused grants restore their cleared attempt history; reopening does not reset lockout | `PinTable::submit/refused` ([access guide §5](guide/05-access-control.md)) | `public_authentication` uses an independent attempt/deadline model for up to 64 operations; Miri fixed sequences include lock expiry equality and mixed methods |
| Failure accounting cannot wrap; the attempt limit is inclusive | `PinTable::fail` → `next_failure/lockout_reached` | Kani `failure_accounting_never_wraps`, `lockout_is_inclusive_and_cannot_be_disabled_by_more_failures`; Verus contracts on both real functions; product regression at `u32::MAX` |
| Accepted Boolean settings coalesce to the latest target and wait for the previous backend acknowledgement | `set_setting` → pending Boolean handling ([services guide §5](guide/06-services.md)) | Existing Kani/Verus ACK proofs plus `public_backend_ordering`: actual `ShellHandle`, setting gates and a recording delayed Wi-Fi backend; no overlapping writes and exact independent expected dispatch list |
| Inbox receive APIs report empty/disconnected rather than waiting for messages; messages retain per-sender order | `Inbox::pair/try_recv/drain` ([screen guide](guide/02-screens.md)) | Two Loom scenarios: early/final drain, and a concurrent consumer with two senders/three messages; native and Miri run the same source with real channels; a drop-message mutation must fail |
| Bounded admission shares capacity across clones, preserves rejected ownership, skips rejected factories and returns slots; update budget preserves accepted order | `Inbox::bounded`, `ShellHandle::try_send*`, builder limits ([memory limits](memory-limits.md)) | `public_memory` FIFO oracle; native/Miri close races and factory unwinding; Loom atomic-admission scenarios; shell cap-2/budget-1 integration regression |
| Message-based mocks default to bounded storage and finite polls; explicit unbounded storage keeps finite work, full batches schedule continuation, and zero budgets pause without spinning | `MockControl::try_send`, mock `with_inbox` constructors, `MockInbox`, `Backend::next_wake` ([service guide](guide/06-services.md#bounded-service-channels)) | Product `services::mock::inbox_tests`: all six default capacities and per-poll limits, FIFO continuation, pause/resume with existing controls, rejected payload ownership/disconnect, timed scan progress under backlog and invalid capacity |
| Inline pool handles remain pool-specific and removed generations never revive | `FixedPool`, `next_generation` ([memory limits](memory-limits.md)) | `public_memory` live/stale/foreign-key model, Miri and API fuzzer; Kani four-operation two-slot sequences and all u64 generations; Verus exact generation body; both reject generation wrap |
| Display retention refuses or defers optional work under pressure; diagnostic allocator stays outside product graphs | `try_toast/try_notify`, ToastQueue, NotificationCenter ([memory limits](memory-limits.md)) | `public_display` and hard-cap notification properties, native/Miri fixed cases, real 16/64 MiB exhausted-arena factory/text failures, continued preallocated queue work and display resumption; BOM gate rejects diagnostic allocator edges in either product |
| Newest-only inline display retention and clipped chronological views; bounded CPU preview/warning have no allocation or font dependency | `memory::DisplayWindow`, `paint_image_preview`, `paint_display_warning` ([memory guide](memory-limits.md)) | Native FIFO oracle including zero capacity, privacy and geometry cases; generated/Miri/fuzz API contracts; Kani four arbitrary samples in a two-slot window; Verus exact viewport arithmetic over usize inputs; both reject a broken clipping body; real 16/64 MiB exhaustion keeps CPU warning/preview and 10,000 work commands running with zero allocations |
| Pending display loss never evicts an accepted device command; optional backdrop processing refuses allocation failure | `ToastQueue` KeepLatest, Shell builder/status, actual card-frost source | Latest-display/command integration regression; invalid/duplicate input retention tests; actual exhausted-arena oldest-text replacement, skipped text/blur work; bounded/invalid-image processor tests |
| Notification ids deduplicate; source groups stay contiguous; persistent items resist dismissal; hard caps include persistent entries, refusing new overflow; gated content hides | `NotificationCenter`, `shows_content` ([notification source](../crates/fairing/src/notify/center.rs)) | `public_notifications` checks invariants after up to 64 operations; fixed persistent-flood/refusal regressions; Miri, libFuzzer and a cap-removal mutation |
| Back routing covers every valuation of its observed predicates, selects exactly one group and dispatches each independently permitted Back to its specified target | `Shell::back_in` → `back_route::classify/dispatch` | Kani three harnesses and Verus contracts on exact source; all 256 predicate valuations and nine disjoint groups; both reject a missing group and a refused permitted operation; native field/keyboard controls reject wrong snapshot binding and an omitted hide call. This is dispatch, not whole-UI operability. |
| Retained interaction owners have a total, disjoint state partition; every independently promised lifecycle operation has its specified immediate outcome | Private `interaction::rules` kernel and egui owner adapter | Kani four harnesses; Verus exact-source membership/admission/outcome/lifetime contracts over all raw protocol predicates and u64 timestamps. Native 448 dropdown histories/896 recovery suffixes plus other retained-owner witnesses; source inventory and four production-wiring controls. See [formal operability](formal-operability.md) for concrete refinement boundaries. |
| A completed service-poll pass calls each installed backend once with the supplied time and selects the minimum reported deadline | `Services::poll/custom` ([services guide §1](guide/06-services.md)) | `public_services`, two independently recorded backend types; Miri fixed deadline/missing-deadline cases |
| UTC conversion saturates, calendar fields are valid, formatting clears a reused buffer and changing hour convention preserves shape | `WallTime`, `ClockFormat` ([services guide: clocks](guide/06-services.md)) | `public_calendar` with arbitrary u64/i32 inputs, inverse Gregorian conversion and all formats; Miri boundary values and API fuzzer |
| Pixel conversion clamps; changing a container changes fractional references without changing physical, finger or text terms | `round_u8/round_i8`, `Dim`, `Scale::in_container` ([unit source](../crates/fairing-widgets/src/unit.rs)) | `public_units` uses arbitrary f32 bit patterns, NaN/infinities and arbitrary u16 dimensions; Miri/fuzzer; compile-fail anchor contracts remain in product documentation tests |
| Invalid ratios/grid dimensions fail validation; malformed configuration and credential debug/error output do not reveal entered secrets | `ShellConfig::from_toml`, `Access::from_config`, `Credential::Debug` ([configuration guide](guide/07-config-reference.md)) | Generated `public_configuration`, `credential_debug_is_independent_of_contents`, parser/redaction properties, Miri fixed cases and parser/API fuzz targets |
| Tool dependencies stay outside product packages; dependency inventories match the locked target/feature graph | Published manifests, primary lockfile and package BOMs | Input approvals/audit/deny; eight product and eight diagnostic/utility CycloneDX BOMs, official schema validation and reconciliation with Cargo normal/build edges |

Test names in this table are in
[`verification/src/api.rs`](../verification/src/api.rs),
[`src/lib.rs`](../verification/src/lib.rs) and the
[`Kani harnesses`](../verification/kani_access.rs). Verus checks the exact
production bodies in [`access/rules.rs`](../crates/fairing/src/access/rules.rs);
the adapter adds contracts and visibility only. Kani/Verus also check the
original ACK kernel.

The actual retained `Session`/`Capture`/`HoldPhase` carriers and their conversion to
protocol state are now direct verifier inputs. The generic proof quantifies over
all animation/value payload types; unbounded sequence composition is a separate
lemma. Compiler-derived private type inventories guard declaration coverage in
minimal/all-feature Linux builds. The joint-state proof covers the shell owners that
Back acts on, their closing states, the gesture recognizer and the egui map adapter,
not the entire shell, layout and application callbacks; see
[concrete correspondence](formal-operability.md#concrete-carrier-correspondence).

## Bounds and assumptions

- The component pipeline verifies the Kani harnesses and Verus functions that `verification/proofs.py`
  compiles: contracts on production functions, quiet-pass progress, concrete-carrier
  obligations, and history lemmas for sessions, their publication, the pending request,
  the attempt count, the held level and the timeout.
  The common mediation gate adds source-bound Kani harnesses, among them the nested
  scope composition, and the unbounded ancestor-path, scope-node and scope-chain proofs; its compiler
  certificate checks protected routing in both feature profiles.
  Pool sequence proof is bounded to four operations on a two-slot u8 pool; the generation
  decision covers all u64 values. Kani treats pool-identity atomics sequentially;
  it does not prove concurrent identity creation. The access rules cover all u16 levels, all u32 counter values and every
  optional attempt limit. They are exhaustive decision proofs, not a proof of
  the complete egui application.
- The command/reply oracle checks 8,748 fixed matrix traces and 128 generated traces
  of at most 96 operations (CI overrides the generated count to 512), plus twelve
  queued-work/session-deadline scenarios.
  It compares observable effects after every operation and requires a successful retry
  without restarting away the current state. One fixed trace also runs under Miri;
  ASan fuzzing reuses the oracle. See [the exact matrix](ui-reachability.md#commandreply-transition-oracle).
- Native tests contain sixteen properties with 512 cases each and four shell
  properties with a default of 64 cases each, using seed 20261101. CI sets
  `PROPTEST_CASES=512`, overriding every generated property's default. Operation sequences cap
  at 32 shell/backend operations or 64 non-UI operations. Fixed cases ensure
  the important deadline/credential boundaries execute regardless of the seed.
- UI reachability adds 192 fixed viewport/history/modal/motion/input/density combinations,
  96 generated histories by default (512 in CI, up to 16 operations), twelve required pointer-input edges and
  24 refusal/lockout/recovery configurations. The actual
  shell must resume ordinary UI on a quiet pass and satisfy each edge after intentional
  blockers stand aside. Kani/Verus prove the shared input decision, not the rendered
  correspondence; native witnesses check that separately. See [UI reachability](ui-reachability.md).
- Miri interprets thirty-two assurance tests, six production storage-adapter tests, eight issuer-admin tests, one typed-scope test and the production supported-payload cleanup test
  with normal isolation, validity and race
  checks. It covers the actual Access, PinTable, notification, calendar, unit,
  service, fixed-pool and bounded/unbounded Inbox APIs, plus a fixed logic-only
  command/reply/replacement trace. It does not interpret the complete shell rendering
  path; generated cases run natively.
- Loom exhausts its seven bounded scenarios without a preemption/permutation/time
  cap. The larger scenario has four threads including the caller. The branch
  safety limit is 1,000 and exceeding it fails. Loom 0.7.3 does not model the exact
  empty/disconnected error distinction. The bounded transport substitutes a model
  channel (Loom has no sync_channel) while retaining production admission atomics.
  A close-after-drain model avoids the stub's failed-send/destruction miscount;
  real concurrent close uses native channels and Miri. These are not proofs of
  std's channel internals or of the optional allocator.
- The delayed backend model acknowledges one command at a time. Accepted,
  previously authorized intent may finish after a later subject change; newly
  denied writes do not change that intent. A fresh failure is terminal in the
  ACK-kernel model. Integrators must honor these backend assumptions.
- Authentication replies carry an opaque Fairing-issued request token. The shell checks
  that token against the active request and consumes terminal responses once. Backends
  retain the original token with asynchronous work, including work completing after cancel.
  Tokens correlate trusted backend results; they do not authenticate a network peer.

- Generated deadline cases exercise the deterministic frame-only timeline.
  Integer-second deadlines are exact; the ±1 ms probes allow less than 1 µs
  of interval rounding in the frame's f32 representation. Existing product
  background/logic-only regressions continue in the strict audit.
- ASan (AddressSanitizer) campaigns run 20,000 ACK inputs, 10,000 parser inputs,
  10,000 public non-UI API inputs, 2,000 shell/backend/grant inputs and 2,000 routed
  authentication inputs.

Rendering, arbitrary gestures, every optional runner/platform combination,
integrator callbacks, schedulability and hardware behavior are covered only
to the extent of the existing product tests and audits. They have no new
universal proof here. SBOM validation establishes inventory structure and
graph consistency, not runtime behavior.

The session extension adds ten semantic mutations rejected by both verifiers,
mutations of the actual storage and of recalled answers rejected by Kani, and
six product-connected controls for revocation, issued authority, policy narrowing,
temporary expiry, local detachment and post-policy revalidation. See [session tokens](session-tokens.md).

The typed extension adds two admission mutations rejected by both verifiers and
one actual callback-branch mutation rejected by Kani. Three product controls also
remove dispatch guarding, lose the guard during action erasure, or omit the
post-factory recheck. Admission proofs do not constrain arbitrary effects inside
an admitted callback or establish complete information-flow confinement.

## Controls and coverage

The public-host rendering histories in `verification/src/protected_rendering.rs`
exercise declared-screen UI/lifecycle/Back/result hooks, reject metadata drift and
expiry, and inspect actual painted output from nested element trees as grants
change. Revocation during measurement must block sibling measurement and painting.
`verification/coverage-policy.json` requires line and function floors for these
mediation modules alongside the existing API-contract production paths. Missing
modules and coverage below a reviewed floor fail the gate. New source files under
the mediation module require policy entries before the gate can pass. These measurements
describe this API suite; product unit tests have separate coverage.

`verification/control-bindings.json` lists every control of `verification/proofs.py` and
what it must break: the Kani harnesses, or the functions Verus cannot prove. Decision
mutations are checked by both verifiers; storage and callback mutations by Kani alone;
mutations of history lemmas by Verus alone. The joint-state and authentication-shell
proofs have their own controls in the same file. The shared set includes these
component mutations:
reversed ACK condition, stale-response acceptance, reversed level order, accepting
an unknown grant, wrapping failure count, excluding lockout equality, wrapping a
pool generation, broken display clipping, excessive input deferral, modal capture, a missing Back group, ignoring a permitted Back operation, accepting future owner timestamps, retaining an expired owner, refusing a new start due to stale ownership, retaining activity after completion, ignoring concrete disablement, confusing cached/active holds, reusing capture on a fresh unowned press, losing the completion latch, treating arbitrary cached animation as capture, and three that send a keyboard edit to another owner, scope or target.
It also includes ten session decision mutations and two protected-admission
predicate mutations. The Kani-only set checks concrete atomic-storage and
recalled-answer mutations and one protected callback-invocation mutation. The common mediation
pipeline has its own kernel/path and compiled-routing controls; those are not
in that file. The controls require a semantic verification error; compilation errors fail
the control instead of counting as a successful rejection.

`verification/controls.py` copies the sources into a disposable directory,
checks a passing baseline, then breaks production gate delegation,
notification cap enforcement, bounded factory admission, Inbox delivery, input progress,
modal priority, response correlation, the per-update command budget, deadline ordering, Back snapshot binding, Back handler execution, retained-owner expiration, numeric caller-value validation, active hold admission, wheel capture admission, restoration delegation, fresh-pointer projection, capture-result application and completion latching separately. The matching
public API/Loom test must exit unsuccessfully, with `test result: FAILED` and the
control's expected diagnostic marker in its log. This check does not establish
that the marker belongs to the failing assertion; that relationship requires log
inspection. Working sources and published dependencies remain intact.

The Back default control calls the real default `Screen::on_back` implementation
and changes its result from `Pop` to `Consumed` in the disposable source copy.
The matching test must fail; comparing enum constants alone would miss that bug.

Six additional native controls reconnect the former 32-slot pane spacing or
freeze switch, slider, list-row, lock-badge and shade geometry inputs. Their real headless witnesses
must fail on layer aliasing or painted geometry/text positions. The component
checks inspect rendered output rather than calculating expected geometry from
configuration metadata.

`verification/coverage.py` reports product code executed by the contract suite.
It fails if any of the declared production modules has no executed source
lines. cargo-llvm-cov's dependency selection must explicitly instrument both
product crates; its default dependency-path filter excludes non-registry
dependencies. The command therefore disables that default report filter and
the script selects canonical product source paths from the raw export.
This is distinct from the whole product unit/integration coverage in the
Ferrocene workflow. Both raw and per-file exports are retained, with no
arbitrary certification threshold. The latest API-suite totals are retained in the workflow coverage artifact;
this targeted figure is separate from the full product test suite and is not
claimed as whole-API coverage. Fresh coverage artifacts record totals per commit; earlier percentages describe
the previous allocator prototype. The isolated diagnostic allocator is outside
product API coverage.

## Defects found while checking the contracts

The original failure count used `failures += 1`. Kani produced an overflow
counterexample at `u32::MAX`. Saturating accounting preserves the attempt
history, including the restoration performed by `refused`.

The notification cap was applied only to newly inserted ids. With a cap of
one, insert two persistent ids and update one to be dismissible: the old
implementation retained two items even though one could be dropped.
proptest reduced this to three push/update operations. Updates initially reapplied the oldest-non-persistent eviction rule. The later
memory-pressure correction makes the cap hard even for persistent entries,
refusing protected overflow before insertion. Both rules have product regressions
and the hard-cap bypass must fail its negative control.

## Run

See [the tool installation and workflow guide](rust-assurance.md) first.

```sh
python3 verification/check-inputs.py
python3 verification/install.py all
python3 verification/proofs.py
PROPTEST_CASES=512 PROPTEST_RNG_SEED=20261101 \
  cargo test --locked --manifest-path verification/Cargo.toml --lib
RUSTFLAGS='--cfg fairing_loom' \
  cargo test --locked --manifest-path verification/Cargo.toml \
  --no-default-features --features loom --lib
MIRIFLAGS='-Zmiri-seed=0' cargo +nightly-2026-10-30 miri test \
  --locked --manifest-path verification/Cargo.toml --lib
python3 verification/controls.py
python3 verification/fuzz.py
python3 verification/coverage.py
```

CI uploads contract controls, per-module coverage, proof controls, Miri/Loom
logs, fuzz corpora and BOMs. Results identify the checked contracts, source
revision and configuration.

## Panic payload contract

Only `String`, `&'static str` and `recovery::PanicCode` payloads are supported for
cleanup. Expected API failures use typed return values. Unknown payload destructors
are not invoked: those objects are retained and counted, including across shell
replacement. Retained unknown payloads have no fixed bound.
`PanicCleanupStats::released` replaces the earlier experimental `cleanup_panics`
counter; `last_code` is a process-wide diagnostic, not a per-shell fault association.
The numeric payload type provides no helper for initiating a panic inside Fairing.
The dedicated Miri test checks supported payload cleanup with leak checking enabled;
unknown-payload controls run natively in subprocesses because retaining those objects
is intentional and not a leak-free contract. A local negative control which executed
unknown destructors was rejected by the aborting-destructor regression.

## Gesture ownership and current geometry

Region placement uses current shell/pane geometry and the keyboard band. Guards receive
current area state before user drawing and are retired when inactive or removed. The
gesture engine retains press ownership; a region-owned press cannot also advance a hidden
corner sequence. Knock travel records maximum observed displacement, including out-and-back
strokes. The emergency hold remains independent of region ownership.

Since egui hit-tests previous-pass widgets before `Shell::frame`, a changed region map
claiming a fresh press causes ordinary UI callbacks to be omitted for that pass. Guards
and region callbacks still run; backend/authorization processing and queued work have
already run, and a repaint is requested. Tests cover immediate press/release over an
existing button, moving a region, stale held-button repeat, resize/policy/keyboard changes,
region removal before release and ordinary input resuming after omission. This does not
replay input or provide atomic rerouting to widgets outside a claimed region.

## UI progress and required input paths

The production `shell/input_route.rs` decision is shared by the shell, Kani, Verus
and Miri. The required twelve-edge UI fixture uses real egui buttons, Cancel, on-screen
PIN keys and a region action; it never substitutes a host command or hardware-key
shortcut for a required edge. Generated region/rotation histories precede the
witnesses. A missing edge witness, sticky deferral or stale guard covering a modal
fails the suite. The latter two defects are deliberate negative controls in CI.
[Scope, fairness conditions and extension rules](ui-reachability.md) describe which
progress properties are proved and which widget paths are checked dynamically.

## Public surface and evolution

The pre-release API decisions below implement issue #13 against the reviewed
baseline `217373f`. [Migration examples](guide/10-migration.md#public-api-evolution-after-217373f)
cover the intentional source changes. Both product crates are inventoried from
compiler-generated rustdoc JSON in minimal/all-feature configurations with
`tools/api_surface.py`; see [the API policy](api-evolution.md) for comparison scope.

| Surface | Decision | Evolution boundary |
| --- | --- | --- |
| Shell/widget configuration structs | Non-exhaustive, public customization fields; assign fields on a default value or use `configure(security, callback)` and handle denial | Add fields with defaults while preserving this construction pattern; changing existing field types still requires migration |
| `SessionGrant` | Private fields; full constructor, typed convenience constructors and read accessors | Internal extension does not require external exhaustive literals |
| `SessionError`, `SessionReadError`, `Decl`, `DeclKind` | Non-exhaustive | New variants require a downstream fallback; known-variant behavior remains a contract |
| Other public value enums | Retain existing closed/open status | A closed domain model is intentionally exhaustive; review a new variant as a source change |
| Ordinary component mutation | Named operations and owned configuration replacement; seven broad mutable loans removed | Attach replacement backends before publication; invalidate derived configuration state; protected observation lends no mutable component |
| `Shell::registry`, `ProtectedShell::shell` | Removed | `ShellView` provides screen/geometry/session/settings/fault queries without borrowing implementation stores |
| Remaining hidden read-only test queries | Retain their paths as supported diagnostic APIs | Hidden rustdoc status grants no compatibility exemption; do not expose them through a mutable protected-shell conversion |
| Runner and harness | Generic over sealed `HostedShell`, implemented only by the two shell modes | Shared host orchestration cannot install untyped declarations or convert protection modes |
| Protected recovery | Protected-only replacement factory; old admission closes before construction | Construction/disposal failure stays quarantined and old handles cannot replay work |
| Protected settings | Application-supplied permission values selected per registered built-in ID | Screen visibility does not issue setting or credential write grants |
| External traits | Application implementations remain supported | New required methods are breaking; default methods require authorization and object-safety review |
| Re-exported `egui` types | Retain the selected egui version in UI signatures | An incompatible egui upgrade requires a documented migration |

The private session capabilities, typed requirements and automatic common-kernel
routing remain the authorization boundary. Admitted callbacks intentionally retain
raw UI/app/backend access. `ShellView::allows` is an observation, not a durable
permission or a replacement for dispatch-time enforcement.

`SessionToken::snapshot(now)` captures its supplied time. Acquire a fresh snapshot
for each new external admission decision; publication/revocation detection does
not advance its clock. See [session observation semantics](session-tokens.md#changes-expiration-and-logout).
