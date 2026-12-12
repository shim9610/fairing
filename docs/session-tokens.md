# Issuer-controlled device sessions

Enable `[access] session_tokens = true` to require a live issuer-controlled session
and explicit operation grants. The authenticator owns a `SessionController`;
Fairing retains an `Option<SessionToken>`. Tokens contain no credentials and expose
no mutation API. The controller is not cloneable. Token clones read one shared
session, and controller disposal terminally revokes all of them.

The [security architecture](security-architecture.md) diagrams ownership, runtime
admission and the distinction between issuer revocation and local detachment.

## Issue after authentication

The existing `Authenticator` trait handles credentials, request cancellation and
responses. After verifying credentials, retain the controller and return
`AuthOutcome::Session(token)`. Asynchronous results must retain their original
`AuthRequestId`; a canceled or superseded request cannot install its token. Fairing
binds that identity to the exact gate and continuation. Changing the requested
operation, even to another operation using the same gate, creates a new request.

```rust
use fairing::access::{
    AuthOutcome, AuthRequestId, AuthResponse, SessionController, SessionError,
    SessionGrant, Subject,
};
use fairing::services::Waker;

// Call only after the authenticator has verified this subject.
fn finish_verified_login(
    request: AuthRequestId,
    subject: Subject,
    waker: Waker,
) -> Result<(SessionController, AuthResponse), SessionError> {
    let grants = vec![
        SessionGrant::base("measurement.run"),
        SessionGrant::base("results.view"),
        SessionGrant::base("results.export"),
        SessionGrant::inactive("device.configure"),
    ];
    let now = request.session_time();
    let expires_at = now.checked_add(std::time::Duration::from_secs(600))
        .ok_or(SessionError::DeadlineRange)?;
    let (controller, token) =
        SessionController::issue(subject, grants, Some(expires_at), now, waker)?;
    Ok((controller, request.respond(AuthOutcome::Session(token))))
}
```

The grant list is also the controller's immutable gate catalog. Include inactive
entries for gates that may be granted later. `replace_grants(grants, expires_at,
now)` replaces the complete grant set: omitted catalog gates lose their base and
temporary permissions. Duplicate or unknown gates and unrepresentable deadlines
reject the update before publication. A new gate or a different user requires a
new pair. This bounds each controller's authority to its issued catalog.

Issue and update sessions with a `SessionTime` from `Shell::session_time()`,
`ProtectedShell::session_time()`, or the original request's
`AuthRequestId::session_time()`. The request carries its issuance time. If the
host issues the token after a slow credential check, it can take a newer sample
from the same shell. Use `SessionTime::checked_add(Duration)` to compute a
`SessionDeadline` for a session or temporary grant. Tokens and deadlines from
another shell's clock are rejected. Standalone controllers can use a dedicated
`SessionClock`. Scheduled deadlines participate in Fairing's next-wake selection.
Pass the shell-connected `Waker` to `issue`: retain the value supplied to
`Authenticator::attach`, or clone `shell.handle().waker()` for a host-owned issuer.
Token installation does not rebind that waker. Publication and revocation use it
to request a UI update. Issuance and updates
allocate on the issuer side. `snapshot(now)` and direct gate-name checks borrow
the published state; they do not allocate or retry an overlapping publication.
Typed convenience checks also invoke the application's `Permission::gate` mapping,
whose allocation behavior belongs to that implementation. Lookup work depends on
the issued catalog and gate-name lengths, without a universal execution-time bound.

In `routing` mode, or without a built-in prompt method, token mode emits
`AccessEvent::SessionRequested { request, gate }`. The host authenticates and calls
`Shell::accept_auth_response(request.respond(AuthOutcome::Session(token)))`.
For hosts that use `logic`, direct delivery samples elapsed monotonic time.
Frame-only hosts retain the last supplied egui time. Both paths enforce due
expiry and idle locking before correlating and applying the response.
`Shell::cancel_authentication` invalidates that challenge. Unsolicited, stale and
consumed responses cannot install a session. The normal `UnlockRequested` event
remains available for presentation/auditing.

## Multiple roles and independent permissions

Roles belong to the authenticator's account/policy model. Expand all assigned roles
into a deduplicated gate set before issuance. An engineer may receive configuration
permissions, an analyst may receive result/export permissions, and one user may
receive both. Neither role must rank above the other. Administrator permissions are
explicit too; the name does not imply every gate. `Subject.level` remains validated
identity/display metadata and can be used by an explicitly installed local policy.

