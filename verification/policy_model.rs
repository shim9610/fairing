// Source template. The verifier inserts production methods verbatim.
// Token snapshots and application policy answers are independent observations.
#![allow(dead_code)]
use std::cell::Cell;
#[path = "@RULES@"]
mod session_rules;

struct Gate;
impl Gate {
    fn borrowed(_: &str) -> Self { Gate }
    fn as_str(&self) -> &'static str { "requested" }
}
impl From<&str> for Gate {
    fn from(_: &str) -> Self { Gate }
}
struct Session { subject: () }
struct Policy { answer: bool, called: Cell<bool> }
impl Policy {
    fn allows(&self, _: &(), _: &Gate) -> bool {
        assert!(!self.called.replace(true));
        self.answer
    }
}
struct Token { before: bool, after: bool, reads: Cell<u8> }
fn token_permission(token: Option<&Token>, _: (), _: &str) -> bool {
    let t = token.unwrap();
    let n = t.reads.get();
    t.reads.set(n+1);
    if n == 0 { t.before } else { t.after }
}
struct Access {
    quarantined: bool, token_sessions: bool, token_policy: bool, open: bool,
    session: Session, policy: Policy, token: Option<Token>, token_now: (),
}
impl Policy {
    fn as_ref(&self) -> &Policy { self }
}
struct OperationAdmission { live: bool, checks: Cell<u8> }
impl OperationAdmission {
    // The stamp and gate walk of the production method is bound by source text.
    fn still_allows(&self, token: Option<&Token>, _: (), _: Option<&Policy>, _: &()) -> bool {
        assert!(token.is_some());
        self.checks.set(self.checks.get() + 1);
        self.live
    }
}
mod operation_admission { pub(crate) use super::OperationAdmission; }
impl Access {
    fn levels_open(&self) -> bool { self.open }
    fn uses_session_tokens(&self) -> bool { self.token_sessions }
    @ALLOWS@
    @NAME@
    @STILL@
}
trait QueuedOperation { const GRANT: Option<&'static str>; }
struct Queued<T> { payload: T, admission: Option<OperationAdmission> }
struct Admitted<T> { payload: T, admission: Option<OperationAdmission> }
impl<T: QueuedOperation> Queued<T> {
    @REDEEM@
}
struct Named(u8);
impl QueuedOperation for Named { const GRANT: Option<&'static str> = Some("requested"); }
struct Plain(u8);
impl QueuedOperation for Plain { const GRANT: Option<&'static str> = None; }
struct CredentialGuard<'a> {
    faulted: bool, token_mode: bool, token: Option<&'a Token>, now: (),
    policy: Option<&'a Policy>, actor: &'a (), valid: bool,
}
impl CredentialGuard<'_> {
    fn current(&self) -> bool { self.valid }
    @CREDENTIAL@
}

#[kani::proof]
fn decision_boundary() {
    let fault: bool = kani::any();
    let mode: bool = kani::any();
    let custom: bool = kani::any();
    let answer: bool = kani::any();
    let open: bool = kani::any();
    let valid: bool = kani::any();
    let before: bool = kani::any();
    let after: bool = kani::any();
    let a = Access {
        quarantined: fault, token_sessions: mode, token_policy: custom, open,
        session: Session { subject: () }, token_now: (),
        policy: Policy { answer, called: Cell::new(false) },
        token: Some(Token { before, after, reads: Cell::new(0) }),
    };
    let credential: bool = kani::any();
    let result = if credential {
        CredentialGuard {
            faulted: fault, token_mode: mode, token: a.token.as_ref(), now: (),
            policy: custom.then_some(&a.policy), actor: &a.session.subject, valid,
        }.allows("requested")
    } else if kani::any() {
        a.allows(&Gate)
    } else {
        a.allows_name("requested")
    };
    let expected = if mode {
        before && after && (!custom || answer) && (!credential || valid)
    } else {
        credential || open || answer
    };
    assert!(result == (!fault && expected), "policy decision mismatch");
    let calls = if mode { before && custom } else { !credential && !open };
    assert!(a.policy.called.get() == (!fault && calls), "unexpected policy dispatch");
    assert!(a.token.as_ref().unwrap().reads.get() == if !fault && mode {2} else {0});
}

#[kani::proof]
fn queued_release() {
    let fault: bool = kani::any();
    let mode: bool = kani::any();
    let custom: bool = kani::any();
    let answer: bool = kani::any();
    let before: bool = kani::any();
    let after: bool = kani::any();
    let retained: bool = kani::any();
    let live: bool = kani::any();
    let named: bool = kani::any();
    let value: u8 = kani::any();
    let a = Access {
        quarantined: fault, token_sessions: mode, token_policy: custom, open: kani::any(),
        session: Session { subject: () }, token_now: (),
        policy: Policy { answer, called: Cell::new(false) },
        token: Some(Token { before, after, reads: Cell::new(0) }),
    };
    let admission = || retained.then(|| OperationAdmission { live, checks: Cell::new(0) });
    let (released, kept) = if named {
        match (Queued { payload: Named(value), admission: admission() }).redeem(&a) {
            Some(Admitted { payload, admission }) => (Some(payload.0), admission),
            None => (None, None),
        }
    } else {
        match (Queued { payload: Plain(value), admission: admission() }).redeem(&a) {
            Some(Admitted { payload, admission }) => (Some(payload.0), admission),
            None => (None, None),
        }
    };
    let grant = !named || (!fault && before && after && (!custom || answer));
    let expected = !mode || (retained && grant && !fault && live);
    assert!(released.is_some() == expected, "queued release disagrees with live authority");
    assert!(released.is_none() || released == Some(value), "queued release changed its payload");
    assert!(released.is_none() || kept.is_some() == retained, "queued release dropped its admission");
    let rechecked = mode && retained && grant && !fault;
    assert!(kept.is_none_or(|k| k.checks.get() == u8::from(rechecked)),
        "queued admission was not checked exactly once");
}
