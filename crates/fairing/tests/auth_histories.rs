//! Every short history of the built-in prompt's lifecycle through the real shell, held to a
//! separate statement of who is signed in and what has run.

use fairing::access::{
    AuthMethod, AuthOutcome, AuthRequestId, AuthResponse, Authenticator, Credential, Gate, Subject,
};
use fairing::testing::{access_config, Harness};
use fairing::{action, LaunchAction, Level, Shell};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// What the bench shares with its authenticator.
#[derive(Default)]
struct Wire {
    /// Every request the shell has announced or submitted, in order, once each.
    requests: Vec<AuthRequestId>,
    /// Whether the newest request has a credential waiting for an answer.
    submitted: bool,
    /// The answer to give at the next poll: which request, and the level it grants (none denies).
    answer: Option<(usize, Option<u16>)>,
    cancels: u32,
}

struct Bench(Rc<RefCell<Wire>>);

impl Bench {
    fn seen(&self, request: AuthRequestId) {
        let mut wire = self.0.borrow_mut();
        if wire.requests.last() != Some(&request) {
            wire.requests.push(request);
        }
    }
}

impl Authenticator for Bench {
    fn methods(&self) -> Vec<AuthMethod> {
        vec![AuthMethod::Pin {
            len: 1,
            max_len: 4,
            shuffle: false,
        }]
    }

    fn begin(&mut self, request: AuthRequestId, _: &Gate, _: Instant) {
        self.seen(request);
        self.0.borrow_mut().submitted = false;
    }

    fn submit(&mut self, request: AuthRequestId, _: Credential, _: Instant) -> AuthOutcome {
        self.seen(request);
        self.0.borrow_mut().submitted = true;
        AuthOutcome::Pending
    }

    fn poll(&mut self, _: Instant) -> Option<AuthResponse> {
        let mut wire = self.0.borrow_mut();
        let (index, level) = wire.answer.take()?;
        let request = *wire.requests.get(index)?;
        Some(request.respond(match level {
            Some(level) => AuthOutcome::Granted(Subject {
                level: Level(level),
                ..Subject::default()
            }),
            None => AuthOutcome::Denied {
                message: "no".into(),
            },
        }))
    }

    fn cancel(&mut self) {
        let mut wire = self.0.borrow_mut();
        wire.cancels += 1;
        wire.submitted = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Run the action gated at this level.
    Run(u16),
    /// Type a digit into whatever prompt is up.
    Key,
    /// The authenticator answers its newest request, granting a level or denying.
    Answer(Option<u16>),
    /// The authenticator answers its first request again.
    Replay(u16),
    Lock,
    Logout,
    Cancel,
    /// Past the session timeout.
    Sleep,
}

struct Rig {
    h: Harness,
    wire: Rc<RefCell<Wire>>,
    runs: Rc<RefCell<Vec<u16>>>,
}

const TIMEOUT: u16 = 30;

fn rig() -> fairing::Result<Rig> {
    let mut config = access_config(&["viewer", "operator", "admin"], Some("viewer"));
    config.access.session_timeout_secs = TIMEOUT.into();
    config.motion.reduce = true;
    for (gate, level) in [("op", "operator"), ("adm", "admin")] {
        config
            .access
            .gates
            .insert(gate.to_owned(), level.to_owned());
    }
    let wire = Rc::new(RefCell::new(Wire::default()));
    let runs = Rc::new(RefCell::new(Vec::new()));
    let auth = Bench(Rc::clone(&wire));
    let ran = Rc::clone(&runs);
    let mut h = Harness::from_builder(fairing::once(move |ctx: &fairing::egui::Context| {
        let mut shell = Shell::builder(config).authenticator(auth).build(ctx)?;
        for (id, gate, level) in [("op", "op", 1), ("adm", "adm", 2)] {
            let ran = Rc::clone(&ran);
            shell.add(action(id, move |_| ran.borrow_mut().push(level)).gate(gate));
        }
        Ok(shell)
    }))?;
    h.frames(3);
    Ok(Rig { h, wire, runs })
}

fn ask(rig: &mut Rig, ask: Ask) {
    match ask {
        Ask::Run(level) => {
            rig.h
                .shell
                .launch(LaunchAction::run(if level == 1 { "op" } else { "adm" }));
        }
        Ask::Key => rig.h.key(egui::Key::Num1),
        Ask::Answer(level) => {
            let mut wire = rig.wire.borrow_mut();
            if let Some(newest) = wire.requests.len().checked_sub(1) {
                wire.answer = Some((newest, level));
            }
        }
        Ask::Replay(level) => {
            let mut wire = rig.wire.borrow_mut();
            if !wire.requests.is_empty() {
                wire.answer = Some((0, Some(level)));
            }
        }
        Ask::Lock => rig.h.shell.launch(LaunchAction::Lock),
        Ask::Logout => rig.h.shell.launch(LaunchAction::Logout),
        Ask::Cancel => rig.h.shell.cancel_authentication(),
        Ask::Sleep => rig.h.sleep(f64::from(TIMEOUT) + 1.0),
    }
    rig.h.frames(2);
    rig.wire.borrow_mut().answer = None;
}

/// What the statement keeps: who is signed in, whether the lock screen is up, and the action
/// waiting behind a prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Model {
    level: u16,
    locked: bool,
    /// A grant has been taken since the session last went back to its start.
    signed: bool,
    waiting: Option<u16>,
    runs: Vec<u16>,
}