Token mode does not use the default numeric `LevelPolicy` to infer grants.
An integrator-installed `AccessPolicy` can only narrow the issued permissions:

`allowed = !quarantined && current_token_allows(gate) && local_policy_allows(gate)`.

Without an explicitly installed policy, the last term is true. Issuer permission
is checked again after a custom policy callback; revocation during that callback
cannot authorize a later protected effect. Missing tokens,
unlisted gates, expired permissions, revoked sessions and incoherent publication
reads deny protected work. A declaration without an explicit gate still uses its id; include explicit
grants for any screen that should be reachable. A single configured level does not bypass token
checks, and combining token mode with `mode = "off"` is a configuration error.
Legacy `AuthOutcome::Granted(Subject)` and direct `set_subject` do not grant token
permissions. Direct subject replacement detaches the token instead.

Reading account entries requires the current `settings.credentials` grant; token
detachment clears the cached list and management note. Opening that screen does
not grant its write operations. Token mode also
requires the applicable `settings.credentials.set_secret`, `.set_level`, `.add` or
`.remove` grant. Each operation rechecks the current token, including within one
batch. The authenticator's `CredentialAdmin` enforces account/role-specific rules
using `set_actor`; the existing level-editing screen is not a general role editor.

## Changes, expiration and logout

A controller can replace permissions without a new login. A snapshot is bound to
one publication revision: later checks through that snapshot deny after its revision
changes. The subject and session identity never change within a pair. Identities
and publication revisions never wrap; exhaustion refuses issuance or revokes the
controller rather than reusing authority.

`SessionToken::snapshot(now)` evaluates deadlines at the supplied `now`.
Keeping a snapshot does not advance that timestamp: its later permission reads
still detect publication/revocation, but do not sample wall time. External token
consumers must acquire a fresh snapshot with the current authoritative clock for
each new admission decision, rather than cache a snapshot as a lasting grant.
Fairing advances its observation time through its frame/logic update contract.

`SessionGrant::temporary(gate, until)` grants an additional permission until the
exclusive deadline. A base permission can coexist with it. Expiration checks the
current base grant; it never restores a copied pre-elevation permission set. A
whole-session deadline ends the observing session and cannot be renewed after
expiry at the publisher's supplied clock. Token mode uses these issuer deadlines
instead of the legacy `unlock_mode` temporary-subject restoration.

Fairing observes token state before rendering, during logic-only updates, before
queued commands, and at direct protected-operation boundaries. It revalidates open
screens after permission publication even when the numeric level has not changed.
Issuer revocation does not enter the bounded command queue. A frame already in
progress can finish its admitted rendering pass after a concurrent change; the
next observed update closes denied screens. Physical presentation latency and scheduler progress
are host/platform responsibilities.

`SessionController::revoke()` is terminal. Fairing drops revoked/expired tokens,
invalidates pending authentication and denies further protected work. Fairing's
logout, lock, timeout, subject replacement, authenticator replacement and fault
quarantine detach local authority before notifying an attached authenticator via
`Authenticator::session_ended_because(session_id, reason, now)`. The reason is a
`SessionEnd` (logout, lock, timeout, expiry, replacement, authenticator change,
integrator subject or fault); its default forwards to
`Authenticator::session_ended(session_id, now)`, whose default does nothing. An
issuer that keeps a lock apart from a logout — keeping its own session after a
lock and asking only for the password again — implements the reason-bearing hook.
Without an attached authenticator, the host-owned issuer coordinates controller
revocation itself. Implement that callback to revoke
only the matching controller; an old session's notification must not revoke a newer
controller. Local detachment already denies work even if notification fails.
Other readers of the pair are revoked by its controller owner.

A busy publication denies the current read but does not drop the token. At a
protected operation's check, the successful read is its authorization observation;
a subsequent concurrent revocation does not undo effects already admitted. Backend
business authorization and cancellation of an already running device operation
remain integration contracts.

Use independent controller/token pairs for web and device sessions. A device logout
must not revoke an unrelated web session. Do not share a pair between domains that
need independent login state. Session IDs are process-local opaque identities, not
network authentication tokens or cryptographic nonces.

