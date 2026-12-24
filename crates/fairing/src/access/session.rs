//! Issuer-owned, revocable multi-permission sessions. No token carries credentials.

use super::{session_rules::Observation, session_shared::Shared, Gate, Subject};
use crate::services::Waker;
use std::{
    fmt,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// Process-local identity of one issued session; never reused, including after replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(u64);

// Recent token answers on this thread. A recalled answer is the one a fresh read
// would give: the publication is still live and unrevoked, the instant and so the
// elapsed time are equal, and the name equals the immutable catalog entry it was
// answered for. Anything else reads the session again.
std::thread_local! {
    static RECENT: std::cell::RefCell<super::session_recall::Answers<(SessionId, u64, Instant), 32>> =
        const { std::cell::RefCell::new(super::session_recall::Answers::new()) };
}

/// A separate clock for standalone sessions. Fairing keeps each shell's clock private.
pub struct SessionClock(u64);

impl SessionClock {
    #[cfg(test)]
    pub(crate) const TEST: Self = Self(0);

    /// Allocate a distinct clock identity.
    ///
    /// # Errors
    /// Returns an error if the process has exhausted the identity space.
    #[allow(deprecated, reason = "fetch_update supports the declared MSRV")]
    pub fn new() -> Result<Self, SessionError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map(Self)
            .map_err(|_| SessionError::IdentityExhausted)
    }

    /// Sample this standalone clock. Use one monotonic time source throughout.
    #[must_use]
    pub fn sample(&self, now: Instant) -> SessionTime {
        SessionTime { clock: self.0, now }
    }
}

/// A current-time sample tied to one session clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionTime {
    clock: u64,
    now: Instant,
}

/// A deadline computed from a sample on the same session clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionDeadline(SessionTime);

impl SessionTime {
    /// Compute a deadline on this same clock.
    #[must_use]
    pub fn checked_add(self, duration: Duration) -> Option<SessionDeadline> {
        Some(SessionDeadline(Self {
            now: self.now.checked_add(duration)?,
            ..self
        }))
    }

    pub(crate) fn instant(self) -> Instant {
        self.now
    }
}

/// One gate's base and additional temporary permission. Omitted gates are denied.
///
/// ```compile_fail
/// let grant = fairing::access::SessionGrant {
///     gate: "private".into(), base: true, temporary_until: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionGrant {
    /// Operation name. Role names and their expansion belong to the authenticator.
    gate: Gate,
    /// Permit this gate for the session's lifetime.
    base: bool,
    /// Additional permission expires at this exact shell-clock deadline.
    temporary_until: Option<SessionDeadline>,
}

impl SessionGrant {
    /// Build the complete base/temporary grant without an exhaustive struct literal.
    #[must_use]
    pub fn new(
        gate: impl Into<Gate>,
        base: bool,
        temporary_until: Option<SessionDeadline>,
    ) -> Self {
        Self {
            gate: gate.into(),
            base,
            temporary_until,
        }
    }
    /// The gate identifier carried by this grant.
    #[must_use]
    pub fn gate(&self) -> &Gate {
        &self.gate
    }
    /// Whether the base permission is enabled.
    #[must_use]
    pub const fn is_base(&self) -> bool {
        self.base
    }
    /// The optional additional permission deadline.
    #[must_use]
    pub const fn temporary_until(&self) -> Option<SessionDeadline> {
        self.temporary_until
    }

    /// A base grant for the same application value used by a protected element.
    #[must_use]
    pub fn base_for<P: super::PermissionValue>(permission: P) -> Self {
        Self::base(permission.grant())
    }
    /// A temporary grant for an application permission value.
    #[must_use]
    pub fn temporary_for<P: super::PermissionValue>(permission: P, until: SessionDeadline) -> Self {
        Self::temporary(permission.grant(), until)
    }
    /// Reserve an application permission value for later issuance.
    #[must_use]
    pub fn inactive_for<P: super::PermissionValue>(permission: P) -> Self {
        Self::inactive(permission.grant())
    }
    /// A base permission.
    #[must_use]
    pub fn base(gate: impl Into<Gate>) -> Self {
        Self {
            gate: gate.into(),
            base: true,
            temporary_until: None,
        }
    }
    /// An additional expiring permission.
    #[must_use]
    pub fn temporary(gate: impl Into<Gate>, until: SessionDeadline) -> Self {
        Self {
            gate: gate.into(),
            base: false,
            temporary_until: Some(until),
        }
    }
    /// Reserve a gate in the session's immutable catalog without initially granting it.
    #[must_use]
    pub fn inactive(gate: impl Into<Gate>) -> Self {
        Self {
            gate: gate.into(),
            base: false,
            temporary_until: None,
        }
    }
}