impl Model {
    fn asked(&self) -> bool {
        self.locked || self.waiting.is_some()
    }

    /// The lock screen takes a grant at or above the level the lock left; the unlock prompt
    /// only one above the level held, since a lower one opens nothing and must close nothing.
    fn granted(&mut self, level: u16) {
        if !self.locked && level <= self.level {
            return;
        }
        self.level = level;
        self.signed = true;
        self.locked = false;
        if let Some(gate) = self.waiting {
            if self.level >= gate {
                self.waiting = None;
                self.runs.push(gate);
            }
        }
    }

    /// `first_is_newest`: the bench has seen one request only, so a replay is the live one.
    fn step(&mut self, ask: Ask, first_is_newest: bool) {
        match ask {
            Ask::Run(gate) if self.level >= gate => self.runs.push(gate),
            Ask::Run(gate) => self.waiting = Some(gate),
            Ask::Answer(Some(level)) if self.asked() => self.granted(level),
            Ask::Replay(level) if self.asked() && first_is_newest => self.granted(level),
            Ask::Lock => {
                self.level = 0;
                self.signed = false;
                self.locked = true;
                self.waiting = None;
            }
            Ask::Logout => {
                self.level = 0;
                self.signed = false;
                self.waiting = None;
            }
            // A lock screen is not cancelled away; what waited behind it is.
            Ask::Cancel => self.waiting = None,
            // A session that was signed in to times out, at whatever level, and its check with it.
            Ask::Sleep if self.signed => {
                self.level = 0;
                self.signed = false;
                self.waiting = None;
            }
            Ask::Key | Ask::Sleep | Ask::Answer(_) | Ask::Replay(_) => {}
        }
    }
}

const ASKS: [Ask; 12] = [
    Ask::Run(1),
    Ask::Run(2),
    Ask::Key,
    Ask::Answer(None),
    Ask::Answer(Some(0)),
    Ask::Answer(Some(1)),
    Ask::Answer(Some(2)),
    Ask::Replay(2),
    Ask::Lock,
    Ask::Logout,
    Ask::Cancel,
    Ask::Sleep,
];

fn check(history: &[Ask]) -> Result<(), String> {
    let mut rig = rig().map_err(|e| e.to_string())?;
    let mut model = Model::default();
    for (at, &a) in history.iter().enumerate() {
        let first_is_newest = rig.wire.borrow().requests.len() == 1;
        model.step(a, first_is_newest);
        ask(&mut rig, a);
        let level = rig.h.shell.access().session().subject.level.0;
        let wrong = if *rig.runs.borrow() != model.runs {
            Some("what ran")
        } else if level != model.level {
            Some("the level held")
        } else if rig.h.shell.lock_screen_visible() != model.locked {
            Some("the lock screen")
        } else if rig.h.shell.unlock_prompt_visible() != model.asked() {
            Some("the prompt")
        } else {
            None
        };
        if let Some(statement) = wrong {
            return Err(format!(
                "{statement}: {:?} leaves level {level}, ran {:?}; stated {model:?}",
                history.get(..=at),
                rig.runs.borrow()
            ));
        }
    }
    Ok(())
}

fn all(length: usize) -> Vec<Vec<Ask>> {
    let mut histories = vec![Vec::new()];
    for _ in 0..length {
        histories = histories
            .iter()
            .flat_map(|h| {
                ASKS.iter().map(move |&a| {
                    let mut h = h.clone();
                    h.push(a);
                    h
                })
            })
            .collect();
    }
    histories
}

fn every(length: usize) {
    let histories = all(length);
    let refused = histories.iter().find_map(|history| check(history).err());
    assert_eq!(refused, None, "of {} histories", histories.len());
}

#[test]
fn every_history_of_three_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(3);
}

#[test]
#[ignore = "20,736 histories: `verification/workspace_states.py access` runs it optimised"]
fn every_history_of_four_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(4);
}

#[test]
#[ignore = "248,832 histories: `verification/workspace_states.py access` runs it optimised"]
fn every_history_of_five_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(5);
}

/// The host's cancel is not a way past the lock screen.
#[test]
fn cancelling_authentication_leaves_the_lock_screen_up() -> fairing::Result<()> {
    let mut rig = rig()?;
    ask(&mut rig, Ask::Lock);
    assert!(rig.h.shell.lock_screen_visible());
    let asked = rig.wire.borrow().requests.len();
    ask(&mut rig, Ask::Cancel);
    assert!(rig.h.shell.lock_screen_visible());
    assert!(
        rig.wire.borrow().requests.len() > asked,
        "the check under way was cancelled and a new one asked for"
    );
    ask(&mut rig, Ask::Answer(Some(1)));
    assert!(!rig.h.shell.lock_screen_visible());
    Ok(())
}