## Security evidence and assumptions

Typed application declarations and nested scopes have an additional callback-entry
contract described below. This does not change the issuer/storage assumptions.

Kani and Verus verify seven production functions in
`access/session_rules.rs`. They cover all
u64 identity/revision/deadline values, the total observation partition, issued-grant
and local-policy intersection, and terminal authority transitions. Three additional Kani harnesses compile the
actual atomic publisher/readers with two permission cells and arbitrary u64
values, checking stored permissions, stale snapshots and terminal revocation.
The publisher obtains a writing stage only after the production revision
decision succeeds. Writing consumes that stage and returns the only value
that can commit the even revision.
These storage executions are sequential; concurrent executions have separate
Loom/SC evidence. Verus also proves
an arbitrary-length terminal-history lemma and a stable-even-interval lemma for
the single-writer sequentially consistent (SC) publication protocol. The latter
derives revision monotonicity from individual publication steps and excludes
grant or deadline stores between two matching even observations. A further
contract uses the production observation decision to prove that an accepted
read sees one payload across arbitrary trace lengths and grant counts.

The SC trace lemma assumes that concrete executions follow the modeled protocol.
Source checks guard the order of the production stores and permission reads.
Loom exhausts three bounded scenarios using the actual publication atomics:
mixed-version permission reads, a retained revision across two publications, and
revocation racing publication. Native public-API histories,
512-case generated histories, Miri and the API fuzzer exercise the real capabilities.
Positive and compile-fail clients check controller non-clonability and the reader's
lack of revoke/promotion APIs. Negative controls must reject semantic defects in
both verifiers, three additional concrete-storage mutations in Kani, and
separate defects through product witnesses.

Verus also checks that a retired authentication request cannot complete after
any number of modeled issuance, invalidation, and reply steps. The routed-shell
oracle compares actual request identities, installed sessions, and callback
effects after every step of generated histories with queued requests, declaration
changes, lock, logout, expiration, revocation, cancellation, and delayed or
duplicate replies.
The shell uses the proved production response transition for both synchronous
and asynchronous replies. A private value created after deadline processing
supplies the time needed to apply either reply. The pending request is moved out
of its slot.
Only a matching terminal answer yields the private completion value that
authorizes applying the result.

The authenticator is trusted to verify credentials, expand roles correctly and use
its controller only for authorized changes. Controller updates are authoritative;
do not publish a canceled authentication attempt directly into a live controller.
Return a new request-bound session through the authentication response path instead.
Rust type privacy restricts safe client APIs; it does not isolate malicious code in
the same process. Standard atomics, monotonic clock inputs, waking/scheduling and
arbitrary host callbacks are explicit assumptions. This evidence does not establish
complete application security, OS isolation or cryptographic authentication.

## Typed permission requirements

Enable `config.access.session_tokens` and call `build_protected`. Define your own
permission enum or small value struct and implement `Permission::gate(self)` to
map each value to its issuer-controlled token-grant identifier. Different variants
of one enum can name independent grants. Fairing owns the token comparison and
callback dispatch; permission metadata does not grant authority.

```rust
use fairing::{action, Gate, LaunchAction, ProtectedShell, Shell, ShellConfig};
use fairing::access::{Permission, Protected, SessionGrant};
use fairing::elements::{element, ElementTree};

#[derive(Clone, Copy)]
enum AppPermission { ViewResults, ExportResults }
impl Permission for AppPermission {
    fn gate(self) -> Gate {
        Gate::borrowed(match self {
            Self::ViewResults => "results.view",
            Self::ExportResults => "results.export",
        })
    }
}

fn build(ctx: &fairing::egui::Context) -> fairing::Result<ProtectedShell> {
    let mut config = ShellConfig::default();
    config.access.session_tokens = true;
    let mut shell = Shell::builder(config).build_protected(ctx)?;
    shell.add(Protected::new(AppPermission::ExportResults, action("export", |cx| {
        let _ = cx.app::<usize>();
    })));
    shell.add_elements("results", ElementTree::column(AppPermission::ViewResults, 8.0, vec![
        element(AppPermission::ViewResults, fairing::egui::vec2(200.0, 32.0), |ui, _| {
            ui.heading("Results");
        }),
        element(AppPermission::ExportResults, fairing::egui::vec2(200.0, 48.0), |ui, cx| {
            if ui.button("Export").clicked() { cx.launch(LaunchAction::run("export")); }
        }),
    ])?);
    // The issuer supplies these values after credential verification.
    let _grants = [SessionGrant::base_for(AppPermission::ViewResults),
                   SessionGrant::base_for(AppPermission::ExportResults)];
    Ok(shell)
}
```