/// A publication or issuance could not preserve the session contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionError {
    /// Duplicate gate in one grant set.
    DuplicateGate,
    /// A new gate needs a newly issued session/catalog.
    UnknownGate,
    /// Identity space was exhausted; identities never wrap.
    IdentityExhausted,
    /// A deadline exceeds the representable nanosecond range.
    DeadlineRange,
    /// A time sample or deadline belongs to a different session clock.
    ClockMismatch,
    /// The controller was revoked or exhausted its publication revisions.
    Ended,
}
impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
impl std::error::Error for SessionError {}

struct SessionInner {
    id: SessionId,
    subject: Subject,
    origin: SessionTime,
    catalog: Vec<Gate>,
    shared: Shared,
}

/// Sole mutation capability. Keep this in the trusted authenticator, never in a screen.
///
/// ```
/// use fairing::access::{SessionClock, SessionController, SessionGrant, Subject};
/// let ctx = egui::Context::default();
/// let now = SessionClock::new().unwrap().sample(std::time::Instant::now());
/// let (mut owner, reader) = SessionController::issue(
///     Subject::default(), vec![SessionGrant::base("results.view")], None,
///     now, fairing::services::Waker::new(&ctx),
/// ).unwrap();
/// assert!(reader.snapshot(now).unwrap().allows(&"results.view".into()));
/// owner.revoke();
/// assert!(reader.snapshot(now).is_err());
/// ```
/// Dropping it terminally revokes every token clone. It is deliberately not Clone.
///
/// ```compile_fail
/// use fairing::access::SessionController;
/// fn duplicate(controller: &SessionController) -> SessionController { controller.clone() }
/// ```
pub struct SessionController {
    inner: Arc<SessionInner>,
    waker: Waker,
}

/// Read-only capability. Clones observe the same issuer-controlled state.
/// Private storage cannot be written or converted into a controller in safe client code.
/// This is an API ownership boundary, not isolation from malicious in-process host code.
///
/// ```compile_fail
/// use fairing::access::SessionToken;
/// fn revoke(token: &mut SessionToken) { token.revoke(); }
/// ```
///
/// ```compile_fail
/// use fairing::access::{SessionController, SessionToken};
/// fn promote(token: SessionToken) -> SessionController { token.into() }
/// ```
#[derive(Clone)]
pub struct SessionToken(Arc<SessionInner>);
impl PartialEq for SessionToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for SessionToken {}
impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionToken")
            .field("id", &self.0.id)
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for SessionController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionController")
            .field("id", &self.inner.id)
            .finish_non_exhaustive()
    }
}

/// Why a read-only session observation cannot authorize work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionReadError {
    /// The supplied time sample belongs to another session clock.
    ClockMismatch,
    /// Issuer revocation or controller disposal. Terminal.
    Revoked,
    /// Session deadline reached. Terminal for the observing shell.
    Expired,
    /// An atomic publication overlaps the read. Deny work and retry on a later update.
    Updating,
}
impl fmt::Display for SessionReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}
impl std::error::Error for SessionReadError {}

/// Version-bound borrowed observation at the `now` supplied to [`SessionToken::snapshot`].
/// Permission checks revalidate publication and revocation. Deadlines use the
/// retained time; obtain another snapshot with a later `now` to advance deadline
/// checks. A changed version makes further checks deny.
pub struct SessionSnapshot<'a> {
    token: &'a SessionToken,
    revision: u64,
    now: u64,
}
impl SessionSnapshot<'_> {
    /// Check the application permission value used by a protected element.
    #[must_use]
    pub fn allows_permission<P: super::PermissionValue>(&self, permission: P) -> bool {
        self.allows(&permission.grant())
    }
    /// Immutable identity metadata; level is a display/legacy-policy attribute, not a grant.
    #[must_use]
    pub fn subject(&self) -> &Subject {
        &self.token.0.subject
    }
    /// Publication revision of this observation.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Check one explicit permission, failing closed on publication or revocation.
    #[must_use]
    pub fn allows(&self, gate: &Gate) -> bool {
        self.allows_name(gate.as_str())
    }
    /// Keep this observation's answer for `name` at `now` for [`SessionToken::recall`].
    pub(super) fn remember(&self, now: Instant, name: &str, allowed: bool) {
        let catalog = &self.token.0.catalog;
        let Ok(index) = catalog.binary_search_by(|item| item.as_str().cmp(name)) else {
            return;
        };
        RECENT.with_borrow_mut(|recent| {
            let key = (self.token.0.id, self.revision, now);
            recent.keep(key, name.as_ptr() as usize, index, allowed);
        });
    }
    pub(crate) fn allows_name(&self, name: &str) -> bool {
        self.token
            .0
            .catalog
            .binary_search_by(|item| item.as_str().cmp(name))
            .is_ok_and(|index| self.token.0.shared.allows(index, self.now, self.revision))
    }
}

