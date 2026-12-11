//! Authority retained by a queued library-owned operation.

use super::{
    mediation::AuthorityPath, token_permission, AccessPolicy, Gate, SessionId, SessionToken,
    Subject,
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
