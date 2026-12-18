// Source template. The production credential kernel and session rules are
// compiled verbatim through #[path]; only their surroundings are modelled.
// Token snapshots, the retained admission, the screen gate and the host policy
// answer are independent observations. The administrator records what it is asked.
#![allow(dead_code, unused_imports)]
mod access {
    use std::cell::Cell;
    use std::rc::Rc;

    pub(crate) type Instant = u8;
    #[path = "@RULES@"]
    pub(crate) mod session_rules;
    #[path = "@KERNEL@"]
    pub(crate) mod credential_kernel;

    pub(crate) mod admin_says {
        pub(crate) const NO_ADMIN: &str = "no admin";
        pub(crate) const NOT_ALLOWED: &str = "not allowed";
        pub(crate) const ENTRY_ABOVE: &str = "entry above";
        pub(crate) const LEVEL_ABOVE: &str = "level above";
    }
    pub(crate) mod operation_admission {
        use super::{AccessPolicy, Instant, SessionToken, Subject};
        use std::cell::Cell;
        pub(crate) trait QueuedOperation {
            const GRANT: Option<&'static str>;
        }
        /// The session can end between opening a batch and a later call:
        /// the first check and every later one are separate observations.
        pub(crate) struct OperationAdmission {
            pub(crate) first: bool,
            pub(crate) later: bool,
            pub(crate) now: Instant,
            pub(crate) checks: Cell<u8>,
        }
        impl OperationAdmission {
            pub(crate) fn still_allows(
                &self,
                _: Option<&SessionToken>,
                now: Instant,
                _: Option<&dyn AccessPolicy>,
                _: &Subject,
            ) -> bool {
                let check = self.checks.get();
                self.checks.set(check.saturating_add(1));
                now == self.now && if check == 0 { self.first } else { self.later }
            }
        }
        pub(crate) struct Admitted<T> {
            pub(crate) payload: T,
            pub(crate) admission: Option<OperationAdmission>,
        }
        impl<T> Admitted<T> {
            pub(crate) fn into_parts(self) -> (T, Option<OperationAdmission>) {
                (self.payload, self.admission)
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, PartialOrd)]
    pub(crate) struct Level(pub(crate) u8);
    pub(crate) struct Subject {
        pub(crate) level: Level,
    }
    pub(crate) struct Session {
        pub(crate) subject: Subject,
    }
    pub(crate) struct Gate(&'static str);
    impl Gate {
        pub(crate) fn borrowed(name: &'static str) -> Self {
            Gate(name)
        }
    }
    pub(crate) trait AccessPolicy {
        fn allows(&self, subject: &Subject, gate: &Gate) -> bool;
    }
    struct Policy {
        answer: bool,
        grant: &'static str,
        actor: u8,
    }
    impl AccessPolicy for Policy {
        fn allows(&self, subject: &Subject, gate: &Gate) -> bool {
            self.answer && gate.0.len() == self.grant.len() && subject.level.0 == self.actor
        }
    }
    /// Two reads of one grant on the bound clock. Any other name or time is not
    /// issued. The four operation grants have distinct lengths, which identifies
    /// them without a byte scan.
    pub(crate) struct SessionToken {
        before: bool,
        after: bool,
        grant: &'static str,
        now: Instant,
        reads: Cell<u8>,
    }
    pub(crate) fn token_permission(token: Option<&SessionToken>, now: Instant, name: &str) -> bool {
        let Some(token) = token else { return false };
        let read = token.reads.get();
        token.reads.set(read + 1);
        now == token.now
            && name.len() == token.grant.len()
            && if read == 0 { token.before } else { token.after }
    }
    #[derive(Debug, PartialEq)]
    pub(crate) struct CredentialOp;
    pub(crate) struct Credential;
    pub(crate) struct Secret;
    impl Secret {
        pub(crate) fn into_credential(self, _: &str) -> Credential {
            Credential
        }
    }
    pub(crate) type AdminResult = Result<(), String>;
    /// A one-byte entry id. The kernel compares it with the requested `&str`.
    pub(crate) struct EntryId(u8);
    impl PartialEq<&str> for EntryId {
        fn eq(&self, other: &&str) -> bool {
            other.len() == 1 && other.as_bytes()[0] == self.0
        }
    }
    pub(crate) struct CredentialEntry {
        pub(crate) id: EntryId,
        pub(crate) level: Level,
    }
    pub(crate) trait CredentialAdmin {
        fn set_actor(&mut self, subject: &Subject);
        fn list(&self) -> Vec<CredentialEntry>;
        fn set_secret(&mut self, id: &str, credential: Credential) -> AdminResult;
        fn set_level(&mut self, id: &str, level: Level) -> AdminResult;
        fn add(&mut self, id: &str, level: Level, credential: Credential) -> AdminResult;
        fn remove(&mut self, id: &str) -> AdminResult;
    }
    pub(crate) trait Authenticator {
        fn admin(&mut self) -> Option<&mut dyn CredentialAdmin>;
    }
    pub(crate) struct Access {
        quarantined: bool,
        token_sessions: bool,
        token_policy: bool,
        open: bool,
        screen: bool,
        token: Option<SessionToken>,
        token_now: Instant,
        // State a wrong wiring could read instead: another clock and another subject.
        since: Instant,
        initial: Subject,
        policy: Box<dyn AccessPolicy>,
        session: Session,
        authenticator: Option<Box<dyn Authenticator>>,
    }
    impl Access {
        fn levels_open(&self) -> bool {
            self.open
        }
        pub(crate) fn allows(&self, _: &Gate) -> bool {
            self.screen
        }
    }

    const IDS: [&str; 3] = ["a", "b", "c"];
    fn index(id: &str) -> u8 {
        if id.len() == 1 {
            id.as_bytes()[0].wrapping_sub(b'a')
        } else {
            3
        }
    }
    const GRANTS: [&str; 4] = [
        "settings.credentials.set_secret",
        "settings.credentials.set_level",
        "settings.credentials.add",
        "settings.credentials.remove",
    ];
    #[derive(Default)]
    struct Log {
        writes: Cell<u8>,
        kind: Cell<u8>,
        id: Cell<u8>,
        level: Cell<u8>,
        actor: Cell<Option<u8>>,
        touched: Cell<u8>,
    }
    struct Recorder {
        log: Rc<Log>,
        levels: [u8; 2],
        duplicate: bool,
        manages: bool,
        added: Cell<Option<u8>>,
    }
    impl Recorder {
        fn write(&self, kind: u8, id: &str, level: u8) -> AdminResult {
            self.log.writes.set(self.log.writes.get() + 1);
            self.log.kind.set(kind);
            self.log.id.set(index(id));
            self.log.level.set(level);
            if kind == 2 {
                self.added.set(Some(level));
            }
            Ok(())
        }
    }
    impl CredentialAdmin for Recorder {
        fn set_actor(&mut self, subject: &Subject) {
            self.log.touched.set(self.log.touched.get() + 1);
            self.log.actor.set(Some(subject.level.0));
        }
        fn list(&self) -> Vec<CredentialEntry> {
            self.log.touched.set(self.log.touched.get() + 1);
            let second = if self.duplicate { b'a' } else { b'b' };
            let mut entries = vec![
                CredentialEntry {
                    id: EntryId(b'a'),
                    level: Level(self.levels[0]),
                },
                CredentialEntry {
                    id: EntryId(second),
                    level: Level(self.levels[1]),
                },
            ];
            if let Some(level) = self.added.get() {
                entries.push(CredentialEntry {
                    id: EntryId(b'c'),
                    level: Level(level),
                });
            }
            entries
        }
        fn set_secret(&mut self, id: &str, _: Credential) -> AdminResult {
            self.write(0, id, 0)
        }
        fn set_level(&mut self, id: &str, level: Level) -> AdminResult {
            self.write(1, id, level.0)
        }
        fn add(&mut self, id: &str, level: Level, _: Credential) -> AdminResult {
            self.write(2, id, level.0)
        }
        fn remove(&mut self, id: &str) -> AdminResult {
            self.write(3, id, 0)
        }
    }
    impl Authenticator for Recorder {
        fn admin(&mut self) -> Option<&mut dyn CredentialAdmin> {
            self.log.touched.set(self.log.touched.get() + 1);
            if self.manages {
                Some(self)
            } else {
                None
            }
        }
    }

    fn small() -> u8 {
        let value: u8 = kani::any();
        kani::assume(value < 3);
        value
    }

    // At most three listed entries: every slice walk ends within four steps. Kani checks the bound.
    #[kani::proof]
    #[kani::unwind(5)]
    fn write_requires_live_authority_and_bound_operands() {
        use self::credential_kernel::{AdminSession, CredentialBatch};
        use self::operation_admission::{Admitted, OperationAdmission};
        let kind: u8 = kani::any();
        kani::assume(kind < 4);
        let which = small();
        let (actor, level, first, second) = (small(), small(), small(), small());
        let quarantined: bool = kani::any();
        let token_mode: bool = kani::any();
        let custom: bool = kani::any();
        let answer: bool = kani::any();
        let open: bool = kani::any();
        let screen: bool = kani::any();
        let before: bool = kani::any();
        let after: bool = kani::any();
        let released: bool = kani::any();
        let retained: bool = kani::any();
        let valid: bool = kani::any();
        let still: bool = kani::any();
        let installed: bool = kani::any();
        let manages: bool = kani::any();
        let duplicate: bool = kani::any();
        let now: u8 = kani::any();
        let other = small();
        kani::assume(other != actor);
        let grant = GRANTS[kind as usize];
        let log = Rc::new(Log::default());
        let mut access = Access {
            quarantined,
            token_sessions: token_mode,
            token_policy: custom,
            open,
            screen,
            token: Some(SessionToken {
                before,
                after,
                grant,
                now,
                reads: Cell::new(0),
            }),
            token_now: now,
            since: now.wrapping_add(1),
            initial: Subject {
                level: Level(other),
            },
            policy: Box::new(Policy {
                answer,
                grant,
                actor,
            }),
            session: Session {
                subject: Subject {
                    level: Level(actor),
                },
            },
            authenticator: if installed {
                Some(Box::new(Recorder {
                    log: Rc::clone(&log),
                    levels: [first, second],
                    duplicate,
                    manages,
                    added: Cell::new(None),
                }))
            } else {
                None
            },
        };
        let request = released.then(|| Admitted {
            payload: CredentialBatch::new(Vec::new()),
            admission: retained.then_some(OperationAdmission {
                first: valid,
                later: still,
                now,
                checks: Cell::new(0),
            }),
        });
        let id = IDS[which as usize];
        let outcome = match AdminSession::open(&mut access, request, &Gate("screen")) {
            Err(_) => None,
            Ok((mut session, _)) => Some(match kind {
                0 => session.set_secret(id, Secret),
                1 => session.set_level(id, Level(level)),
                2 => session.add(id, Level(level), Secret),
                _ => session.remove(id),
            }),
        };

        let current = if retained { valid } else { !token_mode };
        let admitted = released && screen && current && installed && manages;
        let permitted = !quarantined
            && (!token_mode || (before && after && (!custom || answer) && retained && still));
        let ceiling = !token_mode && !open;
        // Every listed entry with this id, and whether there is one.
        let (present, within) = match (which, duplicate) {
            (0, false) => (true, first <= actor),
            (0, true) => (true, first <= actor && second <= actor),
            (1, false) => (true, second <= actor),
            _ => (false, true),
        };
        let in_scope = !ceiling || (present && within);
        let fits = !ceiling || level <= actor;
        let free = !ceiling || within;
        let expected = admitted
            && permitted
            && match kind {
                0 | 3 => in_scope,
                1 => in_scope && fits,
                _ => fits && free,
            };
        assert!(
            log.writes.get() == u8::from(expected),
            "credential write disagrees with live authority"
        );
        assert!(
            outcome.is_some() == admitted,
            "credential session opened without admission"
        );
        assert!(
            (released && screen && current) || log.touched.get() == 0,
            "administrator reached without admission"
        );
        if expected {
            assert!(
                log.kind.get() == kind
                    && log.id.get() == which
                    && (kind == 0 || kind == 3 || log.level.get() == level),
                "credential write used different operands"
            );
        }
        if admitted {
            assert!(
                log.actor.get() == Some(actor),
                "administrator was given a different actor"
            );
        }
    }

    /// One call of a batch is in scope for the next: the list is read again after a change.
    #[kani::proof]
    #[kani::unwind(5)]
    fn a_change_is_listed_before_the_next_decision() {
        use self::credential_kernel::{AdminSession, CredentialBatch};
        use self::operation_admission::Admitted;
        let log = Rc::new(Log::default());
        let mut access = Access {
            quarantined: false,
            token_sessions: false,
            token_policy: false,
            open: false,
            screen: true,
            token: None,
            token_now: 0,
            since: 1,
            initial: Subject { level: Level(0) },
            policy: Box::new(Policy {
                answer: false,
                grant: GRANTS[0],
                actor: 1,
            }),
            session: Session {
                subject: Subject { level: Level(1) },
            },
            authenticator: Some(Box::new(Recorder {
                log: Rc::clone(&log),
                levels: [1, 2],
                duplicate: false,
                manages: true,
                added: Cell::new(None),
            })),
        };
        let request = Some(Admitted {
            payload: CredentialBatch::new(Vec::new()),
            admission: None,
        });
        let Ok((mut session, _)) = AdminSession::open(&mut access, request, &Gate("screen"))
        else {
            panic!("an admitted legacy batch did not open");
        };
        let refused = session.set_secret(IDS[2], Secret).is_err();
        let added = session.add(IDS[2], Level(1), Secret).is_ok();
        let changed = session.set_secret(IDS[2], Secret).is_ok();
        assert!(
            refused && added && changed && log.writes.get() == 2,
            "a batch did not see its own change"
        );
    }
}
