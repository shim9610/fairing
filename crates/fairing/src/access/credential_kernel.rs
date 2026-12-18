//! The only holder of a [`CredentialAdmin`] for mutation.
//!
//! [`AdminSession::open`] is the single constructor. It takes a request already
//! released by [`Queued::redeem`](super::operation_admission::Queued::redeem),
//! reads the live session state itself and keeps the administrator in a private
//! field. Every mutation is a method that checks the guard and then makes the
//! call with the same operands. Code outside this module cannot build a guard,
//! reach the administrator or read the operations of an unreleased batch.

use super::{
    admin_says,
    operation_admission::{Admitted, OperationAdmission, QueuedOperation},
    session_rules, token_permission, Access, AccessPolicy, AdminResult, CredentialAdmin,
    CredentialEntry, CredentialOp, Gate, Level, Secret, SessionToken, Subject,
};
use std::time::Instant;

/// The management calls of one Apply on `settings.credentials`.
/// The operations are readable only after [`AdminSession::open`] admits them.
#[derive(Debug, PartialEq)]
pub(crate) struct CredentialBatch(Vec<CredentialOp>);

impl CredentialBatch {
    pub(crate) fn new(ops: Vec<CredentialOp>) -> Self {
        Self(ops)
    }
}

impl QueuedOperation for CredentialBatch {
    // Each call needs its own grant, checked per operation by the guard.
    const GRANT: Option<&'static str> = None;
}

/// Live authority and the entry ceiling for a credential batch. Never cache
/// the result of a policy call across operations.
struct CredentialGuard<'a> {
    ceiling: Option<Level>,
    token: Option<&'a SessionToken>,
    now: Instant,
    policy: Option<&'a dyn AccessPolicy>,
    actor: &'a Subject,
    token_mode: bool,
    faulted: bool,
    admission: Option<OperationAdmission>,
}

impl CredentialGuard<'_> {
    /// Token mode has no authority without the retained admission.
    fn current(&self) -> bool {
        match &self.admission {
            Some(admission) => {
                admission.still_allows(self.token, self.now, self.policy, self.actor)
            }
            None => !self.token_mode,
        }
    }
    fn allows(&self, name: &'static str) -> bool {
        if self.faulted {
            return false;
        }
        if !self.token_mode {
            return true;
        }
        let first = token_permission(self.token, self.now, name);
        let policy = first
            && self
                .policy
                .is_none_or(|p| p.allows(self.actor, &Gate::borrowed(name)));
        session_rules::authorize(
            self.faulted,
            token_permission(self.token, self.now, name),
            policy,
        ) && self.current()
    }
    fn fits(&self, level: Level) -> bool {
        self.ceiling.is_none_or(|top| level <= top)
    }
    /// Under a level ceiling the entry must be listed, and every listed entry
    /// with this id must be within the ceiling. An id the administrator did not
    /// list is refused here. Without a ceiling the account rules are the
    /// authenticator's, which receives the actor.
    fn in_scope(&self, entries: &[CredentialEntry], id: &str) -> bool {
        let Some(top) = self.ceiling else {
            return true;
        };
        let mut listed = entries.iter().filter(|e| e.id == id).peekable();
        listed.peek().is_some() && listed.all(|e| e.level <= top)
    }
    /// A new id must not name a listed entry above the ceiling.
    fn free(&self, entries: &[CredentialEntry], id: &str) -> bool {
        entries
            .iter()
            .filter(|e| e.id == id)
            .all(|e| self.fits(e.level))
    }
}

/// One admitted batch against the live administrator.
pub(super) struct AdminSession<'a> {
    admin: &'a mut dyn CredentialAdmin,
    guard: CredentialGuard<'a>,
    entries: Vec<CredentialEntry>,
}

impl<'a> AdminSession<'a> {
    /// Admit a released batch. `screen` is the gate of `settings.credentials`.
    ///
    /// # Errors
    /// The reason shown on the screen when nothing may be changed.
    pub(super) fn open(
        access: &'a mut Access,
        request: Option<Admitted<CredentialBatch>>,
        screen: &Gate,
    ) -> Result<(Self, Vec<CredentialOp>), &'static str> {
        let admitted = request
            .filter(|_| access.allows(screen))
            .ok_or(admin_says::NOT_ALLOWED)?;
        let (CredentialBatch(ops), admission) = admitted.into_parts();
        let ceiling = (!(access.token_sessions || access.levels_open()))
            .then_some(access.session.subject.level);
        let guard = CredentialGuard {
            ceiling,
            token: access.token.as_ref(),
            now: access.token_now,
            policy: access.token_policy.then_some(access.policy.as_ref()),
            actor: &access.session.subject,
            token_mode: access.token_sessions,
            faulted: access.quarantined,
            admission,
        };
        if !guard.current() {
            return Err(admin_says::NOT_ALLOWED);
        }
        let admin = access
            .authenticator
            .as_deref_mut()
            .and_then(|a| a.admin())
            .ok_or(admin_says::NO_ADMIN)?;
        admin.set_actor(guard.actor);
        let entries = admin.list();
        Ok((
            Self {
                admin,
                guard,
                entries,
            },
            ops,
        ))
    }

    /// List again after a change so the next scope decision sees it.
    fn settle(&mut self, result: AdminResult) -> AdminResult {
        if result.is_ok() {
            self.entries = self.admin.list();
        }
        result
    }

    /// [`CredentialAdmin::set_secret`] for a listed entry within the actor's reach.
    pub(super) fn set_secret(&mut self, id: &str, secret: Secret) -> AdminResult {
        if !self.guard.allows("settings.credentials.set_secret")
            || !self.guard.in_scope(&self.entries, id)
        {
            return Err(admin_says::ENTRY_ABOVE.to_owned());
        }
        let result = self.admin.set_secret(id, secret.into_credential(id));
        self.settle(result)
    }

    /// [`CredentialAdmin::set_level`] for a listed entry, to a level the actor may give.
    pub(super) fn set_level(&mut self, id: &str, level: Level) -> AdminResult {
        if !self.guard.allows("settings.credentials.set_level")
            || !self.guard.in_scope(&self.entries, id)
        {
            return Err(admin_says::ENTRY_ABOVE.to_owned());
        }
        if !self.guard.fits(level) {
            return Err(admin_says::LEVEL_ABOVE.to_owned());
        }
        let result = self.admin.set_level(id, level);
        self.settle(result)
    }

    /// [`CredentialAdmin::add`] at a level the actor may give.
    pub(super) fn add(&mut self, id: &str, level: Level, secret: Secret) -> AdminResult {
        if !self.guard.allows("settings.credentials.add") || !self.guard.fits(level) {
            return Err(admin_says::LEVEL_ABOVE.to_owned());
        }
        if !self.guard.free(&self.entries, id) {
            return Err(admin_says::ENTRY_ABOVE.to_owned());
        }
        let result = self.admin.add(id, level, secret.into_credential(id));
        self.settle(result)
    }

    /// [`CredentialAdmin::remove`] for a listed entry within the actor's reach.
    pub(super) fn remove(&mut self, id: &str) -> AdminResult {
        if !self.guard.allows("settings.credentials.remove")
            || !self.guard.in_scope(&self.entries, id)
        {
            return Err(admin_says::ENTRY_ABOVE.to_owned());
        }
        let result = self.admin.remove(id);
        self.settle(result)
    }
}
