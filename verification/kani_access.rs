#[path = "../crates/fairing/src/access/rules.rs"]
mod rules;

#[kani::proof]
fn ordered_gates_are_monotone_and_reflexive() {
    let held: u16 = kani::any();
    let required: u16 = kani::any();
    let higher: u16 = kani::any();
    assert_eq!(rules::level_allows(held, required), held >= required);
    assert!(rules::level_allows(held, held));
    if higher >= held && rules::level_allows(held, required) {
        assert!(rules::level_allows(higher, required));
    }
}

#[kani::proof]
fn grants_cannot_use_unknown_or_lower_levels() {
    let known: bool = kani::any();
    let lock: bool = kani::any();
    let held: u16 = kani::any();
    let candidate: u16 = kani::any();
    let allowed = rules::grant_allowed(known, lock, held, candidate);
    assert_eq!(
        allowed,
        known && (candidate > held || (lock && candidate == held))
    );
}

#[kani::proof]
fn failure_accounting_never_wraps() {
    let before: u32 = kani::any();
    let after = rules::next_failure(before);
    assert!(after >= before);
    assert_eq!(after == before, before == u32::MAX);
}

#[kani::proof]
fn lockout_is_inclusive_and_cannot_be_disabled_by_more_failures() {
    let count: u32 = kani::any();
    let limit: Option<u32> = kani::any();
    assert_eq!(
        rules::lockout_reached(count, limit),
        limit.is_some_and(|n| count >= n)
    );
    if rules::lockout_reached(count, limit) {
        assert!(rules::lockout_reached(rules::next_failure(count), limit));
    }
}

#[kani::proof]
fn replies_cannot_complete_absent_or_superseded_operations() {
    let active: Option<usize> = kani::any();
    let response: usize = kani::any();
    assert_eq!(
        rules::response_is_current(active, response),
        active == Some(response)
    );
    assert!(!rules::response_is_current(None, response));
    let replacement: usize = kani::any();
    if replacement != response {
        assert!(!rules::response_is_current(Some(replacement), response));
    }
}

#[kani::proof]
fn replies_require_both_the_live_identity_and_its_bound_target() {
    let active: Option<usize> = kani::any();
    let response: usize = kani::any();
    let target_current: bool = kani::any();
    let completes = rules::response_completes_target(active, response, target_current);
    assert_eq!(completes, active == Some(response) && target_current);
    if active != Some(response) || !target_current {
        assert!(!completes);
    }
}

#[kani::proof]
fn terminal_response_transfers_the_exact_owned_request_and_answer() {
    use rules::ResponseTransition;
    let active: Option<(usize, u64)> = kani::any();
    let response: usize = kani::any();
    let current: bool = kani::any();
    let terminal: Option<u64> = kani::any();
    let accepted = active.is_some_and(|(id, _)| id == response) && current;
    let pending = active.map(|(_, request)| request);
    match rules::transition_response(active, response, current, terminal) {
        ResponseTransition::Ignored(request) => {
            assert!(!accepted);
            assert_eq!(request, pending);
        }
        ResponseTransition::Waiting(request) => {
            assert!(accepted && terminal.is_none());
            assert_eq!(Some(request), pending);
        }
        ResponseTransition::Completed(request, answer) => {
            assert!(accepted);
            assert_eq!(Some(request), pending);
            assert_eq!(Some(answer), terminal);
        }
    }
}