fn deadline(origin: SessionTime, at: Option<SessionDeadline>) -> Result<u64, SessionError> {
    at.map_or(Ok(u64::MAX), |SessionDeadline(at)| {
        if at.clock != origin.clock {
            return Err(SessionError::ClockMismatch);
        }
        u64::try_from(at.now.saturating_duration_since(origin.now).as_nanos())
            .ok()
            .filter(|n| *n != u64::MAX)
            .ok_or(SessionError::DeadlineRange)
    })
}
fn normalize(mut grants: Vec<SessionGrant>) -> Result<Vec<SessionGrant>, SessionError> {
    grants.sort_by(|a, b| a.gate.as_str().cmp(b.gate.as_str()));
    if grants
        .windows(2)
        .any(|w| matches!(w, [a, b] if a.gate == b.gate))
    {
        return Err(SessionError::DuplicateGate);
    }
    Ok(grants)
}
fn times(origin: SessionTime, grants: &[SessionGrant]) -> Result<Vec<(u64, u64)>, SessionError> {
    grants
        .iter()
        .map(|grant| {
            Ok((
                if grant.base { u64::MAX } else { 0 },
                grant
                    .temporary_until
                    .map_or(Ok(0), |at| deadline(origin, Some(at)))?,
            ))
        })
        .collect()
}

impl SessionController {
    /// Issue one session after successful authentication, using the supplied shell-clock `now`.
    /// The initial grant list also declares every gate this controller may later update.
    /// Include inactive entries for permissions that can be granted later; adding a new gate
    /// or changing identity requires a new pair. No role ordering is imposed.
    ///
    /// For a token installed in a shell, supply that shell's `Waker` so controller
    /// updates request a UI pass. Installing the token does not replace this waker.
    ///
    /// # Errors
    /// Duplicate gates, unrepresentable deadlines or exhausted identity space.
    #[allow(deprecated, reason = "fetch_update supports the declared MSRV")]
    pub fn issue(
        subject: Subject,
        grants: Vec<SessionGrant>,
        expires_at: Option<SessionDeadline>,
        now: SessionTime,
        waker: Waker,
    ) -> Result<(Self, SessionToken), SessionError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let grants = normalize(grants)?;
        let values = times(now, &grants)?;
        let until = deadline(now, expires_at)?;
        let id = NEXT
            .fetch_update(
                Ordering::SeqCst,
                Ordering::SeqCst,
                super::session_rules::next_identity,
            )
            .map(SessionId)
            .map_err(|_| SessionError::IdentityExhausted)?;
        let inner = Arc::new(SessionInner {
            id,
            subject,
            origin: now,
            catalog: grants.into_iter().map(|g| g.gate).collect(),
            shared: Shared::new(until, &values),
        });
        Ok((
            Self {
                inner: Arc::clone(&inner),
                waker,
            },
            SessionToken(inner),
        ))
    }
    /// The immutable session identity.
    #[must_use]
    pub fn id(&self) -> SessionId {
        self.inner.id
    }

    /// Atomically replace all permissions and the overall expiry. Omitted catalog gates lose
    /// both base and temporary rights. Validation completes before any publication.
    /// Do not publish a late canceled authentication attempt; return its request-bound token
    /// through Authenticator instead. This controller is trusted authorization authority.
    ///
    /// # Errors
    /// Duplicate/unknown gates, deadline overflow, revocation or revision exhaustion.
    pub fn replace_grants(
        &mut self,
        grants: Vec<SessionGrant>,
        expires_at: Option<SessionDeadline>,
        now: SessionTime,
    ) -> Result<(), SessionError> {
        if now.clock != self.inner.origin.clock {
            return Err(SessionError::ClockMismatch);
        }
        let grants = normalize(grants)?;
        if grants.iter().any(|grant| {
            self.inner
                .catalog
                .binary_search_by(|g| g.as_str().cmp(grant.gate.as_str()))
                .is_err()
        }) {
            return Err(SessionError::UnknownGate);
        }
        let until = deadline(self.inner.origin, expires_at)?;
        let mut values = vec![(0, 0); self.inner.catalog.len()];
        let encoded = times(self.inner.origin, &grants)?;
        for (grant, value) in grants.iter().zip(encoded) {
            if let Ok(index) = self
                .inner
                .catalog
                .binary_search_by(|g| g.as_str().cmp(grant.gate.as_str()))
            {
                if let Some(slot) = values.get_mut(index) {
                    *slot = value;
                }
            }
        }
        let elapsed = u64::try_from(
            now.now
                .saturating_duration_since(self.inner.origin.now)
                .as_nanos(),
        )
        .unwrap_or(u64::MAX);
        let ok = self.inner.shared.publish(elapsed, until, &values);
        self.waker.wake();
        if ok {
            Ok(())
        } else {
            Err(SessionError::Ended)
        }
    }
    /// Terminally revoke this session and request an update through the supplied
    /// `Waker`. Repeated calls are harmless.
    pub fn revoke(&mut self) {
        self.inner.shared.revoke();
        self.waker.wake();
    }
}
impl Drop for SessionController {
    fn drop(&mut self) {
        self.inner.shared.revoke();
        let _ = crate::runtime::contain(|| self.waker.wake());
    }
}
impl SessionToken {
    pub(crate) fn matches_clock(&self, now: SessionTime) -> bool {
        self.0.origin.clock == now.clock
    }
    /// Immutable identity of this pair.
    #[must_use]
    pub fn id(&self) -> SessionId {
        self.0.id
    }
    /// Read one publication without retrying, blocking, cloning a Subject or allocating.
    /// The returned observation retains `now` for subsequent deadline checks.
    ///
    /// # Errors
    /// Returns an error for a foreign clock, a revoked or expired session, or an
    /// overlapping publication.
    pub fn snapshot(&self, time: SessionTime) -> Result<SessionSnapshot<'_>, SessionReadError> {
        if !self.matches_clock(time) {
            return Err(SessionReadError::ClockMismatch);
        }
        self.snapshot_at(time.instant())
    }

    /// Read on the already-bound clock during internal shell updates.
    pub(super) fn snapshot_at(
        &self,
        now: Instant,
    ) -> Result<SessionSnapshot<'_>, SessionReadError> {
        let elapsed = u64::try_from(now.saturating_duration_since(self.0.origin.now).as_nanos())
            .unwrap_or(u64::MAX);
        match self.0.shared.observe(elapsed) {
            Observation::Active(revision) => Ok(SessionSnapshot {
                token: self,
                revision,
                now: elapsed,
            }),
            Observation::Revoked => Err(SessionReadError::Revoked),
            Observation::Expired => Err(SessionReadError::Expired),
            Observation::Busy => Err(SessionReadError::Updating),
        }
    }
    /// The answer a fresh read of `name` at `now` would give, if this thread still holds it.
    pub(super) fn recall(&self, now: Instant, name: &str) -> Option<bool> {
        let (index, allowed, revision) = RECENT.with_borrow(|recent| {
            let (id, revision, at) = recent.key()?;
            if id != self.0.id || at != now {
                return None;
            }
            let (index, allowed) = recent.find((id, revision, at), name.as_ptr() as usize)?;
            Some((index, allowed, revision))
        })?;
        let known = self.0.catalog.get(index)?.as_str().as_bytes();
        let same = known.len() == name.len() && known.iter().eq(name.as_bytes());
        (same && self.0.shared.unchanged_since(revision)).then_some(allowed)
    }
    pub(crate) fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let elapsed = u64::try_from(now.saturating_duration_since(self.0.origin.now).as_nanos())
            .unwrap_or(u64::MAX);
        self.0
            .shared
            .next_deadline(elapsed)
            .and_then(|n| self.0.origin.now.checked_add(Duration::from_nanos(n)))
    }
}

