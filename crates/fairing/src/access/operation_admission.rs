//! Authority retained by a queued library-owned operation.
//!
//! A queued request is stored as [`Queued`]. Its payload has no reader. The
//! only way out is [`Queued::redeem`], which reads the live session token and
//! returns [`Admitted`] on success. Neither value can be built or opened from
//! outside this module, so a dispatch arm that skips the check does not compile.

use super::{
    mediation::AuthorityPath, token_permission, Access, AccessPolicy, Gate, SessionId,
    SessionToken, Subject,
};
use std::time::Instant;

type Stamp = (SessionId, u64);

/// The original session revision and gates, without an executable payload.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OperationAdmission {
    stamp: Stamp,
    gates: Vec<Gate>,
}

impl OperationAdmission {
    pub(crate) fn new(stamp: Stamp, path: Option<&AuthorityPath<'_>>) -> Self {
        let mut gates = Vec::new();
        let mut next = path;
        while let Some(ancestor) = next {
            gates.push(ancestor.gate.clone());
            next = ancestor.parent;
        }
        Self { stamp, gates }
    }

    pub(super) fn still_allows(
        &self,
        token: Option<&SessionToken>,
        now: Instant,
        policy: Option<&dyn AccessPolicy>,
        subject: &Subject,
    ) -> bool {
        let Some(token) = token else { return false };
        let current = || {
            token.id() == self.stamp.0
                && token
                    .snapshot_at(now)
                    .is_ok_and(|snapshot| snapshot.revision() == self.stamp.1)
        };
        current()
            && self.gates.iter().all(|gate| {
                token_permission(Some(token), now, gate.as_str())
                    && policy.is_none_or(|policy| policy.allows(subject, gate))
            })
            && current()
    }
}

/// The operation grant a queued payload needs at dispatch, fixed by its type.
/// The dispatch site cannot select a weaker requirement.
pub(crate) trait QueuedOperation {
    /// The token-mode grant checked together with the retained admission.
    const GRANT: Option<&'static str>;
}

/// A protected request waiting in the shell queue. Not `Clone`: one request
/// yields at most one admitted execution.
#[derive(Debug, PartialEq)]
pub(crate) struct Queued<T> {
    payload: T,
    admission: Option<OperationAdmission>,
}

impl<T: QueuedOperation> Queued<T> {
    /// Store a payload with the authority observed where it was requested.
    pub(crate) fn new(payload: T, admission: Option<OperationAdmission>) -> Self {
        Self { payload, admission }
    }

    /// Read the live session and release the payload only if it still holds.
    ///
    /// Token mode requires the retained admission, the same session revision,
    /// every gate on the originating path and the operation grant of `T`.
    /// A shell without session tokens has no retained authority to compare and
    /// leaves the decision to the checks of the consuming operation.
    pub(crate) fn redeem(self, access: &Access) -> Option<Admitted<T>> {
        let Self { payload, admission } = self;
        let live = !access.uses_session_tokens()
            || admission.as_ref().is_some_and(|admission| {
                T::GRANT.is_none_or(|name| access.allows_name(name))
                    && access.still_allows_operation(admission)
            });
        live.then_some(Admitted { payload, admission })
    }
}

/// A payload released by [`Queued::redeem`]. There is no other constructor.
pub(crate) struct Admitted<T> {
    payload: T,
    admission: Option<OperationAdmission>,
}

impl<T> Admitted<T> {
    /// Consume the admission. The retained authority stays attached so a later
    /// stage can check it again.
    pub(crate) fn into_parts(self) -> (T, Option<OperationAdmission>) {
        (self.payload, self.admission)
    }
}
