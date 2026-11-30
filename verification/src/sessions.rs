//! Independent four-permission state oracle against public issuer/reader APIs.
use fairing::access::{Gate, SessionClock, SessionController, SessionError, SessionGrant, Subject};
use std::time::Duration;

pub fn exercise(events: &[u8]) {
    let host = fairing::testing::Harness::new(
        fairing::ShellConfig::default(),
        fairing::Services::builder().build(),
    )
    .unwrap();
    let origin = host.shell.now();
    let clock = SessionClock::new().unwrap();
    let names = ["measure", "configure", "export", "accounts"];
    let (mut controller, token) = SessionController::issue(
        Subject::default(),
        names
            .iter()
            .map(|name| SessionGrant::inactive(*name))
            .collect(),
        None,
        clock.sample(origin),
        fairing::services::Waker::new(&host.ctx),
    )
    .unwrap();
    let (other, peer) = SessionController::issue(
        Subject::default(),
        vec![SessionGrant::base("peer")],
        None,
        clock.sample(origin),
        fairing::services::Waker::new(&host.ctx),
    )
    .unwrap();
    assert_ne!(controller.id(), other.id());
    let mut base = [false; 4];
    let mut temporary = [0u64; 4];
    let mut revoked = false;
    let mut ticks = 0u64;
    for &event in events.iter().take(64) {
        ticks += u64::from(event % 3);
        let now = origin + Duration::from_secs(ticks);
        if event % 11 == 0 {
            controller.revoke();
            revoked = true;
        } else if event % 11 == 1 {
            assert_eq!(
                controller.replace_grants(
                    vec![SessionGrant::base("outside-catalog")],
                    None,
                    clock.sample(now)
                ),
                Err(SessionError::UnknownGate)
            );
        } else {
            let index = usize::from(event % 4);
            let mut candidate_base = base;
            let mut candidate_temporary = temporary;
            candidate_base[index] = event & 16 != 0;
            candidate_temporary[index] = if event & 32 != 0 {
                ticks + u64::from(event % 7)
            } else {
                0
            };
            let grants = names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    SessionGrant::new(
                        Gate::from(*name),
                        candidate_base[i],
                        (candidate_temporary[i] > 0).then(|| {
                            clock
                                .sample(origin)
                                .checked_add(Duration::from_secs(candidate_temporary[i]))
                                .unwrap()
                        }),
                    )
                })
                .collect();
            let result = controller.replace_grants(grants, None, clock.sample(now));
            if revoked {
                assert_eq!(result, Err(SessionError::Ended));
            } else {
                result.unwrap();
                base = candidate_base;
                temporary = candidate_temporary;
            }
        }
        for (i, name) in names.iter().enumerate() {
            let actual = token
                .snapshot(clock.sample(now))
                .is_ok_and(|s| s.allows(&Gate::from(*name)));
            assert_eq!(
                actual,
                !revoked && (base[i] || temporary[i] > ticks),
                "issuer/reader permission oracle diverged"
            );
        }
        assert!(
            peer.snapshot(clock.sample(now))
                .unwrap()
                .allows(&Gate::from("peer")),
            "one controller affected an unrelated session"
        );
    }
}

#[test]
fn public_session_history_covers_grants_expiry_revocation_and_isolation() {
    exercise(&[16, 48, 19, 50, 35, 64, 18, 1, 77, 11, 51, 32, 7]);
}

#[cfg(all(feature = "fuzz", not(miri)))]
pub use routed_authentication::check_history as routed_auth_history;