#[cfg(all(test, feature = "settings"))]
mod tests {
    use super::*;
    use crate::access::{
        Access, AdminResult, AuthMethod, AuthOutcome, AuthRequestId, Authenticator, Credential,
        CredentialAdmin, CredentialEntry, CredentialOp, Secret,
    };
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    struct Admin {
        owner: Rc<RefCell<SessionController>>,
        calls: Rc<Cell<usize>>,
        lists: Rc<Cell<usize>>,
    }
    impl Authenticator for Admin {
        fn methods(&self) -> Vec<AuthMethod> {
            Vec::new()
        }
        fn submit(&mut self, _: AuthRequestId, _: Credential, _: Instant) -> AuthOutcome {
            AuthOutcome::Pending
        }
        fn admin(&mut self) -> Option<&mut dyn CredentialAdmin> {
            Some(self)
        }
    }
    impl CredentialAdmin for Admin {
        fn list(&self) -> Vec<CredentialEntry> {
            self.lists.set(self.lists.get() + 1);
            Vec::new()
        }
        fn set_secret(&mut self, _: &str, _: Credential) -> AdminResult {
            self.calls.set(self.calls.get() + 1);
            self.owner.borrow_mut().revoke();
            Ok(())
        }
        fn set_level(&mut self, _: &str, _: super::super::Level) -> AdminResult {
            self.calls.set(self.calls.get() + 1);
            Ok(())
        }
        fn add(&mut self, _: &str, _: super::super::Level, _: Credential) -> AdminResult {
            self.calls.set(self.calls.get() + 1);
            Ok(())
        }
        fn remove(&mut self, _: &str) -> AdminResult {
            self.calls.set(self.calls.get() + 1);
            Ok(())
        }
    }