`SessionGrant::temporary_for(value, until)` and `inactive_for(value)` use the same
mapping. A token snapshot can query `allows_permission(value)`. Values mapping to
the same grant identifier intentionally alias; role expansion and business-policy
classification belong to the application. There is no implicit administrator or
public bypass.

### External elements and framework-owned layout

Implement `PermissionBound` with a mandatory `required_permission` method returning
your enum value. Custom widgets/painters additionally implement `elements::Element`
(`measure` and `paint`). Construct `ElementTree::leaf`, `row` or `column`, then call
`ProtectedShell::add_elements`. For ordinary `Screen` implementations with the same
metadata contract, call `add_screen`. Neither API requires application code to call
a guard around each dispatched hook or child.

Fairing excludes denied children before measuring and allocating row/column space,
gaps or input regions. It builds geometry in library code, validates the plan, then
checks live authority before each paint callback. Measurement callbacks may change
issuer state: a changed session identity or publication revision discards the
prepared plan. Already-admitted output is not retroactively undone. Invalid sizes
are omitted. Stable structural node paths and grant identifiers namespace widget
IDs so hiding a sibling does not move another widget into its retained state.

The internal layout token can be reused for data checks within the same frame,
observation time and authority revision. It has no callback execution method.
Measurement and paint remain executable operations, each with a fresh admission
and a consumed execution token. A custom access policy is rechecked because its
state has no revision contract. See the [execution and layout type boundary](protected-contracts.md#execution-and-layout-types).

A registered root screen keeps its original requirement until replacement; a
screen that reports a different identifier is not executed through that binding.
Child requirements are read per plan and checked again before paint. Declaration
and value-mapping methods are side-effect-free metadata contracts. Rust compilation
enforces their presence and type compatibility, not purity of arbitrary user code.
The [extension checker](permission-metadata-check.md) checks a conservative,
terminating subset of compiled workspace metadata implementations. Run it in the
application workspace; dependency implementations outside that workspace remain
outside its certificate.

### Binding and existing declarations

`Protected::new(value, declaration)` supports screen/action/status/nav/tile
registration. Its private `PermissionBinding<P>` holds the copied user value and
normalized identifier, without caching authority. The declaration's old `.gate`
is replaced by that identifier. Denied screen/action icons are hidden. Status/nav
callbacks and tile panels retain live guards after erasure; token-mode nav cells
exclude denied custom declarations before sizing. Disabled built-in Back remains
visible. Factories are bound before construction and checked again afterward.
Denied lifecycle hooks, including `Destroyed`, are skipped; host events/destructors
handle cleanup that must run after revocation.

The original app/backend references remain available after admission. Icon/widget
extension stores lent by a protected callback are local to that invocation, even on
panic. Keep application-owned stores inside your element when persistence is needed;
do not retain custom icon IDs from callback-local stores for a later call.

Legacy `Shell` remains available. Protected construction rejects untyped global
builder hooks, including procedural wallpapers and image loaders, before setup;
data-only wallpapers remain supported. Use the element tree for typed custom UI.

### Evidence and scope

Kani and Verus check the exact admission decision, and Kani checks the actual
callback branch over arbitrary effect/payload clients. Public compiler clients
check missing metadata, missing mappings, incompatible tree permission types and
private storage. Product and mutation tests cover enum-value separation, external
registration, pre-layout filtering, authority/metadata invalidation, stable widget
identity and per-callback rechecks. These establish the implemented component and
execution-path evidence. The [common mediation gate](protected-contracts.md)
separately proves the shared monitor and automatically checks every
library-managed protected payload entry against that boundary.

Raw egui/app/backend effects inside an admitted callback, trusted authentication,
backends and destructors remain documented boundaries. The library cannot infer
arbitrary data sensitivity or cancel work already admitted. Bindings normalize
identifiers at creation; dispatch checks live authority. Tree plans allocate
vectors and revalidate metadata and authority before use.
