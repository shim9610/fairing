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
    /// A credential is with the authenticator, handed over and neither answered nor called off.
    held: bool,
    /// The answer to give at the next poll: which request, and the level it grants (none denies).
    answer: Option<(usize, Option<u16>)>,
    /// How often the shell said it turned a grant down.
    refusals: u32,
    /// What a credential is answered with as it is handed over, where the bench answers at once.
    at_once: Answers,
}

fn outcome(level: Option<u16>) -> AuthOutcome {
    match level {
        Some(level) => AuthOutcome::Granted(Subject {
            level: Level(level),
            ..Subject::default()
        }),
        None => AuthOutcome::Denied {
            message: "no".into(),
        },
    }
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
        self.0.borrow_mut().held = false;
    }

    fn submit(&mut self, request: AuthRequestId, _: Credential, _: Instant) -> AuthOutcome {
        self.seen(request);
        let mut wire = self.0.borrow_mut();
        match wire.at_once {
            Answers::AtOnce(level) => outcome(level),
            Answers::Polled => {
                wire.held = true;
                AuthOutcome::Pending
            }
        }
    }

    fn refused(&mut self, _: Instant) -> Option<AuthOutcome> {
        self.0.borrow_mut().refusals += 1;
        None
    }

    fn poll(&mut self, _: Instant) -> Option<AuthResponse> {
        let mut wire = self.0.borrow_mut();
        let (index, level) = wire.answer.take()?;
        let request = *wire.requests.get(index)?;
        if index + 1 == wire.requests.len() {
            wire.held = false;
        }
        Some(request.respond(outcome(level)))
    }

    fn cancel(&mut self) {
        self.0.borrow_mut().held = false;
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
    /// A second short of the session timeout.
    Nap,
    /// Past the session timeout.
    Sleep,
}

struct Rig {
    h: Harness,
    wire: Rc<RefCell<Wire>>,
    runs: Rc<RefCell<Vec<u16>>>,
}

const TIMEOUT: u16 = 30;

/// When the bench answers a credential: asked later, or as it is handed over, with a level
/// or a refusal.
#[derive(Debug, Clone, Copy, Default)]
enum Answers {
    #[default]
    Polled,
    AtOnce(Option<u16>),
}

fn rig(at_once: Answers) -> fairing::Result<Rig> {
    let mut config = access_config(&["viewer", "operator", "admin"], Some("viewer"));
    config.access.session_timeout_secs = TIMEOUT.into();
    config.motion.reduce = true;
    for (gate, level) in [("op", "operator"), ("adm", "admin")] {
        config
            .access
            .gates
            .insert(gate.to_owned(), level.to_owned());
    }
    let wire = Rc::new(RefCell::new(Wire {
        at_once,
        ..Wire::default()
    }));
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
        Ask::Nap => rig.h.sleep(f64::from(TIMEOUT) - 1.0),
        Ask::Sleep => rig.h.sleep(f64::from(TIMEOUT) + 1.0),
    }
    rig.h.frames(2);
    rig.wire.borrow_mut().answer = None;
}

/// What the statement keeps: who is signed in, whether the lock screen is up, the action
/// waiting behind a prompt, how long nobody has been at the panel, and the grants turned down.
#[derive(Debug, Clone, Default, PartialEq)]
struct Model {
    level: u16,
    locked: bool,
    /// A grant has been taken since the session last went back to its start.
    signed: bool,
    waiting: Option<u16>,
    runs: Vec<u16>,
    /// Seconds since a key or a grant that was taken.
    idle: f64,
    /// Grants that were answered to a prompt and opened nothing.
    refused: u32,
}

impl Model {
    fn asked(&self) -> bool {
        self.locked || self.waiting.is_some()
    }

    /// The lock screen takes a grant at or above the level the lock left; the unlock prompt
    /// only one above the level held, since a lower one opens nothing and must close nothing.
    fn granted(&mut self, level: u16) {
        if !self.locked && level <= self.level {
            self.refused += 1;
            return;
        }
        self.idle = 0.0;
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
    /// `at_once`: what the bench answers a credential with as it is typed, if it does.
    fn step(&mut self, ask: Ask, first_is_newest: bool, at_once: Answers) {
        // Time passes before the ask is heard. A session that was signed in to ends, at whatever
        // level and its check with it, once the timeout has gone by with nobody at the panel.
        self.idle += match ask {
            Ask::Nap => f64::from(TIMEOUT) - 1.0,
            Ask::Sleep => f64::from(TIMEOUT) + 1.0,
            _ => 0.0,
        };
        if self.signed && self.idle >= f64::from(TIMEOUT) {
            self.level = 0;
            self.signed = false;
            self.waiting = None;
        }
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
            Ask::Key => {
                self.idle = 0.0;
                if let (true, Answers::AtOnce(Some(level))) = (self.asked(), at_once) {
                    self.granted(level);
                }
            }
            Ask::Nap | Ask::Sleep | Ask::Answer(_) | Ask::Replay(_) => {}
        }
    }
}

const ASKS: [Ask; 13] = [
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
    Ask::Nap,
    Ask::Sleep,
];

fn check(history: &[Ask], at_once: Answers) -> Result<(), String> {
    let mut rig = rig(at_once).map_err(|e| e.to_string())?;
    let mut model = Model::default();
    for (at, &a) in history.iter().enumerate() {
        let first_is_newest = rig.wire.borrow().requests.len() == 1;
        model.step(a, first_is_newest, at_once);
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
        } else if rig.wire.borrow().refusals != model.refused {
            Some("the grants turned down")
        } else if rig.wire.borrow().held && !model.asked() {
            Some("the credential in hand")
        } else {
            None
        };
        if let Some(statement) = wrong {
            return Err(format!(
                "{statement} after {a:?}: {:?} leaves level {level}, ran {:?}; stated {model:?}",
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

/// With an authenticator that answers when polled; then, where `at_once`, with one that answers a
/// credential as it is handed over, by a refusal and by each level above the start.
fn every(length: usize, at_once: bool) {
    let histories = all(length);
    let ways = [
        Answers::Polled,
        Answers::AtOnce(None),
        Answers::AtOnce(Some(1)),
        Answers::AtOnce(Some(2)),
    ];
    for at_once in ways.into_iter().take(if at_once { 4 } else { 1 }) {
        let refused = histories
            .iter()
            .find_map(|history| check(history, at_once).err());
        assert_eq!(
            refused,
            None,
            "of {} histories, answering {at_once:?} at once",
            histories.len()
        );
    }
}

#[test]
fn every_history_of_three_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(3, true);
}

#[test]
#[ignore = "28,561 histories, four ways: `verification/workspace_states.py access` runs it optimised"]
fn every_history_of_four_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(4, true);
}

#[test]
#[ignore = "371,293 histories: `verification/workspace_states.py access` runs it optimised"]
fn every_history_of_five_asks_leaves_the_session_and_the_prompt_as_stated() {
    every(5, false);
}

/// A key at the panel starts the wait for the timeout again. It takes five asks, one more than
/// the search the controls are put to.
#[test]
fn a_key_starts_the_wait_for_the_timeout_again() {
    let history = [
        Ask::Run(1),
        Ask::Answer(Some(1)),
        Ask::Nap,
        Ask::Key,
        Ask::Nap,
    ];
    assert_eq!(check(&history, Answers::Polled), Ok(()));
}

/// The host's cancel is not a way past the lock screen.
#[test]
fn cancelling_authentication_leaves_the_lock_screen_up() -> fairing::Result<()> {
    let mut rig = rig(Answers::Polled)?;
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