    #[test]
    fn credential_batches_check_each_current_operation_and_stop_after_revocation(
    ) -> crate::Result<()> {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let (controller, token) = SessionController::issue(
            Subject::default(),
            vec![
                SessionGrant::base("settings.credentials"),
                SessionGrant::base("settings.credentials.set_secret"),
                SessionGrant::base("settings.credentials.remove"),
            ],
            None,
            crate::access::SessionClock::TEST.sample(now),
            Waker::new(&ctx),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        let owner = Rc::new(RefCell::new(controller));
        let calls = Rc::new(Cell::new(0));
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        access.install_authenticator(Box::new(Admin {
            owner,
            calls: Rc::clone(&calls),
            lists: Rc::new(Cell::new(0)),
        }));
        assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
        let request = access.admin_request(vec![
            CredentialOp::SetSecret {
                id: "one".into(),
                secret: Secret::Pin("1234".into()),
            },
            CredentialOp::Remove { id: "two".into() },
        ]);
        access.apply_admin(request, &Gate::borrowed("settings.credentials"));
        assert_eq!(
            calls.get(),
            1,
            "credential operation after revocation reached the authenticator"
        );
        assert_eq!(
            access
                .admin_note()
                .map(|note| (note.done.len(), note.refused.len())),
            Some((1, 1))
        );
        Ok(())
    }

    #[test]
    fn opening_the_credentials_screen_does_not_grant_credential_write_permissions(
    ) -> crate::Result<()> {
        // The second case is the control: with the operation grants issued, both calls
        // reach the administrator, so the refusal above is not a counting accident.
        for (grants, expected) in [
            (vec!["settings.credentials"], 0),
            (
                vec![
                    "settings.credentials",
                    "settings.credentials.remove",
                    "settings.credentials.set_level",
                ],
                2,
            ),
        ] {
            let ctx = egui::Context::default();
            let now = Instant::now();
            let (controller, token) = SessionController::issue(
                Subject::default(),
                grants.into_iter().map(SessionGrant::base).collect(),
                None,
                crate::access::SessionClock::TEST.sample(now),
                Waker::new(&ctx),
            )
            .map_err(|e| crate::Error::Config(e.to_string()))?;
            let calls = Rc::new(Cell::new(0));
            let config = crate::config::AccessConfig {
                session_tokens: true,
                ..crate::config::AccessConfig::default()
            };
            let mut access = Access::from_config(&config)?;
            access.install_authenticator(Box::new(Admin {
                owner: Rc::new(RefCell::new(controller)),
                calls: Rc::clone(&calls),
                lists: Rc::new(Cell::new(0)),
            }));
            assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
            let request = access.admin_request(vec![
                CredentialOp::Remove { id: "one".into() },
                CredentialOp::SetLevel {
                    id: "one".into(),
                    level: super::super::Level(0),
                },
            ]);
            access.apply_admin(request, &Gate::borrowed("settings.credentials"));
            assert_eq!(
                calls.get(),
                expected,
                "screen permission authorized an unissued credential operation, or a granted one did not run"
            );
        }
        Ok(())
    }

    #[test]
    fn credential_listing_requires_a_current_view_grant_and_refreshes_after_publication(
    ) -> crate::Result<()> {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let (controller, token) = SessionController::issue(
            Subject::default(),
            vec![SessionGrant::inactive("settings.credentials")],
            None,
            crate::access::SessionClock::TEST.sample(now),
            Waker::new(&ctx),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        let owner = Rc::new(RefCell::new(controller));
        let lists = Rc::new(Cell::new(0));
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        access.install_authenticator(Box::new(Admin {
            owner: Rc::clone(&owner),
            calls: Rc::new(Cell::new(0)),
            lists: Rc::clone(&lists),
        }));
        assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
        access.refresh_credentials();
        assert_eq!(
            lists.get(),
            0,
            "unissued view permission fetched account entries"
        );
        let sample = crate::access::SessionClock::TEST.sample(now);
        owner
            .borrow_mut()
            .replace_grants(
                vec![SessionGrant::base("settings.credentials")],
                None,
                sample,
            )
            .map_err(|e| crate::Error::Config(e.to_string()))?;
        let _ = access.sync_token(now);
        access.refresh_credentials();
        assert_eq!(lists.get(), 1);
        owner.borrow_mut().revoke();
        let _ = access.sync_token(now);
        access.refresh_credentials();
        assert_eq!(lists.get(), 1, "revoked session fetched account entries");
        Ok(())
    }
    /// Token mode has no fallback: a request without retained authority, or one whose session
    /// was revoked while it waited, is not released, and an unreleased request changes nothing.
    #[test]
    fn a_queued_batch_is_released_only_by_a_live_matching_session() -> crate::Result<()> {
        use crate::access::credential_kernel::CredentialBatch;
        use crate::access::operation_admission::{OperationAdmission, Queued};
        let ctx = egui::Context::default();
        let now = Instant::now();
        let (controller, token) = SessionController::issue(
            Subject::default(),
            vec![
                SessionGrant::base("settings.credentials"),
                SessionGrant::base("settings.credentials.remove"),
            ],
            None,
            crate::access::SessionClock::TEST.sample(now),
            Waker::new(&ctx),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        let owner = Rc::new(RefCell::new(controller));
        let calls = Rc::new(Cell::new(0));
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        access.install_authenticator(Box::new(Admin {
            owner: Rc::clone(&owner),
            calls: Rc::clone(&calls),
            lists: Rc::new(Cell::new(0)),
        }));
        assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
        let batch = || CredentialBatch::new(vec![CredentialOp::Remove { id: "one".into() }]);
        assert!(
            Queued::new(batch(), None).redeem(&access).is_none(),
            "a request without retained authority was released"
        );
        let stamp = access.authority_stamp();
        let waiting = Queued::new(
            batch(),
            stamp.map(|stamp| OperationAdmission::new(stamp, None)),
        );
        owner.borrow_mut().revoke();
        let released = waiting.redeem(&access);
        assert!(released.is_none(), "a revoked session released its request");
        access.apply_admin(released, &Gate::borrowed("settings.credentials"));
        assert_eq!(calls.get(), 0);
        Ok(())
    }

    /// A snapshot answers only for the publication it observed: after a revocation or a
    /// republication of the same grants, its checks deny.
    #[test]
    fn a_snapshot_denies_once_its_session_is_revoked_or_republished() -> crate::Result<()> {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let grants = || vec![SessionGrant::base("test.gate")];
        let gate = Gate::borrowed("test.gate");
        let sample = crate::access::SessionClock::TEST.sample(now);
        let issue = || {
            SessionController::issue(Subject::default(), grants(), None, sample, Waker::new(&ctx))
                .map_err(|e| crate::Error::Config(e.to_string()))
        };

        let (mut controller, token) = issue()?;
        let snapshot = token
            .snapshot_at(now)
            .map_err(|e| crate::Error::Config(e.to_string()))?;
        assert!(snapshot.allows(&gate));
        controller.revoke();
        assert!(
            !snapshot.allows(&gate),
            "a snapshot outlived its revoked session"
        );

        let (mut controller, token) = issue()?;
        let snapshot = token
            .snapshot_at(now)
            .map_err(|e| crate::Error::Config(e.to_string()))?;
        assert!(snapshot.allows(&gate));
        controller
            .replace_grants(grants(), None, sample)
            .map_err(|e| crate::Error::Config(e.to_string()))?;
        assert!(
            !snapshot.allows(&gate),
            "a snapshot outlived the publication it observed"
        );
        Ok(())
    }

    /// Each issued session has its own identity, so authority retained under one
    /// session is never released under the next, even at the same revision.
    #[test]
    fn a_request_retained_under_one_session_is_not_released_under_the_next() -> crate::Result<()> {
        use crate::access::credential_kernel::CredentialBatch;
        use crate::access::operation_admission::{OperationAdmission, Queued};
        let ctx = egui::Context::default();
        let now = Instant::now();
        let issue = || {
            SessionController::issue(
                Subject::default(),
                vec![
                    SessionGrant::base("settings.credentials"),
                    SessionGrant::base("settings.credentials.remove"),
                ],
                None,
                crate::access::SessionClock::TEST.sample(now),
                Waker::new(&ctx),
            )
            .map_err(|e| crate::Error::Config(e.to_string()))
        };
        let (first, _) = issue()?;
        let (second, second_token) = issue()?;
        let (third, third_token) = issue()?;
        assert_ne!(first.id(), second.id(), "two sessions share an identity");
        assert_ne!(second.id(), third.id(), "two sessions share an identity");
        assert_ne!(first.id(), third.id(), "two sessions share an identity");
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        let calls = Rc::new(Cell::new(0));
        access.install_authenticator(Box::new(Admin {
            owner: Rc::new(RefCell::new(third)),
            calls: Rc::clone(&calls),
            lists: Rc::new(Cell::new(0)),
        }));
        let sample = crate::access::SessionClock::TEST.sample(now);
        assert!(access.install_session(second_token, sample));
        let retained = access
            .authority_stamp()
            .map(|stamp| OperationAdmission::new(stamp, None));
        assert!(access.install_session(third_token, sample));
        let batch = CredentialBatch::new(vec![CredentialOp::Remove { id: "one".into() }]);
        let released = Queued::new(batch, retained).redeem(&access);
        assert!(
            released.is_none(),
            "the next session released an earlier session's request"
        );
        access.apply_admin(released, &Gate::borrowed("settings.credentials"));
        assert_eq!(calls.get(), 0);
        Ok(())
    }

    /// The credential kernel compares the retained admission itself: a released
    /// request whose session moved to a new revision before it was opened changes
    /// nothing, even when every grant it needs is still issued.
    #[test]
    fn a_released_batch_is_refused_once_its_session_revision_moves() -> crate::Result<()> {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let grants = || {
            vec![
                SessionGrant::base("settings.credentials"),
                SessionGrant::base("settings.credentials.remove"),
            ]
        };
        let (controller, token) = SessionController::issue(
            Subject::default(),
            grants(),
            None,
            crate::access::SessionClock::TEST.sample(now),
            Waker::new(&ctx),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        let owner = Rc::new(RefCell::new(controller));
        let calls = Rc::new(Cell::new(0));
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        access.install_authenticator(Box::new(Admin {
            owner: Rc::clone(&owner),
            calls: Rc::clone(&calls),
            lists: Rc::new(Cell::new(0)),
        }));
        assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
        let ops = || vec![CredentialOp::Remove { id: "one".into() }];
        let gate = Gate::borrowed("settings.credentials");

        // Control: a release opened under the same revision reaches the administrator.
        let live = access.admin_request(ops());
        assert!(
            live.is_some(),
            "the live session did not release its request"
        );
        access.apply_admin(live, &gate);
        assert_eq!(
            calls.get(),
            1,
            "a live release did not reach the administrator"
        );

        let released = access.admin_request(ops());
        assert!(
            released.is_some(),
            "the live session did not release its request"
        );
        owner
            .borrow_mut()
            .replace_grants(
                grants(),
                None,
                crate::access::SessionClock::TEST.sample(now),
            )
            .map_err(|e| crate::Error::Config(e.to_string()))?;
        access.apply_admin(released, &gate);
        assert_eq!(
            calls.get(),
            1,
            "a release from an earlier session revision reached the administrator"
        );
        Ok(())
    }

    #[test]
    fn credential_policy_revocation_is_rechecked_before_dispatch() -> crate::Result<()> {
        struct RevokePolicy(Rc<RefCell<SessionController>>);
        impl crate::access::AccessPolicy for RevokePolicy {
            fn allows(&self, _: &Subject, gate: &Gate) -> bool {
                // The screen gate passes. The operation grant is revoked while it is checked.
                if gate.as_str() == "settings.credentials.remove" {
                    self.0.borrow_mut().revoke();
                }
                true
            }
        }
        let ctx = egui::Context::default();
        let now = Instant::now();
        let (controller, token) = SessionController::issue(
            Subject::default(),
            vec![
                SessionGrant::base("settings.credentials"),
                SessionGrant::base("settings.credentials.remove"),
            ],
            None,
            crate::access::SessionClock::TEST.sample(now),
            Waker::new(&ctx),
        )
        .map_err(|e| crate::Error::Config(e.to_string()))?;
        let owner = Rc::new(RefCell::new(controller));
        let calls = Rc::new(Cell::new(0));
        let config = crate::config::AccessConfig {
            session_tokens: true,
            ..crate::config::AccessConfig::default()
        };
        let mut access = Access::from_config(&config)?;
        access.install_authenticator(Box::new(Admin {
            owner: Rc::clone(&owner),
            calls: Rc::clone(&calls),
            lists: Rc::new(Cell::new(0)),
        }));
        assert!(access.install_session(token, crate::access::SessionClock::TEST.sample(now)));
        access.set_policy(Box::new(RevokePolicy(owner)));
        let request = access.admin_request(vec![CredentialOp::Remove { id: "one".into() }]);
        assert!(request.is_some(), "the session was live when released");
        access.apply_admin(request, &Gate::borrowed("settings.credentials"));
        assert_eq!(
            calls.get(),
            0,
            "policy callback revoked account authority before dispatch"
        );
        Ok(())
    }
}

#[cfg(test)]
mod public_value_tests {
    use super::{SessionClock, SessionController, SessionError, SessionGrant, Subject};
    use crate::services::Waker;
    use std::time::{Duration, Instant};

    /// A committed revision is even and advances by two. An odd revision is a write
    /// in progress and has no successor. The last even revision has none either, so a
    /// revision is never reused by wrapping.
    #[test]
    fn revisions_never_repeat_and_end_before_they_wrap() {
        assert_eq!(super::super::session_rules::next_revision(0), Some(2));
        assert_eq!(
            super::super::session_rules::next_revision(u64::MAX - 3),
            Some(u64::MAX - 1)
        );
        assert_eq!(
            super::super::session_rules::next_revision(1),
            None,
            "a write in progress advanced"
        );
        assert_eq!(
            super::super::session_rules::next_revision(u64::MAX - 2),
            None,
            "a write in progress advanced"
        );
        assert_eq!(
            super::super::session_rules::next_revision(u64::MAX - 1),
            None,
            "the last revision advanced"
        );
        assert_eq!(
            super::super::session_rules::next_identity(u64::MAX),
            None,
            "the identity space wrapped"
        );
        let last = super::super::session_rules::ControlState {
            revision: u64::MAX - 1,
            revoked: false,
        };
        assert_eq!(
            super::super::session_rules::transition(
                last,
                super::super::session_rules::ControlEvent::Publish { now: 0, until: 1 }
            ),
            super::super::session_rules::ControlState {
                revision: u64::MAX - 1,
                revoked: true,
            },
            "an exhausted session was not revoked"
        );
    }

    /// A grant reports what it was built with, and a token equals only a handle to the
    /// same session.
    #[test]
    fn grants_and_tokens_report_what_they_hold() -> Result<(), SessionError> {
        let now = SessionClock::TEST.sample(Instant::now());
        let until = now
            .checked_add(Duration::from_secs(5))
            .ok_or(SessionError::DeadlineRange)?;
        let base = SessionGrant::base("a");
        assert_eq!((base.is_base(), base.temporary_until()), (true, None));
        let temporary = SessionGrant::temporary("a", until);
        assert_eq!(
            (temporary.is_base(), temporary.temporary_until()),
            (false, Some(until))
        );
        let inactive = SessionGrant::inactive("a");
        assert_eq!(
            (inactive.is_base(), inactive.temporary_until()),
            (false, None)
        );

        let waker = Waker::new(&egui::Context::default());
        let issue = || {
            SessionController::issue(
                Subject::default(),
                vec![base.clone()],
                None,
                now,
                waker.clone(),
            )
        };
        let (_first, token) = issue()?;
        let (_second, other) = issue()?;
        assert!(token == token.clone(), "a clone is the same session");
        assert!(token != other, "two sessions compared equal");
        assert_eq!(SessionError::Ended.to_string(), "Ended");
        assert_eq!(super::SessionReadError::Revoked.to_string(), "Revoked");
        Ok(())
    }
}

#[cfg(test)]
mod recall_tests {
    use super::super::token_permission as read;
    use super::{SessionClock, SessionController, SessionError, SessionGrant, Subject};
    use crate::services::Waker;
    use std::time::{Duration, Instant};

    fn issue(
        grants: Vec<SessionGrant>,
        now: super::SessionTime,
    ) -> Result<(SessionController, super::SessionToken), SessionError> {
        let waker = Waker::new(&egui::Context::default());
        SessionController::issue(Subject::default(), grants, None, now, waker)
    }

    /// Layout asks the same gate many times a frame; the second ask of a name at the
    /// same instant must be answered from the record rather than a new session read.
    #[test]
    fn a_repeated_ask_is_answered_from_the_record() -> Result<(), SessionError> {
        let now = SessionClock::TEST.sample(Instant::now());
        let grants = vec![SessionGrant::base("a"), SessionGrant::inactive("b")];
        let (_owner, token) = issue(grants, now)?;
        let at = now.instant();
        let (a, b) = ("a", "b");
        assert_eq!(token.recall(at, a), None, "nothing was read yet");
        assert!(read(Some(&token), at, a));
        assert!(!read(Some(&token), at, b));
        assert_eq!(
            token.recall(at, a),
            Some(true),
            "a granted answer was not kept"
        );
        assert_eq!(
            token.recall(at, b),
            Some(false),
            "a denied answer was not kept"
        );
        Ok(())
    }

    /// A recalled answer never outlives what it was read from: revocation, a new
    /// publication, a later instant or another session each read the session again.
    #[test]
    fn a_recalled_answer_is_the_answer_a_fresh_read_gives() -> Result<(), SessionError> {
        let start = Instant::now();
        let now = SessionClock::TEST.sample(start);
        let soon = now
            .checked_add(Duration::from_secs(1))
            .ok_or(SessionError::DeadlineRange)?;
        let grants = vec![SessionGrant::base("a"), SessionGrant::temporary("b", soon)];
        let (mut owner, token) = issue(grants, now)?;
        let at = now.instant();
        assert!(read(Some(&token), at, "a") && read(Some(&token), at, "a"));
        assert!(read(Some(&token), at, "b") && read(Some(&token), at, "b"));

        let later = at + Duration::from_secs(2);
        assert!(
            !read(Some(&token), later, "b"),
            "an expired grant was recalled"
        );
        assert!(read(Some(&token), later, "a"));

        owner.replace_grants(vec![SessionGrant::base("b")], None, now)?;
        assert!(
            !read(Some(&token), later, "a"),
            "a withdrawn grant was recalled"
        );
        assert!(read(Some(&token), later, "b"));

        let reserved = vec![SessionGrant::inactive("a"), SessionGrant::inactive("b")];
        let (mut other, stranger) = issue(reserved, now)?;
        other.replace_grants(Vec::new(), None, now)?;
        assert!(
            !read(Some(&stranger), later, "b"),
            "another session's answer was recalled"
        );
        assert!(read(Some(&token), later, "b"));

        owner.revoke();
        assert!(
            !read(Some(&token), later, "b"),
            "a revoked session was recalled"
        );
        assert!(!read(None, later, "b"));
        Ok(())
    }

    /// An answer is recalled by where its name lives, and only for the same name.
    /// New contents at that address, or more names than are kept, are read afresh.
    #[test]
    fn a_name_is_recalled_only_while_it_spells_the_same_gate() -> Result<(), SessionError> {
        let now = SessionClock::TEST.sample(Instant::now());
        let mut grants = vec![SessionGrant::base("ab")];
        grants.extend((0..40).map(|i| SessionGrant::inactive(format!("z{i:02}"))));
        let (_owner, token) = issue(grants, now)?;
        let at = now.instant();
        let mut name = String::from("ab");
        assert!(read(Some(&token), at, &name));
        name.replace_range(1..2, "c");
        assert_eq!(name, "ac");
        assert!(
            !read(Some(&token), at, &name),
            "a changed name took another gate's answer"
        );
        name.replace_range(1..2, "b");
        assert!(read(Some(&token), at, &name));
        for i in 0..40 {
            let reserved = format!("z{i:02}");
            assert!(!read(Some(&token), at, &reserved) && !read(Some(&token), at, &reserved));
        }
        assert!(read(Some(&token), at, "ab"), "a full record lost an answer");
        assert!(!read(Some(&token), at, "missing"));
        Ok(())
    }
}
