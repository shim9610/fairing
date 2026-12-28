# Common protected mediation contract

The proof unit is the common mediation kernel. The compiler checks that every
library-managed protected payload entry uses it. Individual screens, permission
values and tree leaves do not require individual proofs or verifier registrations.
The [security architecture](security-architecture.md) places this contract in the
issuer, host and application trust boundaries.

## Product and downstream responsibilities

The gate follows the [security architecture](security-architecture.md#1-authority-and-trust-boundaries).
An application can implement `Authenticator`, `CredentialAdmin` or a device
backend without registering its implementation with this verifier. Credential
validity, account rules, assigned grants and physical device effects belong to
the implementing application. The verifier makes no purity claim about host
code. An arbitrary return value cannot serve as proof of Fairing admission.

Fairing owns the call site and its continuation. It checks the live request,
subject, required gates and session where applicable, retains the operation's
target and enforces its own legacy level ceiling. A new protected entry from
a callback needs a fresh decision. Fairing's own default methods, adapters and
implementations such as `PinTable` stay inside the product inventory. A foreign
implementation of the same trait does not move those bodies out of scope.

### Evidence for a call into host code

For a reviewed observation, the compiler must identify the exact trait method,
a shared receiver from the expected service field or borrowed parameter, no
other arguments, and the declared data result. The checker descends into
product records and enum variants. This covers calls such as
`Authenticator::methods` and `WifiBackend::snapshot`. Credential administration,
credential submission and device writes retain their own obligations. For
the default `session_ended_because` and `poll_at` adapters, the checker requires
a single delegation on the same receiver with the prescribed arguments and
a direct return. This evidence covers only that call. It gives no authority
to the returned data or to later actions and says nothing about reentrancy
inside application code.

The separate read-only MIR check follows local calculations, checks the
data types of their operands and permits only specific standard numeric
operations with checked signatures. It relies on the standard value semantics
of those operations and `Duration::from_millis`.

### Credential writes

In the settings build, credential administration lives in the leaf module
`access::credential_kernel`. `AdminSession` holds the only administrator
reference together with a private `CredentialGuard` and the current list.
Its four methods are the only bodies that call a mutating `CredentialAdmin`
method. `Access::apply_admin` receives an `Admitted<CredentialBatch>` and can
reach the administrator only through those methods.

| Method | Checked on the same guard before the call |
| --- | --- |
| `set_level` | Live authority for `settings.credentials.set_level`, list scope for the ID, ceiling for the new level |
| `set_secret` | Live authority for `settings.credentials.set_secret`, list scope for the ID |
| `add` | Live authority for `settings.credentials.add`, ceiling for the new level, no listed entry above the ceiling under that ID |
| `remove` | Live authority for `settings.credentials.remove`, list scope for the ID |

Live authority reads the session token again for every operation. In token
mode it also requires the retained admission to be current. A batch without
a retained admission is refused in token mode. Under a legacy level ceiling
an ID that is not in the current list is refused before the administrator
is called. The list is read again after each accepted change.

`credential_writes.py` gives two kinds of evidence.

1. Kani compiles the production kernel source and `session_rules`
   unchanged into `credential_model.rs`. The model varies both token
   observations, the retained admission between decisions, the policy, the
   mode, the ceiling and the list. A write must occur exactly when the stated
   authority holds, with the requested operands and the live actor, and the
   next decision must see the previous change. Forty injected faults
   (deleted checks, ignored results, stale observations, swapped operands or
   actors, a stale list) must each fail a named assertion before the receipt
   is written.
2. The MIR check requires that mutating administrator calls occur only in
   the four kernel methods, once each, on the guarded path, and that no body
   outside the listed holders has a local of the administrator type.
   `test_credential_writes.py` compiles 24 violations and requires the
   check to reject each.

`contract_controls.py` adds compile-failure controls for naming the guard,
reading the administrator field, and reading the batch outside the kernel.

The proof assumes the token, policy and administrator implementations answer
as their traits state. The administrator's own account rules and the truth
of its list remain the application's responsibility. The screen gate passed
to `apply_admin` is chosen by its caller and is a separate obligation.
The minimal build omits this module, and the check requires its absence.

### Setting writes

A backend write that follows a setting change is a `WriteCommand`. It has no
constructor outside the leaf module `shell::setting_write`. `switch` and
`percent` build the command from the setting key after `WriteOrigin::admits`
has read the live session, so the gate that was checked and the backend call
that runs cannot differ.

| Origin | Checked when the command is built |
| --- | --- |
| A person, with session tokens | The key's gate, the airplane gate for a radio switched by airplane mode, and a retained admission that is still current |
| A person, without session tokens | The key's gate and, for such a radio, the airplane gate |
| `Shell::restore_settings` | Nothing. The integrator hands back values that passed a gate when they were set |

The origin is stored with a target that waits behind an unacknowledged
command and is checked again when that target is sent.

`setting_writes.py` gives two kinds of evidence. Kani compiles the kernel
source unchanged into `setting_write_model.rs`: a command is issued exactly
when the origin is admitted, it is the backend call of the checked key with
the requested value, and no other gate is asked. Seventeen injected faults
must each fail a named assertion. The MIR check then requires that the kernel
has no other body, that a command and the gate-free origin are built only in
their own functions, that only `restore_settings` calls `WriteOrigin::restore`,
and that each submission consumes the payload of a kernel result.
`test_setting_writes.py` compiles violations of these rules and requires the
check to reject each. `contract_controls.py` covers forging a command,
reading an origin and sending a command twice.

The proof assumes `Access::allows_name` and `Access::still_allows_operation`
answer as their own proofs state. The memory view, theme and locale changes
in `settings_dispatch` use the same `admits` decision but are not part of
this statement.

### Queued operations

A protected request waits in the shell queue as `Queued<T>`. Its payload
and admission are private to `access::operation_admission`. The only way to
obtain the payload is `redeem(self, &Access)`, which consumes the request,
checks the payload type's named grant and the retained admission against
the live session, and returns `Admitted<T>` or nothing. `Admitted<T>` has no
other constructor. Compile-failure controls cover forging `Admitted`,
reading a queued payload and redeeming the same request twice. Queue
entries that carry no protected payload (`Open`, `Finish`, `Launch`, `Knock`,
`SetChrome`, `ListCredentials`) do not use this type and are not covered
by this statement.

The retained admission is rechecked by `OperationAdmission::still_allows`.
`verification/admission_model.rs` runs that production body against a session
that may change between any two reads. An accepted recheck implies the stamped
session ID, a first and a final read at the stamped revision, a token grant for
every retained gate and, where a host policy is installed, its consent for every
gate. The host policy is asked only after the first read found the stamped
session. Eight faults are rejected: either currency read removed, `all` replaced
by `any`, the grant or the policy answer skipped, the revision or session ID
comparison removed, and a missing token accepted. The proof bounds the path at
two gates and treats the token reads and the policy answer as arbitrary values.

### Authentication flow

`verification/auth_flow.py` reads the compiled bodies of both profiles and follows
operands through MIR. It binds four calls.

- **Session installation.** `Access::install_session` has one caller. The token it
  receives is the `Session` outcome of a `CompletedAuthorization`, and the time is
  the one held by `Ready`. `CompletedAuthorization` is built once, from the
  `Completed` result of the response transition, and `Ready` is built once, after
  the access deadlines are processed. The transition rule itself is covered by the
  access proofs.
- **Request identity.** A request identity is issued in one place and stored with
  the retained request. The prompt is bound either to the identity just issued or
  to the one read from the retained request.
- **Authenticator replacement.** An authenticator is installed by the builder and
  by `set_authenticator`, which only the host calls. Before the replacement the
  retained request is cleared, edits are revoked, and a token session reaches the
  install only through the session reset. The authenticator itself is supplied by
  the host and is outside this statement.
- **Edit revocation.** `Osk::revoke_edits` reaches no input delivery through the
  product calls it makes, and each of the six functions that change who may type
  starts with it. A composer supplied by the host is called and its return value
  is discarded.

The same module holds one contract for each method Fairing calls on an external
authenticator, credential administrator or backend outside the command and
credential kernels. A contract reads the compiled arguments of the call, through
borrows and closure captures, and credits the call as
`external-call-argument-binding` only when it holds. A method without a contract
stays open. What the implementation does with the arguments is outside this
statement, and so is what product code does with the value it returns: the
effects of that code are separate obligations.

| Call | What Fairing hands over |
| --- | --- |
| `Authenticator::begin` | The identity just issued for the target, the gate of that same target and the shell's time. The one call is in `begin_auth_request`, which returns that identity. |
| `Authenticator::submit` | The identity issued in `submit_credential` and bound to the prompt before the call, the credential parameter moved once, and the shell's time. |
| `Authenticator::session_ended_because` | The identity of the token taken out of `Access`, a reason and a time. |
| `Authenticator::attach`, `Backend::attach` | A clone of the waker held by the shell handle, or of the one the builder made. `Services::attach` is public and takes the waker from its caller; every product caller passes the shell's. |
| `Authenticator::poll`, `Authenticator::refused`, `Backend::poll_at` | One time value: the shell's, or the one passed by the caller. |
| `Authenticator::cancel`, `Custom::type_name` | Nothing. |
| `Authenticator::admin`, `CredentialAdmin::list` | Nothing. The returned administrator is only tested for presence, or listed on a path that leaves the `settings.credentials` gate check by its allowed branch. |
| `DisplayBackend::set_idle_inhibit` | The `keep_awake` value of the chrome policy passed in. |
| `KnockTrigger::feed` | One frame of plain data. The answer goes only to `after_knock`, which opens the entry's own action after an absent gate or one the session passes, and asks to unlock otherwise. The form that reads the frame's pointer and key events runs only while the credential prompt is closed. |
| `KnockTrigger::reset`, `GestureRegion::place`, every `Composer` method | Plain data in and plain data out: no callable, no trait object and no writable place. |
| `GestureRegion::touch` | The touch, the frame's `egui::Context`, the application state and the shell's own `region_out` list. The requests left in that list are launched behind the same gate check. |
| `GestureRegion::paint` | A layer painter of this frame's context and the shell's own theme, icons and handle painter. Nothing comes back. |

`verification/test_auth_flow.py` compiles 30 faults and requires each to be
rejected. Seven cover the trigger and region rows: an entry opened without its
gate or under another record, an answer handled beside the gated handler, a
trigger fed behind the prompt, a region launch without its gate, a request
list the shell does not read, and a theme that is not the shell's. The others: a session installed at another time or by another caller, a response
time prepared without expiring access, a completion built for a waiting request,
a prompt bound to a previous identity, an issued identity that is not retained,
a replacement that keeps the retained request or the token session, a
replacement called by product code, a lock that does not revoke edits, a
revocation that delivers input, a request announced under another gate, with a
previous identity or outside its issue, a credential submitted under a previous
identity or before the prompt is bound, an ended session named by another
token, a backend attached to a foreign waker, entries listed below the screen
gate, an administrator listed where only its presence is asked, a display
kept awake without a declaration, and a level granted where the rule refused it
or outside the completion.

### Reviewing a change

1. Inspect both feature profiles. The compiler inventories local trait members
   (including unused and default methods), local implementations and calls.
   Review changes to the Cargo feature maps and whether a new combination
   requires a separate build. The two Linux profiles do not cover arbitrary
   feature combinations or other targets.
2. For each effect, establish the caller, exact dispatch, operands, lifetime
   and relevant denial behavior. Add a negative control that changes the
   behavior. Verify the product implementation separately when present.
3. Update only the reviewed entries in `verification/responsibility.json`.
   Each row contains its responsibility or required proof, effect kind, owner, MIR block,
   callee and resolved closure when present. Common rows apply to both builds.
   The surface digest covers normalized declarations and local implementation
   shapes. A changed digest requires reviewing the declarations themselves.
4. A `require:` row demands exactly one matching compiler proof at the
   reviewed site. Changing a label cannot supply that proof. A host proof
   also needs a corresponding reviewed row. The checker pairs each product
   trait call with exactly one open obligation or separate proof record.
   A new or missing site, a duplicate assignment, and a stale row after a
   proof change all fail review. Removing a row without proving its effect
   also fails. The report requires zero open items in each of `kernel`,
   `caller_contracts` and `calculation_and_host`, plus an empty combined
   inventory and a successful routing certificate.

The report separates authentication, device and extension contracts from
execution, storage, delegation, calculation and host ingress. These are
responsibilities of the caller. They do not enumerate or certify downstream
code. Declaration comparison detects surface drift. Behavioral assurance
still depends on the corresponding runtime, MIR and proof checks.

## Host access policy boundary

A host can supply an arbitrary `AccessPolicy`. Fairing trusts the host to
implement its local policy and to control side effects in its own code.
A policy answer alone carries no token authority. Protected operations
requested from a policy still require their own admission. This boundary
covers only the dispatch into the host, never other effects in the caller
or in a library implementation.

The common kernel job runs `policy_boundary.py` with `policy_model.rs`.
Kani checks the production bodies of `Access::allows`, `allows_name` and
`CredentialGuard::allows` (in `credential_kernel`) with the production `session_rules::authorize`.
The two token observations, host answer, credential currency, legacy
open flag and mode flags vary independently. Token mode requires both
observations, any installed policy's approval and, for credentials, a
current admission. The standalone legacy path keeps its separate open
and level-policy behavior. Mutants reuse the first observation, ignore
the policy, or skip credential revalidation. Each must fail the decision
assertion before the kernel receipt can be written.

The model abstracts identity, time and snapshot internals. Separate
source checks bind the gate and subject expressions and the order of
observations. For queued operations the check requires an unchanged
session stamp before and after checking every gate. For `hint` it requires
only direct label forwarding. These last two checks are structural.
They do not establish a theorem about arbitrary host code, real time,
or concurrent publication. The compiler inventory must match each call
to its enclosing method, expression location and trait method in each
feature profile. Additional dispatches fail the check. The report records
each matched edge under `host-access-policy` with its specific evidence.

## Single-use authorization

`PermissionBinding::bind_once` pairs an operation with a borrowed, immutable
gate. `AuthorizedFnOnce::execute` consumes both and enters the kernel with the
caller's current context. The binding holds no earlier grant. Custom actions
implement `OnceAction::perform` and receive a private-constructor
`AdmittedOnce` only inside this call. Application implementations cannot
override the inherent execution method. A different protected operation must
still enter its own gate under the inherited path.

The compiler inventory checks the constructors, field access, execution
methods and argument flow through `invoke_gate`. Kani checks the production
dispatcher with two independently varying sets of authority observations.
For a returning test body the expected entry count per attempt is zero on
denial and one on admission. The harness models the context's authority
answers. Separate path proofs cover ancestor traversal. Compile-fail clients
challenge replay and extraction. Mutations exercise direct invocation, an
extra method, fabricated admission and unconditional denial.
The final FnOnce call also needs a unique consuming ExecutionToken method.
The compiled dispatcher must mint the token only on the true edge, move the
exact callback into it and return None on the denied edge. A reversed branch
and a jump from denial into token construction must both fail inspection.

This proves the invocation boundary. A caller chooses the original
requirement and remains responsible for the meaning of its application code,
including destructors. The proof does not extend to unrelated Rust closures,
raw egui callbacks or all operations inside an admitted callback.

## Compiled one-shot calls

The full and minimal builds enumerate every direct `FnOnce::call_once`.
Only five Fairing-owned edges remain. One consumes the access execution token,
one consumes the widget approval and three forward arguments from an approved
`Callback`. The other two edges come from the scoped TLS dependency. The
checker verifies the argument origin, caller closures and absence of replay
in those adapters. Their effects remain open in the global inventory.

The callback effect analysis charges each verified consuming call against
the caller's fresh admission, even on denial. The independent reachability
query keeps the complete call graph. The callback forwarding proof requires
the compiler-derived receiver, arguments, issuance and unique execution edge.
A new direct call fails inventory comparison. Ordinary code inside a callback
is still responsible for using a fresh binding for a different permission.

## Reusable callbacks and static keys

Custom painter and layout hooks store the opaque callback at registration.
The runner uses the same carrier for UI, event and recovery handlers.
The protected builder still refuses standalone hooks. Within a synchronous
scope a denial by any ancestor suppresses the callback. The runner can also
run without an active policy. A standalone call grants no new protected
operation. Element painters and crossfade draws take the caller's security
context. A second draw must pass its own check.

Kani checks the production one-, two- and three-argument scope adapters
against independent child and parent decisions under a simulated TLS scope.
It compares returned arguments and entry counts on successive calls.
Fault controls bypass the pair and triple checks. The compiler inventory
checks the private callback field, the painter slot's nested carrier and
its dispatch. Storage evidence only establishes that a raw callable is
inaccessible through that field. The gate keeps effects inside the body
as separate obligations.

The gate regenerates private rustdoc declarations for each build and
checks that the static key trait retains its private supertrait and unique
implementor. The compiled grant reader must return the original name.
The phantom domain stores no runtime function pointer. Reading a name
never authorizes its use. Credential updates keep the operation grant,
session, policy and entry ceiling checks in a dedicated guard.

Resident closure screens run through a borrowed carrier and their current
`Cx`. A denied lazy factory returns no screen. Construction and the first
hook retain separate shell admissions. Custom icons take the supplied
security context for each draw. Public workspace predicates recheck their
scope on each observation. Session revocation, expiry, instance matching
and task cleanup use closed data variants so an external predicate cannot
veto mandatory cleanup.

## Layout callbacks

The public layout entry points accept an opaque `kernel::Callback<F>`.
Only its consuming call methods can run the operation. Each method passes
the receiver, security context and captured arguments through `dispatch`.
Reusable grid callbacks borrow a fresh wrapper on each invocation. The
compiler rejects direct calls, field extraction in Fairing and raw arguments.

The MIR gate checks the dispatch and invocation blocks for all three arities
and checks the policy source at layout call sites.
Transition entry and exit methods are wrapped as function items. The steering
helper accepts only the wrapped exit operation and needs no Transit bound.
Direct application trait calls and raw callback invocations in layout code
fail the gate. For grid height and fill functions, the gate joins compiler
field types to the boxed callback, setter, storage slot and checked consumer.
Negative controls remove the wrapper, redirect the setter or consumer,
and delete or duplicate the corresponding evidence.

The Kani client exercises
the production wrapper against symbolic live and ancestor grants, then revokes
the live grant. A shell regression revokes the session inside the first cell.
This evidence covers callback entry. Host code inside an admitted callback
and independent native egui calls remain outside this claim. Other unresolved
effects continue to block the whole-library certificate.

## One declaration, runtime adapter and coverage

`access/mediation/contract.rs` defines `protected_contract!`. Carrier declarations
emit the actual opaque storage and its associated `Payload` contract together.
Declaration conversions emit the sealed registration implementation and its
contract together. Operation declarations emit an adapter that invokes the shared
monitor. Permission binding methods also use one generated implementation.

For example, after defining a new payload protocol, one operation declaration is
sufficient inside the private `access/mediation/execution.rs` module:

```rust,ignore
protected_contract!(operation Callback<dyn TrendView>, render(ui: &mut egui::Ui),
    |body, cx| body.render(ui, cx));
```

There is no Python carrier/protocol list to update. The compiler discovers the
contract implementations, associated payload types, actual carrier instantiations
and generic payload bounds from compiled Rust. It also compares the declared
payload contract with the actual executable field types, including nested containers;
a generated marker with a false payload type is rejected. The same rule discovers the new
protocol and its invocation sites. A direct call that bypasses the generated
adapter is rejected. The extension controls compile both dynamic and generic
new protocols against the unchanged checker and unchanged kernel proof.

Application-defined `Element` implementations use the existing public
`ElementTree::leaf` and protected registration APIs. They inherit this boundary;
application code does not insert guards around every child.

## Kernel and routing evidence

Kani checks unchanged production admission, dispatch, payload selection and
binding bodies. Refusal has no payload entry, effect or result; binding preserves
the requested identifier. Verus checks the production ancestor constructor/walk
for arbitrary finite depth with independent first and final observations.
Admission requires both observations to match the path stamp. When the
observations match, successful gate checks must refer to the same grant set.
Verus rejects omitting either observation. A separate Kani harness runs the
unchanged walk with up to two gates and rejects a missing final recheck.
Verus also checks the per-node scope check `allows_entry` and rejects dropping
its gate, token mode, either observation or the parent revision link. A Kani
harness shows that under one stable observation the nested scope checks of a
three-node chain equal the full walk at each depth. When each scope observes the
session separately, admitting all of them still requires one revision; dropping
the parent link fails this. MIR pins the scope closure
to `allows_entry` and the context inventory that keeps each ancestor's scope
live; a behavioral test withdraws the outer or the inner gate inside the
innermost callback and rejects a kernel that asks only the innermost scope.

Three Verus obligations remove the depth bound from this argument.
`mediation_path.py` proves by induction over any finite chain that admitted
`allows_entry` checks on every node give the walk's guarantee: one revision and
every gate granted on it. `scope_chain.py` proves the production kernel walk
`admits`, for any depth, admits only if every live scope answered true. It also
proves an invariant of a model of the thread's scope stack: in every state
reached by `restrict` entry and return, `invoke_bound` node construction from a
live context and `with_protected_resources`, each protected frame's parent node
owns a frame below it. With every frame admitted, every ancestor of the
innermost node shares its revision and had its gate granted on it. Mutants that
drop a premise fail a proof obligation: the parent link, the gate or the
ancestors in the lemma; stopping or ignoring an answer in the walk; a parent
taken from a popped context, a pop below the top, a node without its scope.

MIR pins tie the model to the code. `invoke_bound` must build the only node,
with its parent read from the context it was given, and admit exactly that node
through the same context. `Admission::Path` is built only there, and only
`invoke` enters `with_protected_resources`. Compiled controls that detach the
parent, admit a foreign path or add a second scope entry are rejected. The TLS
inventory keeps `restrict` the only writer of the scope stack. The remaining
trust is in Rust borrowing, the `Send`/`Sync` rules that keep `Cx` on its
thread, and `scoped-tls` and `std` thread-locals restoring the previous scope
on return and unwind.

The compiler checker derives its targets from the runtime contracts. It checks
raw protocol storage/references, opaque field visibility, deep return types,
payload movement through private generic helpers and captures, context ownership,
resource isolation and authority-observer forwarding. Unknown payload type shapes
reject the contract. Unclassified executable storage, payload export, unclassified
application-trait dispatch, reachable unknown forwarding and unsupported reachable
control flow reject the certificate.

The resulting control-flow and callable-flow graph retains caller continuations
after a guarded call. The common dispatch boundary is the only admission cut.
Only its source-proved kernel caller may create that cut; an adapter that calls the lower-level dispatcher
with a literal `true` is rejected.
Horn reachability must report `unsat` for protected payload entry outside that
cut, and an independent traversal must agree. Loops and recursion have no path
length enumeration bound. Solver identifiers use the smallest bit width that
uniquely represents every compiled node; unused identifier values add no edges
and this does not bound path length. Every monitor helper is an analysis root, including
private helpers. Each admission permits at most one protected payload entry.
`verification/dispatch_effects.py` tracks fresh/consumed admission through ordinary
helpers, closures, call returns and recursive fixed points. A payload entry
consumes admission. A nested mediated operation starts with fresh admission, but
its return leaves the caller consumed; it cannot restore an earlier grant.
Policy callbacks also invalidate a prior admission. Thus two calls hidden in an
ordinary helper and a raw call after nested mediation are rejected.

External callable consumers require an explicit at-most-once contract:
`Option::map`, `Option::and_then` and `bool::then`. Iterator consumers such as
`for_each` and lazy `map` cannot reuse one admission for repeated payload calls.
Compiled controls cover these cases and accept a valid single forward.

## Per-call control admission

The shell invokes protected callbacks with an immutable path of gate names and
session revisions. Entry to a callback uses `AuthorityPath::allows_access`. The
walk checks token mode, the current session and revision, every ancestor gate
and the final session observation. The callback then runs inside a kernel scope
whose check, `AuthorityPath::allows_entry`, covers only its own node: token
mode, both observations of its revision, its gate and its parent's revision.
Every ancestor node was entered through its own scope, which stays live below
the current one, and the kernel asks every live scope on each synchronous
built-in widget call. Together they repeat the whole walk on every call without
walking it again at each level.
A caller that revokes the session between two controls loses access to the
second control, even with a fresh `WidgetCx`. A denial returns an inert
response or the operation's empty result. It cannot erase pixels already
painted or undo work that was admitted before revocation.

Tracked screens and tree elements additionally retain their expected key for
the lifetime of each admitted callback. The thread-local stack holds only
references to sealed permission cells and the expected gates. After checking
the host policy, every widget compares all live keys against that stack.
A scope guard pops the entry on return or unwind. This is a check at the time
of use. Changing a key and restoring it between checks does not revoke a
session. Three mutation tests remove the guard independently from screen
dispatch, measurement and painting.

The shared entry point `widgets::show<W: Control>(widget, ui, cx)` accepts
only built-in controls. Each of the 25 controls implements the sealed
`Control` trait. Its only render argument is an opaque
`Approved<Self, Frame<'_, '_, '_>>`. This value owns the widget and borrows the
exact UI and resources for this call. A caller cannot construct an approval,
supply a different UI to render, or reuse a consumed approval. A denied call
returns a disabled response or an empty result without invoking render.

Measurement, painting, layout callbacks and other specialized operations
use `dispatch<T: FairingElement>`. Its sealed `execute` method takes only
`Approved<Self, F>`, which binds the operation to its receiver. Both paths
use the same private constructor `kernel::approve` on every invocation.
Custom painters are held in a private slot and rechecked on each invocation.
The two drawing callbacks of a crossfade receive separate checks.

Both the shared entry and each of the 43 specialized entries must receive
a `SecurityContext`, either in the private `WidgetCx.security` field or as
the final argument. The private approval constructor accepts no unbound
call. `Cx::widgets` and `WidgetCx::reborrow` forward the original binding.
A protected callback pairs its authority path with a `ProtectedContext`
that borrows a fresh `Policy` instance. Only this type can enter
`WidgetCx::protected`. The public context cannot be converted back.
MIR must show that the protected branch carries this same binding into
every projection. Kani checks two consecutive calls through that binding
with independent child and ancestor decisions. The scoped thread-local
provider is modeled sequentially. The compiled dispatch check follows
the successful approval through the sealed implementation to the exact
`FnOnce` receiver. Effects within that callable remain separate obligations. The shell uses the
same instance for the context and its synchronous thread-local scope.
A missing scope or a different top policy denies a protected invocation,
even if that other policy uses the same predicate.

The shell explicitly supplies public authority for its own infrastructure.
Standalone callers must request public access explicitly. Every invocation,
including one with an independently constructed public context, walks the
active scope from child to parent. Reentry while deciding is denied.
Unwinding restores the old scope. Policy references cannot transfer to
another thread. Other crate instances, application-owned native egui code,
application state and work scheduled outside the callback remain host
responsibilities.
Official controls using egui internally are included in the widget check.

The MIR check in `verification/widget_gate.py` compares compiled public
function bodies, trait implementations and widget kernel helper signatures
in both crates against `verification/widget-signatures.json`. The fingerprints
include argument and result types, owner, trait, visibility and trait bounds.
A closure inside such a type is recorded by its file, without its line, which moves
with every edit above it.
Review a changed group by comparing the two compiler inventories before
updating it. The API decision ledger covers public declarations. The separate
entry list must also match the detected control implementations, shared
entry, GUI operations and painter slots. This catches added public methods
even if their argument types hide GUI resources. A matching fingerprint
cannot certify the body of a method or clear an unresolved effect.

For each render implementation the checker requires the matching receiver
and frame and consumption of the approval at entry. It checks both branches
of the common entry and the dispatch, forwarding and denial paths of specialized
operations. The effect report matches the render and denial branches,
the auxiliary execution edge and the bound callback invocation to their
compiled caller, basic block and callee. A missing or duplicate branch
fails the check. Adjacent dispatches remain separate obligations.
Kani checks the production admission and forwarding functions with test
UI resources and a model of thread-local lookup. It checks missing and
mismatched scopes, reentry and all four combinations of parent and child
decisions at depth two. Fault controls remove each of those checks. Verus checks the production path walk under the
documented access-observer contract. Neither verifies the TLS implementation.
The protected rendering regression exercises the actual shell, observer,
scope and widget together. These checks do not establish complete mediation
for all host traits or every library effect.

## Execution and layout types

The private dispatcher creates an `ExecutionToken<F>` only after admission and
immediately consumes it with `execute(self)`. Its callback field is private;
it has no clone, borrowing execution or public constructor. The executable action,
UI and factory storage lives in the private `mediation::execution` module.
Callers receive dispatch methods; they cannot borrow the raw payload through
`Callback::invoke`. `ScreenHandle` delegates to opaque screen storage, including
the post-factory recheck. The compiler route checks still inspect code inside
this private execution boundary.

Element geometry uses a separate `LayoutToken<P>`. It carries permission metadata,
frame, observation time and authority identity/revision, with no executable body
or dispatch method. Repeated data validation is allowed only while those values
match. An unversioned custom access policy is queried again rather than cached.
The whole plan is validated before painting; each visited node validates its own
layout token. Measurement and paint callbacks each obtain a fresh single-use
execution attempt, including inherited ancestor requirements. The shared
`SessionToken` remains live across attempts; consuming an execution token does
not log the session out.

Compiled negative controls require Rust to reject a private payload loan, a
forged execution token, repeated execution, execution through a shared borrow and
layout-token execution. Separate semantic controls mutate code inside the
execution module, where Rust field privacy alone cannot detect a bad adapter.

`verification/layout_proofs.py` adds five Kani harnesses over the unchanged
layout-token construction, validity and metadata bodies. The harness also uses
the production permission-binding methods, context observers, Access authority
and cacheability methods, and session snapshot/identity/revision methods.
It checks minting against both authority observations, binding preservation,
frame/time/session identity/revision matching, reusable unchanged data, custom
policy rechecks, and rejection of revoked, expired or incoherent observations.
Eleven mutations must fail their specific security assertions, including an
incorrect session time origin and elapsed-time overflow wrapping to zero.

The proof represents `Instant` with symbolic nanosecond ticks and varies the
session origin independently of the current time. It models atomic read schedules
through the production `session_rules::observe` decision.
Frame/time observations, the existing permission-decision contract and immutable
Access configuration within one layout remain premises. This extends layout
lifetime evidence; the session concurrency proofs retain their separate scope.
The receipt in `target/assurance/layout-token/proof.json` binds the complete input
set and hashes. Strict mediation verification requires this receipt alongside
the existing kernel/path receipts.

`verification/layout_bindings.py` connects the verdict to compiled callers.
`Plan::validate` and `Plan::paint` must check their own token using the calling
context and return false without further work on refusal. Root space allocation
and painting must use the same validated plan, context and stamp, and every path
to those uses must cross a true validation result. A use-site cycle must cross
fresh validation again. Unknown root calls and field writes are rejected; the
root routine uses explicit observation, preparation, egui metadata and repaint
interfaces. Five compiled mutations remove the node/root guards, invert the verdict or
write context fields before checking; all must be rejected. These rules cover the shared plan
routines, without per-widget proof declarations.

The [boundary review and CPU measurements](execution-layout-review.md) record
the two verifier regressions, type controls and baseline comparison.

## Contract boundaries

The issuer and policy provide authoritative gate and revision observations.
The checker binds concrete context forwarding to the original owner and checks
the sealed grant-name reader. The broader effect inventory still flags the
function type in the domain marker `PhantomData<fn() -> D>`. This marker holds
no callable value. The gate retains the finding until a structural check can
discharge it without exempting an actual stored function pointer.
Ordinary Rust privacy/borrowing, standard containers, compiler extraction and
solver correctness are trusted. The certificate proves monitor use and the
monitor's stated contract. The application authenticator verifies credentials.

Admitted application bodies retain raw egui, app and backend access. Their
arbitrary effects, destructors, already-disclosed output and explicit standalone
legacy APIs retain the documented trust boundary. The certificate is not a
whole-program information-flow or cancellation theorem. Protected construction
continues to reject untyped hooks, and admitted scopes use local extension stores.

## Run

```sh
python3 verification/install.py proofs
python3 verification/test_validation.py
python3 verification/test_dispatch_effects.py
python3 -O verification/test_validation.py
python3 verification/mediation.py --require-proved
python3 verification/contract_controls.py
python3 verification/mediation_controls.py
```

The strict command above succeeds only when both compiled feature profiles pass the
contract checker and the source-bound kernel receipts are current. Evidence is
written to `target/assurance/protected-contracts/` and
`target/assurance/central-mediation/`. The broad legacy reachability diagnostic
remains available without `--require-proved`; its candidates are not the protected
contract certificate.

Receipt validation checks the complete expected input set as well as hashes and
proof status. Acceptance checks remain active under Python `-O`/`-OO` and
`PYTHONOPTIMIZE`; CI runs negative receipt controls normally and with `-O`.
`--profile all` and `--profile minimal` each check one profile. Receipts bind local
artifacts to source inputs and assume the tools and evidence files are trusted.

## Delayed edits and effect review

The shell invalidates pending OSK input on authenticator replacement, fresh
requests, cancellation, lock and session transitions. Reusing a widget ID cannot
preserve the old queue across these resets. The input hook owns the per-viewport
event buffers. Ordinary text, composition, traversal and deletion share the same
final decision. Pending taps check that decision again before resuming.

Kani and Verus check the production admission predicate with independent widget
IDs, generations, window activity and focus-transfer observations. The MIR
checker follows both successors of the actual decision in the compiled input
hook. It requires a positive result for each append and consumes that result.
An unreachable append cannot establish the positive case. The compiler
inventory also pins the reviewed MIR of keyboard helpers and mutable input
access sites. Login tests exercise widget identity reuse and focus transfer.
The proof assumes egui reports the correct focus and the host uses the shell's
lifecycle methods. It ends at handoff to egui. Subsequent application callbacks
can still manipulate egui directly.

Effect discovery refuses by default. verification/foreign-calls.json classifies
every callee outside the product crates that compiled product code calls, as
`value`, `frame`, `static`, `log`, `dispatch` or `effect`; the file states what
each class may reach. A callee that is in neither of its tables is refused, so a
call into a new library, or a new function of a sensitive module such as
`egui::context`, `std::env` or `std::os`, stops the check until the callee is
read and classified.

For both Linux feature profiles, verification/effect-sites.json records each
site of an `effect` callee by caller, callee and count, together with service,
authenticator and session calls and the reviewed input code. A new site or a
changed count is refused. A closure that holds the host's platform output, the
egui memory or the egui options by reference is recorded by a fingerprint of
its compiled body, because a field write there names no call. A changed
fingerprint calls for inspecting the compiled operation and its guard before
updating the individual entry.

verification/statics.json lists every static and thread-local the compiler holds
for the product crates, with what it holds and its boundary. One that is not
listed is refused.

These three files are reviewed boundaries, not proofs. They establish that
nothing reaches outside the frame, or keeps state outside a value, without
having been read; they do not establish that each recorded site is authorized.
A trait method called on a generic value is classified by the trait, not by the
implementation that runs. verification/test_foreign_effects.py compiles seven
bypasses into the shell (clipboard, address, working directory, socket, focus at
a new site, a new static, a write through a held output field) and requires
each to be refused for its own reason. Other feature combinations need separate
review.

verification/unmapped-state.json freezes the names and field shapes of existing
types outside proof inputs. Regenerating state-schema.json alone cannot approve
new unmapped types. Review any exception independently, including the reason it
cannot carry an effect, and add a negative control for new effect classes.

The one-mode theme presets changed eleven frozen shapes. Each entry was compared
field by field with the previous compiler inventory before its hash was replaced:

| Type | Added | Why it carries no effect |
|---|---|---|
| `Shell` | `theme_mode_lock: Option<bool>` | Set once in `ShellBuilder::build`. Read in `set_theme_dark`, `snap_theme_dark`, `restore_settings` and `write_setting`, where it can only drop a theme change. The `write_setting` read returns before the write kernel is entered |
| `ShellBuilder` | `preset: Option<Preset>` | A fieldless enum. The builder's callable fields are unchanged |
| `Preset`, `ElevationStyle` | variants `Signal`, `Contrast`, `Outline` | Fieldless variants |
| `Status` (new) | four fieldless variants | A paint vocabulary |
| `ControlMetrics`, `ControlRatios`, `ControlSpec` | `stroke_rule`, `status_marks`, `surface_edge`, `fade_floor`, `text_floor`, `edge_floor` | `f32`, `bool` and `Span` paint tokens |
| `badge::Ink`, `button::Ink`, `lamp::Ink` | `status`, `text`, `doubled`, `alpha` | Per-frame colours and flags |

No added field is a function pointer, a trait object or a closure, and none is
read by a kernel. `the_mode_switch_is_inert_under_a_fixed_mode_preset` checks
that `set_theme_dark` and a `theme.dark` write under a one-mode preset leave the
mode, the palette and the stored value where they were; no test covers a write
to `theme.mode_fixed` or the absence of `SettingChanged`. The four painters the presets added
(`paint_status_mark`, `paint_status_plate`, `paint_surface_edge`,
`paint_control_edge`) take a `SecurityContext` as their last argument and paint
only inside `kernel::dispatch`; `the_theme_painters_draw_nothing_under_a_revoked_policy`
revokes the policy after its callback has begun and requires that none paints,
and removing the dispatch from any one of them fails that test.

The rail-and-alarm-band structure changed 52 frozen shapes; none holds a function
pointer, a trait object or a closure. Most are geometry, motion tokens, config
text and paint values. The ones that stand near a decision, and what decides:

| State | What it holds | What decides, and when |
|---|---|---|
| `RailAlarmState::ack_gate`, `DockChoice::gate` | Gates read from the config at build | Never changed after `ShellBuilder::build` |
| `DockChoice::passed` | Last frame's answer of `Access::allows` for a level | Picks which level an unlock is **asked for** and whether the first cell signs out. It grants nothing: `rail_choose_level` and `request_unlock` read the session again |
| `RailAlarmState::action` (`RailAction`) | The press taken while the rail was drawn | Taken once in `rail_dispatch` on the same frame and dropped while a prompt is open. `Open` goes through `launch_in` and the screen's gate, `Ack(id)` through `acknowledge_alarm_in` for that id |
| `AlarmBook` | The latched alarms | `acknowledge_alarm_in` is the only removal. It syncs the session, then asks `ack_gate` of it as it stands, for the band's button and for `ShellHandle::acknowledge_alarm` alike |
| `Command::AcknowledgeAlarm`, `PromptAction::Choose`/`SignOut` | A request, with no verdict in it | Decided when handled, by the paths above; `SignOut` only ends the session |
| `Swap::popped`, `Swap::leaving` | Screens drawn while a destination swap carries them out | `close_revoked` ends the swap when it holds a screen the session no longer passes |

Tests in `tests/rail_alarm.rs`: `an_insufficient_level_cannot_acknowledge`,
`an_acknowledgement_is_decided_against_the_session_of_that_moment`,
`a_screen_acknowledging_from_its_own_frame_goes_through_the_gate`,
`a_gated_destination_asks_before_it_opens`,
`the_rail_and_the_band_take_no_input_while_locked` and
`a_revoked_screen_leaving_in_a_swap_is_not_drawn_again`. With the swap check
taken out of `close_matching`, the last one sees the revoked screen drawn for
three more frames.

`Task` gained `key`, the `InstanceId` it started with. It names the task to an animation, a
card or a run of slides, and used to be read off the first screen, so a task was renamed
when that screen closed. It is written once, in `Task::new`, holds nothing that can be
called, and no gate reads it: `Access` is asked of each screen's own declaration.
`a_task_keeps_its_name_when_its_first_screen_ends` fails when the name follows the first
screen again, and `workspace_states.py steps` compares what every key names after each step.

### Unresolved effects block assurance

The protected-contracts summary includes per-profile `unresolved_effects`.
A nonempty list rejects the profile even when the protected payload routing
solver returns UNSAT and every inventory hash matches. CI retains this report
in callback-mediation-evidence. The state-schema job independently requires
the schema used for this join to match fresh compiler output.

The checker joins dynamic and callable state with compiler-generated carriers.
It reports legacy callable fields, other mutable input bodies, selected system
and authority calls, local protocol calls, callable and indirect dispatch,
unresolved closure targets and unsupported terminators. A public path is a
possible call chain through the conservative graph with the dispatcher cut.
An empty path does not clear a site. Separate findings may describe the same
operation. A finding is an outstanding proof obligation, not confirmation of
unauthorized behavior. Pure observations and authorized internal adapters
may require additional evidence as well.

To close a finding, enforce mediation or establish a machine-checked reason
the site cannot perform the effect, then exercise the check with a negative
control. Inventory regeneration, proof labels and caller name exemptions
cannot discharge these obligations. This analysis still depends on the
compiler export, selected effects and two configured Linux feature profiles.
It does not model arbitrary foreign code or implicit destructor effects.

### Distinguishing calculations from protected operations

The compiler checks the closure receiver, its generic Self argument and
the call edge against a single local definition. A concrete receiver alone
does not settle its effects. The MIR driver follows direct calls, including
dependency MIR, across every block. The supported fragment uses local
assignments, scalar data, immutable references, transparent data aggregates,
arithmetic, shared borrows and ordinary branches. Mutable captures, interior
mutability, writes through references, drops, opaque calls, trait calls and
unavailable bodies fail this check. The analysis stops after 12 levels or
128 function visits and leaves inconclusive cases open. This proves a
restricted read-only property under Rust semantics, without a termination
or information-flow claim.

The report records the verified call tree under `read-only-mir`. A concrete
closure that is not a calculation is recorded as `local-closure-call` when it is
written in the calling item or in an item that encloses it. Such a call runs one
known product body. It makes no claim about that body: each sink, dispatch and
input access inside the closure is collected at its own site, whether or not a
caller is resolved. A concrete closure written in another item stays open as a
`resolved-call-effect`.

A call of a product trait method that takes no closure is credited in three
cases, and the same rule about the callee applies: its effects are collected at
their own sites.

- `resolved-implementation-call`: rustc resolved the implementation, and the
  operand names one compiled body of this crate.
- `closed-trait-dispatch`: only this crate can implement the trait, and each of
  its implementations has a compiled body for the method. `responsibility.closed`
  reads this from rustdoc. A trait is closed when no path of public modules and
  re-exports reaches it, or when it requires such a trait that is implemented
  only for local types. A blanket implementation of the required trait closes
  nothing. `HostedShell` is closed this way.
- `value-only-generic-call`: every argument and the result is a bare type
  parameter or a scalar. The implementation may belong to an application type,
  as with `Lerp`, and it receives values of that type and numbers only.

A call of a function's own parameter is credited as
`forwarded-callable-parameter` when the function belongs to a type that code
outside the crate cannot name, the function is never taken as a value, and
every call site fills the parameter with a closure written at that site. The
scope helpers of the widget kernel's thread-local policy stack are covered
this way. The effects of each closure are collected at its own body.

The widget kernel calls the application's policy predicate. `policy-decision-read`
covers that call, the `Policy::check` field and the `Policy` type: the field is
written by the constructor and read at one place in `admits`, which calls it
without arguments and only branches on the answer, and the false edge denies.
What the predicate itself decides belongs to the application.
`verification/test_policy_read.py` compiles five faults against these two
proofs.

A closure wrapped in the widget kernel's `Callback` can run only through
`call1`, `call2` or `call3`, because the payload field is private to that
kernel. The reachability graph gets an edge from such a call to the closure
when the closure is built once and wrapped once in the caller, the callback is
passed to one function, and that function only moves or captures it on the way
to a single call. The edge adds reachability and nothing else. The effects of
the closure are credited only when every path to it passes an admission, which
is how the stored-screen calls in `ScreenStorage` are covered.
`verification/test_callback_edges.py` compiles three faults: the receiver also
hands the callback to an unadmitted runner, the closure is also called where it
is written, and the callback is run by a function without admission.

`effect_gate.settle` closes four kinds of site after the contract proofs.

* `stored-capability-accounted`. A declared type is credited when every
  executable leaf it holds sits inside a kernel `Callback` or a painter slot,
  is `dyn Any`, or is an object of a product trait none of whose compiled calls
  is left open. A bare closure, a function pointer, a foreign trait object or a
  product trait with an open call keeps the type open. An alias of a callable
  that no declared type stores is credited as `alias-names-no-stored-field`.
  A foreign object with no call of its own is credited as
  `foreign-object-read-only-in-approved-render` when the one body that reads
  it is the owner's approved `Control::render`.
* `input-removed-or-privately-queued`. A body that holds egui's input mutably
  may read it, call `retain` or `clear` on the event list, reset the pointer
  state to its default, or pass the input to another body proved the same way.
  Pushes go only to the keyboard's private queue. `input_mut` calls are
  credited when their closure is such a body.
* `host-called-file-read`. A read-only `std::fs` call is credited when neither
  its body nor any caller takes a product value, and the top of the chain is a
  public function that product code never calls. Configuration and font files
  are read this way, on the host's request, before a shell exists.

`verification/test_settled.py` compiles six faults: the credential filter adds
an event, the pointer reset also writes one, the keyboard writes egui input
past its queue, a `Shell` method reads a file, the font scan removes a file,
and the text buffer is read outside the approved render.

Hidden-entry triggers observe taps and keys of frames shown outside the modal
credential prompt. That is their purpose, and what a trigger implementation
does with them is application code.

A trait call that hands over a reference, such as a `dyn` receiver of an open
trait, stays open. Other indirect calls keep their original obligations. The separate `widget_origin` diagnostic walks direct callers
back to verified control renders or bound auxiliary operations. It also lists
public, forwarded and uncertain callers. It is a partial graph diagnostic,
never proof that authority remains live or that another effect is allowed.
For example, the checkbox tick calculation is shared by two sealed renderers.
Giving it a public caller changes its origin report. Adding a callback or
write invalidates the calculation proof even inside an approved renderer.

### What each discharge establishes

The per-profile report keeps `discharged_effects` alongside
`unresolved_effects`. The same body and basic block must be covered for a call
site to receive credit. The proof categories have different scopes.

* **Protected callbacks.** A compiled payload entry must be reachable from an
  approved invocation and absent from pre-admission reachability. The existing
  fresh-admission analysis, export checks, construction checks and UNSAT
  certificate must succeed. A type alias can inherit opacity only when its
  resolved outer type is an actual generated carrier. An alias of a callable
  that the host builds, such as a widget painter, is credited as
  `alias-stored-only-in-checked-carrier` when every declared type that names
  it holds it directly inside the checked painter slot or kernel callback. An
  alias that no declared type holds stays open.
* **Protected builder.** The compiler reports the protected constructor and
  its references. The success path requires token mode and the successful
  validation of that same builder. Each direct or one-level nested callable
  field has to be tested. An installed hook must end in an error return.
  Only builder-private storage gets credit for this entry check. Shared
  painter stores, later writes and the recursive wallpaper predicate need
  separate evidence. The builder preserves alphabetical error selection.
* **Service commands.** The compiler exports enum discriminants, direct
  calls and references to inherent methods. Each variant must reach its
  specified backend method once without a replay edge. The settings route
  must borrow the request for its gate, use the current context and stamp,
  branch on the admission result and move the same request. The checker
  evaluates the compiled decision for all 16 combinations of observations.
  This proves dispatch relative to the observed predicates. Truth of the
  observations, backend behavior and payload semantics remain separate.
  The ordinary host API can issue commands without a settings grant. Its
  entries are credited only while no product body calls them, as described
  under "Declarative keys and command dispatch".
* **Delayed edits.** The compiled adapter must pass both IDs through egui's
  value conversion and forward the other four arguments unchanged. The hook
  checks the viewport lookup, focus source, decision operands, selected
  buffers and append/clear branches. The exact event semantics of egui,
  detection of redirection and revocation at every possible transition
  are outside that local result.

These checks target the pinned compiler. Changes to the layout of MIR or
standard library lowering can require a review even with unchanged behavior.

### Declarative keys and command dispatch

Run `cargo run --locked --manifest-path verification/Cargo.toml --example metadata_boundary`.
The client has an effectful getter and no session grant. Both counters must remain zero.
The compiler checker requires one sealed key implementation forwarding its stored name,
and rejects calls and function references to the open metadata methods. The compiler
extractor treats only the sealed key parameter as data when tracing carrier payloads.

The private service executor accepts requests from five consuming adapters. The
compiled checks bind each adapter to its issuer, trace the underlying request and
reject direct references to the command methods outside the dispatcher. A settings
write must pass the authority predicate before submission, including delayed retries.
The compiler checks each of the five setting names against its command variant and the value forwarded from the matching arm.
The predicate accepts trusted restoration and legacy writes without a session stamp.
A settings operation such as a Wi-Fi scan or a Bluetooth connection is issued only
after `allows_settings_operation` accepts the gate of that same request. With session
tokens it requires the gate and the retained authority. Without them it requires the
gate at the current level and refuses a context that requires mediation. The check
evaluates the compiled decision under every combination of these observations and
requires the command to be built in the block that follows a true result.
`verification/test_service_decision.py` compiles ten isolated faults, among them a
skipped gate in level mode, a gate taken from another request and a second caller
that builds the command, and requires each to be rejected.

`Shell::request_service` and `Shell::commit_power` are entries for the integrator,
who holds the shell. This is a trust boundary: Fairing does not decide whether the
host may issue these requests. The check requires that no product body calls either
entry, so no screen, callback or queued request reaches them, and that a quarantined
shell commits no power request. The notification command carries no payload and can
only become the fixed notification cue; a quarantined shell does not issue it.
These caller classifications, input normalization, external backend behavior
and the correctness of the host's grant catalog remain separate obligations.
Unresolved effects still block merge and release.
