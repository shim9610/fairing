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
impl Access {
    fn levels_open(&self) -> bool { self.open }
    @ALLOWS@
    @NAME@
}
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