#[cfg(all(any(test, feature = "fuzz"), not(miri)))]
mod routed_authentication {
    use super::*;
    use fairing::access::{AccessEvent, AuthOutcome, AuthRequestId};
    use fairing::testing::Harness;
    use fairing::{action, LaunchAction, ShellEvent};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn register(
        shell: &mut fairing::Shell,
        id: &'static str,
        version: usize,
        calls: &Rc<RefCell<Vec<(&'static str, usize)>>>,
    ) {
        let calls = Rc::clone(calls);
        shell.add(action(id, move |_| calls.borrow_mut().push((id, version))).gate("run"));
    }

    pub fn check_history(history: &[u8]) {
        let mut config = fairing::ShellConfig::default();
        config.access.session_tokens = true;
        config.access.mode = "routing".into();
        let mut host = Harness::new(config, fairing::Services::null()).unwrap();
        let foreign = SessionClock::new().unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let ids = ["a", "b"];
        let mut versions = [0; 2];
        for id in ids {
            register(&mut host.shell, id, 0, &calls);
        }
        let mut requests: Vec<AuthRequestId> = Vec::new();
        let mut pending = None;
        let mut installed = None;
        let mut expected_calls = Vec::new();
        let mut issuers: Vec<SessionController> = Vec::new();
        for (step, &byte) in history.iter().take(48).enumerate() {
            match byte % 8 {
                op @ (0 | 1) => {
                    let target = usize::from(op);
                    host.shell
                        .handle()
                        .request_unlock("run", Some(LaunchAction::run(ids[target])));
                    host.frame();
                    let request = host
                        .shell
                        .poll_events()
                        .into_iter()
                        .find_map(|event| match event {
                            ShellEvent::Access(AccessEvent::SessionRequested {
                                request, ..
                            }) => Some(request),
                            _ => None,
                        })
                        .expect("queued request did not reach the host");
                    assert!(!requests.contains(&request), "reused a request identity");
                    pending = Some((requests.len(), target, versions[target]));
                    requests.push(request);
                }
                2 => {
                    host.shell.cancel_authentication();
                    pending = None;
                }
                op @ (3 | 4) => {
                    host.shell.launch(if op == 3 {
                        LaunchAction::Lock
                    } else {
                        LaunchAction::Logout
                    });
                    pending = None;
                    installed = None;
                }
                5 => {
                    let target = usize::from((byte >> 3) & 1);
                    if byte & 16 != 0 {
                        assert!(host.shell.remove(ids[target]));
                    }
                    versions[target] += 1;
                    register(&mut host.shell, ids[target], versions[target], &calls);
                    if pending.is_some_and(|(_, candidate, _)| candidate == target) {
                        pending = None;
                    }
                }
                6 => {
                    let observe_only = byte & 0x10 != 0;
                    if !observe_only {
                        if byte & 8 == 0 {
                            host.sleep(61.0);
                        } else if let Some(id) = installed {
                            issuers
                                .iter_mut()
                                .find(|issuer| issuer.id() == id)
                                .expect("installed token has an issuer")
                                .revoke();
                        }
                        if installed.take().is_some() {
                            pending = None;
                        }
                    }
                    host.frame();
                }
                _ if !requests.is_empty() => {
                    // Bits 3–5 select a request. Bits 6 and 7 mark expiry and a foreign clock.
                    let ordinal = match (byte >> 3) & 7 {
                        0 => requests.len() - 1,
                        selector => (usize::from(selector) - 1) % requests.len(),
                    };
                    let expired = byte & 64 != 0;
                    let foreign_clock = byte & 128 != 0;
                    let now = if foreign_clock {
                        foreign.sample(host.shell.now())
                    } else {
                        host.shell.session_time()
                    };
                    let lifetime = if expired {
                        Duration::ZERO
                    } else {
                        Duration::from_secs(60)
                    };
                    let (issuer, token) = SessionController::issue(
                        Subject::default(),
                        vec![SessionGrant::base("run")],
                        Some(now.checked_add(lifetime).unwrap()),
                        now,
                        fairing::services::Waker::new(&host.ctx),
                    )
                    .unwrap();
                    if let Some((current, target, version)) = pending {
                        if current == ordinal {
                            pending = None;
                            if !expired && !foreign_clock {
                                installed = Some(token.id());
                                expected_calls.push((ids[target], version));
                            }
                        }
                    }
                    issuers.push(issuer);
                    host.shell.accept_auth_response(
                        requests[ordinal].respond(AuthOutcome::Session(token)),
                    );
                }
                _ => {}
            }
            assert_eq!(
                host.shell.access().session_token().map(|token| token.id()),
                installed,
                "authority diverged at step {step} in {history:?}"
            );
            assert_eq!(
                *calls.borrow(),
                expected_calls,
                "continuation diverged at step {step} in {history:?}"
            );
        }
    }

    #[cfg(test)]
    use proptest::prelude::*;

    #[test]
    fn retired_challenges_stay_retired_across_lifecycle_events() {
        check_history(&[
            0, 7, 1, 6, 7, 0, 13, 7, 1, 5, 7, 7, 0, 14, 7, 1, 22, 7, 0, 3, 7, 1, 4, 7, 0, 2, 7, 1,
            0, 15, 7,
        ]);
    }

    #[test]
    fn rejected_tokens_consume_only_their_matching_challenge() {
        // A rejected token leaves the installed session alone. A stale reply
        // leaves the new challenge alone, even if the token uses a foreign clock.
        check_history(&[0, 7, 1, 71, 7, 1, 143, 7, 1, 135, 7]);
    }

    #[cfg(test)]
    proptest! {
        #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..ProptestConfig::default() })]
        #[test]
        fn routed_lifecycle_histories_match_the_state_oracle(history in prop::collection::vec(any::<u8>(), 0..49)) {
            check_history(&history);
        }
    }
}
