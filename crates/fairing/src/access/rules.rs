//! Decisions shared by public access APIs and the verification harnesses.

pub(crate) fn level_allows(held: u16, required: u16) -> bool {
    held >= required
}

pub(crate) fn grant_allowed(known: bool, lock: bool, held: u16, candidate: u16) -> bool {
    known
        && if lock {
            candidate >= held
        } else {
            candidate > held
        }
}

pub(crate) fn next_failure(current: u32) -> u32 {
    current.saturating_add(1)
}

pub(crate) fn lockout_reached(failures: u32, limit: Option<u32>) -> bool {
    match limit {
        Some(limit) => failures >= limit,
        None => false,
    }
}

/// A response may complete only the still-active operation.
pub(crate) fn response_is_current(active: Option<usize>, response: usize) -> bool {
    active == Some(response)
}

/// A current response may complete only the exact target retained with its request.
pub(crate) fn response_completes_target(
    active: Option<usize>,
    response: usize,
    target_current: bool,
) -> bool {
    response_is_current(active, response) && target_current
}

/// The owned request is either retained or transferred to the recipient, once.
pub(crate) enum ResponseTransition<T, O> {
    Ignored(Option<T>),
    Waiting(T),
    Completed(T, O),
}

pub(crate) fn transition_response<T, O>(
    active: Option<(usize, T)>,
    response: usize,
    target_current: bool,
    terminal: Option<O>,
) -> ResponseTransition<T, O> {
    match active {
        None => ResponseTransition::Ignored(None),
        Some((id, request)) => {
            if !response_completes_target(Some(id), response, target_current) {
                ResponseTransition::Ignored(Some(request))
            } else if let Some(outcome) = terminal {
                ResponseTransition::Completed(request, outcome)
            } else {
                ResponseTransition::Waiting(request)
            }
        }
    }
}
