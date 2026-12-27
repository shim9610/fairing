//! Every step from every consistent state, on the production code.
//!
//! [`every_state`] writes out each way up to four tasks can stand, whatever has happened before:
//! how deep they are, which are on show and in which pane, what is moving, and what each screen
//! was last told. The production `Workspace` is put in that state and asked for one thing. What
//! comes of it must be consistent again and, within the bounds, one of the states written out.
//! So what is checked of a step holds after a history of any length that stays within them.

use super::super::swap::Swap;
use super::super::{Lift, Overview, QuickOrder, Switch};
use super::*;
use crate::motion::Spring;
use crate::screen::cx::fixture::Fixture;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

/// The most screens in tasks at once, the most tasks and the deepest task.
const ALIVE: usize = 6;
const TASKS: usize = 4;
const DEEP: usize = 3;
/// Up to how many screens every set of them is given the name asked for, not one at a time.
const FULL: usize = 4;
/// The states are asked in turns, one in this many at a time.
const SPREAD: usize = 1009;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Going {
    Still,
    Opening,
    /// On the way home, a task ending with it or not.
    Closing(bool),
}

/// The task something is about: none, one that has ended since, or one in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Named {
    Nothing,
    Ended,
    Task(usize),
}

impl Named {
    fn of(ws: &Workspace, name: Option<InstanceId>) -> Self {
        name.map_or(Self::Nothing, |name| {
            ws.task_by_key(name).map_or(Self::Ended, Self::Task)
        })
    }

    fn key(self, ws: &Workspace) -> Option<InstanceId> {
        match self {
            Self::Nothing => None,
            Self::Ended => Some(InstanceId(999)),
            Self::Task(at) => ws.tasks.get(at).map(Task::key),
        }
    }

    /// Any of `tasks` but `not`, or one that has ended.
    fn any(tasks: usize, not: Option<usize>) -> Vec<Self> {
        let live = (0..tasks).filter(|at| Some(*at) != not).map(Self::Task);
        live.chain([Self::Ended]).collect()
    }
}

/// What moves over the task on show, with what was last heard by the screen under the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slides {
    Nothing,
    Push,
    Pop,
    Swipe(Option<bool>),
    Clear(usize),
    Lift(bool),
    /// The task coming in, and how the slide was let go.
    Switch(Named, Option<bool>),
    /// How many screens go with a swap, and the task they leave.
    Swap(usize, Named),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Cards {
    returning: bool,
    /// The card on its way out.
    thrown: Named,
}

/// One state: enough to put a workspace in it, and all a later operation reads of it but the
/// screens' names and the order the tasks were last used in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Stance {
    depths: [usize; TASKS],
    home: bool,
    going: Going,
    panes: [Option<usize>; 2],
    split: Option<Phase>,
    /// A task goes out with the pane that leaves.
    ends: bool,
    focus: usize,
    slides: Slides,
    cards: Option<Cards>,
    covered: bool,
    /// What the top of each pane last heard, and the screen under the focused one.
    told: [Option<Lifecycle>; 2],
    under: Option<Lifecycle>,
}

const HEARD: [Lifecycle; 4] = [
    Lifecycle::Created,
    Lifecycle::Resumed,
    Lifecycle::Paused,
    Lifecycle::Stopped,
];

impl std::hash::Hash for Lifecycle {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        HEARD.iter().position(|heard| heard == self).hash(state);
    }
}
impl Eq for Lifecycle {}
impl std::hash::Hash for Phase {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Phase::Entering(pane) => (0, *pane),
            Phase::Split => (1, 0),
            Phase::Leaving(pane) => (2, *pane),
        }
        .hash(state);
    }
}

fn screen(id: u64, name: &str, heard: Lifecycle) -> Instance {
    let mut instance = Instance::new(InstanceId(id), &decl(name), InstanceScreen::owned(Blank));
    instance.queue(heard);
    fork_instance(&instance)
}

/// The name of the screen `depth` up task `task`; past the last task, of what is on its way out.
type Names<'a> = &'a dyn Fn(usize, usize) -> &'static str;

impl Stance {
    fn live(&self) -> usize {
        self.depths.iter().filter(|depth| **depth > 0).count()
    }

    fn active(&self) -> Option<usize> {
        self.panes.get(self.focus).copied().flatten()
    }

    /// Whether a motion still has to tell the top of pane `pane` where it stands.
    fn moves(&self, pane: usize) -> bool {
        self.going != Going::Still
            || matches!(self.slides, Slides::Lift(_))
            || (pane == self.focus && !matches!(self.slides, Slides::Nothing | Slides::Swap(..)))
            || matches!(self.split, Some(Phase::Entering(p) | Phase::Leaving(p)) if p == pane)
    }

    fn arrives(&self, pane: usize) -> bool {
        self.going == Going::Opening
            || (self.slides == Slides::Push && pane == self.focus)
            || self.split == Some(Phase::Entering(pane))
    }

    /// The production workspace in this state.
    #[allow(clippy::too_many_lines)] // One part of the state after another.
    fn stand(&self, tokens: &MotionTokens, names: Names<'_>) -> Workspace {
        let calm = MotionTokens {
            reduce: true,
            ..MotionTokens::default()
        };
        let moving = MotionTokens::default();
        let mut ws = Workspace::new();
        ws.set_motion(tokens);
        ws.seed_content(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 600.0),
        ));
        let mut next = 0;
        let mut one = |name: &str, heard| {
            next += 1;
            screen(next, name, heard)
        };
        for (task, depth) in self.depths.iter().copied().enumerate() {
            let pane = self.panes.iter().position(|shown| *shown == Some(task));
            let screens = (0..depth).map(|at| {
                let heard = match pane {
                    Some(pane) if at + 1 == depth => self.told.get(pane).copied().flatten(),
                    Some(pane) if at + 2 == depth && pane == self.focus => self.under,
                    _ => None,
                };
                one(names(task, at), heard.unwrap_or(Lifecycle::Stopped))
            });
            ws.tasks
                .extend(screens.map(Task::new).reduce(|mut task, mut top| {
                    while let Some(screen) = top.pop() {
                        task.push(screen);
                    }
                    task
                }));
        }
        let from = self.active().map_or(Named::Ended, Named::Task).key(&ws);
        ws.view = if self.home {
            WorkspaceView::Home
        } else {
            WorkspaceView::Tasks
        };
        ws.focus = self.focus;
        ws.covered = self.covered;
        ws.overview = self.cards.map(|cards| {
            let mode = OverviewMode::Recents { beside: true };
            let mut overview = Overview::open(from, mode, self.home, &calm);
            if cards.returning {
                overview.go_back(&moving);
            }
            if let Some(key) = cards.thrown.key(&ws) {
                overview.throw(key);
            }
            overview
        });
        if let Some(phase) = self.split {
            let mut split = match phase {
                Phase::Entering(pane) => Split::enter(pane, 0.5, &moving),
                _ => Split::enter(1, 0.5, &calm),
            };
            if let Phase::Leaving(pane) = phase {
                split.leave(pane, &moving);
            }
            ws.split = Some(split);
            let second = super::super::PaneId(1);
            ws.panes.push(super::super::Pane {
                id: second,
                task: None,
            });
        }
        for (pane, task) in ws.panes.iter_mut().zip(self.panes) {
            pane.task = task;
        }
        match self.going {
            Going::Still => {}
            Going::Opening => ws.home.open(None, moving.home_open),
            Going::Closing(_) => ws.home.close(None, moving.home_close),
        }
        if self.going == Going::Closing(true) {
            ws.closing_task = Some(Task::new(one(names(TASKS, 0), Lifecycle::Paused)));
        }
        if self.ends {
            ws.leaving_task = Some(Task::new(one(names(TASKS, 0), Lifecycle::Paused)));
        }
        let mut out = || one(names(TASKS, 0), Lifecycle::Paused);
        match self.slides {
            Slides::Nothing => {}
            Slides::Push => ws.stack.push(moving.push),
            Slides::Pop => ws.stack.pop_from(out(), moving.pop, 0.0),
            Slides::Swipe(let_go) => {
                ws.stack.begin_back();
                ws.stack.drag_back(0.5, 0.0);
                if let Some(through) = let_go {
                    let out = through.then(out);
                    let spring = Spring::default();
                    ws.stack.release_back(through, out, spring, false, 1000.0);
                }
            }
            Slides::Clear(gone) => {
                ws.clearing = (0..gone).map(|_| out()).collect();
                ws.clear_fade.snap(0.0);
                ws.clear_fade.to(1.0, moving.clear_top);
            }
            Slides::Lift(let_go) => {
                let mut lift = Lift::new(egui::Pos2::ZERO, 100.0);
                lift.drag(egui::vec2(0.0, -50.0), 0.0);
                if let_go {
                    lift.release(moving.spring, false);
                }
                ws.lift = Some(lift);
            }
            Slides::Switch(coming, let_go) => {
                let mut switch = Switch::new(
                    from.unwrap_or(InstanceId(999)),
                    coming.key(&ws),
                    None,
                    100.0,
                );
                switch.drag(50.0, 0.0);
                if let Some(through) = let_go {
                    switch.release(through, moving.spring, false);
                }
                ws.switch = Some(switch);
                ws.quick = Some(QuickOrder::new(ws.tasks_by_recency()));
            }
            Slides::Swap(popped, left) => {
                let mut fade = Animated::new(0.0);
                fade.to(1.0, moving.rail.swap_in);
                ws.swap = Some(Swap {
                    leaving: left.key(&ws),
                    popped: (0..popped).map(|_| out()).collect(),
                    out: fade,
                    inn: fade,
                    dir: 1.0,
                });
            }
        }
        ws.next_id = 100;
        ws
    }

    /// The state `ws` is in; `None` past the bounds.
    fn of(ws: &Workspace) -> Option<Self> {
        let mut depths = [0; TASKS];
        for (at, task) in ws.tasks.iter().enumerate() {
            *depths.get_mut(at)? = task.len();
        }
        if depths.iter().any(|depth| *depth > DEEP) || depths.iter().sum::<usize>() > ALIVE {
            return None;
        }
        let place = |name| Named::of(ws, name);
        let pane = |at: usize| ws.panes.get(at).and_then(|pane| pane.task);
        let task = |at: usize| pane(at).and_then(|i| ws.tasks.get(i));
        let top = |at: usize| task(at).and_then(Task::top).map(Instance::visibility);
        let under = task(ws.focus).filter(|task| task.len() > 1);
        let slides = match &ws.stack {
            StackTransition::Pushing { .. } => Slides::Push,
            StackTransition::Popping { .. } => Slides::Pop,
            StackTransition::DraggingBack { confirmed, .. } => Slides::Swipe(*confirmed),
            StackTransition::Idle => match (&ws.lift, &ws.switch, &ws.swap) {
                (Some(lift), ..) => Slides::Lift(lift.is_released()),
                (_, Some(s), _) => Slides::Switch(place(s.incoming()), s.confirmed()),
                (.., Some(swap)) => Slides::Swap(swap.popped.len(), place(swap.leaving)),
                _ if ws.is_clearing() => Slides::Clear(ws.clearing.len()),
                _ => Slides::Nothing,
            },
        };
        Some(Self {
            depths,
            home: ws.is_home(),
            going: match ws.home {
                HomeTransition::Idle => Going::Still,
                HomeTransition::Opening { .. } => Going::Opening,
                HomeTransition::Closing { .. } => Going::Closing(ws.closing_task.is_some()),
            },
            panes: [pane(0), pane(1)],
            split: ws.split.as_ref().map(Split::phase),
            ends: ws.leaving_task.is_some(),
            focus: ws.focus,
            slides,
            cards: ws.overview.as_ref().map(|cards| Cards {
                returning: cards.is_returning(),
                thrown: place(cards.thrown()),
            }),
            covered: ws.covered,
            told: [top(0), top(1)],
            under: under
                .and_then(|task| task.iter().nth(task.len() - 2))
                .map(Instance::visibility),
        })
    }
}

/// What more holds of every state than [`well_formed`]: what may move at once, and what each
/// screen has heard of where it stands.
fn consistent(ws: &Workspace) -> Result<(), &'static str> {
    let ensure = |ok: bool, what| if ok { Ok(()) } else { Err(what) };
    well_formed(ws)?;
    let phase = ws.split.as_ref().map(Split::phase);
    let sliding = ws.stack.is_active() || ws.is_clearing();
    let carried = ws.lift.is_some() || ws.switch.is_some();
    let resting = matches!(phase, None | Some(Phase::Split));
    let stack = ws.active_task().map_or(0, Task::len);
    ensure(
        !ws.home.is_active() || (!sliding && !carried && resting),
        "nothing else moves on the way home or from it",
    )?;
    ensure(
        !ws.is_home() || (!sliding && !carried),
        "nothing slides over the desktop",
    )?;
    ensure(
        !ws.is_home() || !matches!(ws.home, HomeTransition::Opening { .. }),
        "home opens over a task",
    )?;
    ensure(
        !(ws.stack.is_active() && ws.is_clearing()) && !(carried && (sliding || !resting)),
        "one motion at a time over a task",
    )?;
    ensure(
        !ws.is_overview_open()
            || (!carried
                && ws.swap.is_none()
                && !ws.is_clearing()
                && matches!(
                    ws.stack,
                    StackTransition::Idle | StackTransition::Popping { .. }
                )
                && (!ws.home.is_active() || ws.closing_task.is_some())
                && (resting
                    || (matches!(phase, Some(Phase::Leaving(_))) && ws.leaving_task.is_some()))),
        "only a screen that ends moves under the cards",
    )?;
    ensure(
        ws.swap.is_none() || (!ws.is_split() && !sliding && !carried && !ws.home.is_active()),
        "a swap has the whole content",
    )?;
    ensure(
        ws.switch
            .is_none_or(|slide| slide.incoming() != Some(slide.from)),
        "another task slides in",
    )?;
    ensure(
        ws.swap.as_ref().is_none_or(|swap| {
            swap.leaving.is_none() || swap.leaving != ws.active_task().map(Task::key)
        }),
        "a swap leaves another task",
    )?;
    ensure(
        match &ws.stack {
            StackTransition::Pushing { .. } => stack > 1,
            StackTransition::DraggingBack { confirmed, .. } => {
                *confirmed == Some(true) || stack > 1
            }
            _ => true,
        },
        "there is a screen under the one that slides",
    )?;
    let on_show = if ws.covered || ws.is_overview_open() {
        Lifecycle::Paused
    } else {
        Lifecycle::Resumed
    };
    for (at, task) in ws.tasks.iter().enumerate() {
        let pane = ws.panes.iter().position(|pane| pane.task == Some(at));
        let focused = pane == Some(ws.focus);
        let moving = ws.home.is_active()
            || ws.lift.is_some()
            || (focused && (sliding || ws.switch.is_some()))
            || matches!(phase, Some(Phase::Entering(p) | Phase::Leaving(p)) if Some(p) == pane);
        for (depth, instance) in task.iter().enumerate() {
            let heard = instance.visibility();
            let fits = if pane.is_none() {
                heard == Lifecycle::Stopped
            } else if depth + 1 < task.len() {
                heard == Lifecycle::Stopped
                    || (focused && sliding && depth + 2 == task.len() && heard == Lifecycle::Paused)
            } else {
                heard != Lifecycle::Destroyed && (moving || heard == on_show)
            };
            ensure(fits, "each screen has heard where it stands")?;
        }
    }
    Ok(())
}

/// Every consistent state within the bounds.
fn every_state() -> Vec<Stance> {
    let mut depths = vec![[0; TASKS]];
    for at in 0..TASKS {
        depths = depths
            .into_iter()
            .flat_map(|before: [usize; TASKS]| {
                (0..=DEEP).filter_map(move |deep| {
                    let mut now = before;
                    *now.get_mut(at)? = deep;
                    let gap = at > 0 && deep > 0 && now.get(at - 1) == Some(&0);
                    (!gap && now.iter().sum::<usize>() <= ALIVE).then_some(now)
                })
            })
            .collect();
    }
    let mut states = Vec::new();
    for depths in depths {
        frames(depths, &mut states);
    }
    states
}

/// The states over tasks of `depths`.
#[allow(clippy::too_many_lines)] // One kind of motion after another.
fn frames(depths: [usize; TASKS], states: &mut Vec<Stance>) {
    let still = Stance {
        depths,
        home: true,
        going: Going::Still,
        panes: [None; 2],
        split: None,
        ends: false,
        focus: 0,
        slides: Slides::Nothing,
        cards: None,
        covered: false,
        told: [None; 2],
        under: None,
    };
    let tasks = still.live();
    let shown = || (0..tasks).map(Some);
    let mut frames = vec![still];
    for closing in [Going::Closing(true), Going::Closing(false)] {
        frames.push(Stance {
            going: closing,
            ..still
        });
    }
    for first in shown().chain([None]) {
        for second in shown().chain([None]) {
            for focus in 0..2 {
                for going in [Going::Still, Going::Opening, Going::Closing(false)] {
                    let phases = [
                        None,
                        Some(Phase::Entering(1)),
                        Some(Phase::Split),
                        Some(Phase::Leaving(0)),
                        Some(Phase::Leaving(1)),
                    ];
                    frames.extend(phases.map(|split| Stance {
                        home: going == Going::Closing(false),
                        going,
                        panes: [first, second],
                        split,
                        ends: matches!(split, Some(Phase::Leaving(_)))
                            && (first.is_none() || second.is_none()),
                        focus,
                        ..still
                    }));
                }
            }
        }
    }
    frames.retain(|frame| {
        let [first, second] = frame.panes;
        let whole = first.is_some() && second.is_some();
        let halves = match frame.split {
            None => second.is_none() && frame.focus == 0,
            Some(Phase::Leaving(pane)) => {
                pane != frame.focus && frame.active().is_some() && frame.going == Going::Still
            }
            Some(Phase::Entering(_)) => whole && frame.going == Going::Still,
            Some(Phase::Split) => whole,
        };
        let desktop = frame.home && frame.going != Going::Closing(false);
        halves && (desktop || frame.active().is_some()) && (first.is_none() || first != second)
    });
    for frame in frames {
        let mut slides = vec![Slides::Nothing];
        if !frame.home && frame.going == Going::Still {
            slides.extend([
                Slides::Push,
                Slides::Pop,
                Slides::Swipe(None),
                Slides::Swipe(Some(false)),
                Slides::Swipe(Some(true)),
                Slides::Clear(1),
                Slides::Clear(2),
                Slides::Lift(false),
                Slides::Lift(true),
            ]);
            for other in Named::any(tasks, frame.active()) {
                slides.extend((0..DEEP).map(|gone| Slides::Swap(gone, other)));
                slides.extend([None, Some(false), Some(true)].map(|to| Slides::Switch(other, to)));
            }
            slides.push(Slides::Switch(Named::Nothing, None));
            slides.push(Slides::Switch(Named::Nothing, Some(false)));
        }
        let mut cards = vec![None];
        for returning in [false, true] {
            for thrown in Named::any(tasks, None).into_iter().chain([Named::Nothing]) {
                cards.push(Some(Cards { returning, thrown }));
            }
        }
        let ending = matches!(frame.split, Some(Phase::Leaving(_))) && frame.ends;
        let calm = matches!(frame.going, Going::Still | Going::Closing(true))
            && (ending || matches!(frame.split, None | Some(Phase::Split)));
        for slides in slides {
            let up = calm && matches!(slides, Slides::Nothing | Slides::Pop);
            for &cards in cards.iter().filter(|cards| up || cards.is_none()) {
                for covered in [false, true] {
                    hearings(
                        Stance {
                            slides,
                            cards,
                            covered,
                            ..frame
                        },
                        states,
                    );
                }
            }
        }
    }
}

/// `stance` with everything its screens may have heard, where it is consistent at all.
fn hearings(stance: Stance, states: &mut Vec<Stance>) {
    let depth = |pane: usize| {
        let task = stance.panes.get(pane).copied().flatten();
        task.and_then(|i| stance.depths.get(i)).copied()
    };
    let below = depth(stance.focus).is_some_and(|depth| depth > 1);
    let heard = |pane: usize| match depth(pane) {
        // Only a screen that has just come has heard nothing yet.
        Some(_) if stance.arrives(pane) => HEARD.map(Some).to_vec(),
        Some(_) if stance.moves(pane) => HEARD.iter().skip(1).copied().map(Some).collect(),
        Some(_) if stance.covered || stance.cards.is_some() => vec![Some(Lifecycle::Paused)],
        Some(_) => vec![Some(Lifecycle::Resumed)],
        None => vec![None],
    };
    let unders = match (below, stance.slides) {
        (true, Slides::Push) => vec![Some(Lifecycle::Paused), Some(Lifecycle::Stopped)],
        (true, _) => vec![Some(Lifecycle::Stopped)],
        _ => vec![None],
    };
    let mut fits = None;
    for first in heard(0) {
        for &second in &heard(1) {
            for &under in &unders {
                let told = Stance {
                    told: [first, second],
                    under,
                    ..stance
                };
                // What was heard is allowed as it is chosen: the rest decides, once for all.
                if *fits.get_or_insert_with(|| {
                    consistent(&told.stand(&MotionTokens::default(), &|_, _| "b")).is_ok()
                }) {
                    states.push(told);
                }
            }
        }
    }
}

/// One state to ask everything of, in the light of all of them.
struct Ask<'a> {
    state: &'a Stance,
    states: &'a HashSet<Stance>,
    tokens: MotionTokens,
}

impl Ask<'_> {
    /// Everything the shell can ask of this state: how many steps, or the first that goes wrong.
    fn all(&self, fixture: &mut Fixture) -> Result<usize, String> {
        let mut steps = 0;
        let screens: usize = self.state.depths.iter().sum();
        let none = self.stand(0, "b");
        if consistent(&none).is_err() || Stance::of(&none) != Some(*self.state) {
            return Err(format!(
                "a workspace stands as it was put: {:?}",
                self.state
            ));
        }
        if !self.stays(fixture) {
            let state = self.state;
            return Err(format!(
                "what moves nothing leaves the state alone: {state:?}"
            ));
        }
        // `ws`, with the screens of `cast` called `name`, asked for each of `ops`.
        let mut each = |ws: &Workspace, cast: usize, name: &str, ops: &[Op]| {
            steps += ops.len();
            ops.iter().try_for_each(|&op| {
                self.step(ws, op).map_err(|what| {
                    let reduce = self.tokens.reduce;
                    format!(
                        "{what}: {op:?}, {name} {cast:b}, reduce {reduce}, {:?}",
                        self.state
                    )
                })
            })
        };
        let mut ops = asked(&none);
        // What a name decides is asked below, of every screen that may have it.
        ops.retain(|op| {
            !matches!(
                op,
                Op::Launch(..) | Op::Another(_) | Op::OnItsOwn(..) | Op::Revoke(_) | Op::ShowBeside
            )
        });
        let split = none.is_split();
        ops.extend([Op::Together, Op::Draw(false), Op::Draw(true)]);
        if !split && !none.is_overview_open() {
            ops.extend((0..none.tasks.len()).map(Some).chain([None]).map(Op::Swap));
        }
        let opens = |id: &'static str| {
            [false, true].into_iter().flat_map(move |beside| {
                [Op::Launch(id, beside), Op::OnItsOwn(id, beside)]
                    .into_iter()
                    .take(1 + usize::from(split))
            })
        };
        ops.extend(
            opens("a")
                .chain(opens("n"))
                .chain([Op::Another("a"), Op::Another("n")]),
        );
        each(&none, 0, "b", &ops)?;
        // Any set of screens may lose its gate, with what is on its way out or without; one may be
        // the screen asked for.
        let all = screens + usize::from(in_transit(&none).next().is_some());
        for cast in 1_usize..1 << all {
            let ws = self.stand(cast, "a");
            let mut ops = vec![Op::Revoke("a")];
            if cast.is_power_of_two() || screens <= FULL {
                ops.extend(opens("a"));
            }
            each(&ws, cast, "a", &ops)?;
        }
        // A screen that is never split, or nothing but them.
        let alone = (0..screens).map(|at| 1 << at);
        for cast in alone
            .chain([(1_usize << screens) - 1])
            .filter(|cast| *cast > 0)
        {
            let ws = self.stand(cast, "n");
            let mut ops: Vec<Op> = opens("a").chain(opens("n")).collect();
            ops.push(Op::Draw(false));
            // Beside one never split a card stays where it is, and what ends may uncover one.
            let near =
                |op: &Op| matches!(op, Op::Pick(Picked::Beside(_)) | Op::Back | Op::Finish(_));
            ops.extend(asked(&ws).into_iter().filter(near));
            each(&ws, cast, "n", &ops)?;
        }
        Ok(steps)
    }

    fn stand(&self, cast: usize, name: &'static str) -> Workspace {
        let before = |task: usize| self.state.depths.iter().take(task).sum::<usize>();
        self.state.stand(&self.tokens, &|task, depth| {
            if cast >> (before(task) + depth) & 1 == 1 {
                name
            } else {
                "b"
            }
        })
    }

    /// Whether the calls that move nothing leave the state as it is, whatever it is.
    fn stays(&self, fixture: &mut Fixture) -> bool {
        let mut ws = self.stand(0, "b");
        let all = |ws: &Workspace| -> BTreeSet<u64> {
            in_transit(ws).map(|i| i.id().0).chain(live(ws)).collect()
        };
        let was = all(&ws);
        // First, as what a screen heard last is read from what it was told last.
        ws.flush_lifecycle(&mut fixture.parts(), &mut crate::screen::Registry::new());
        ws.queue_all(Lifecycle::AccessChanged);
        ws.set_overview_beside(false);
        ws.drag_gesture_back(0.4, 0.0);
        ws.content_resized(ws.last_content);
        ws.end_quick_switch();
        if let Some(screen) = crate::screen::screen("b", |_, _| {}).into_resident() {
            ws.adopt_resident("b", screen);
        }
        was == all(&ws) && Stance::of(&ws) == Some(*self.state)
    }

    /// `op` asked of `before`, and what came of it: `Err` says what is wrong.
    fn step(&self, before: &Workspace, op: Op) -> Result<(), &'static str> {
        let mut ws = fork(before);
        run(&mut ws, op);
        consistent(&ws)?;
        does_what_was_asked(before, op, &ws)?;
        told_where_it_stands(&at_rest(&ws))?;
        match Stance::of(&ws) {
            Some(after) if !self.states.contains(&after) => {
                Err("a step leads to one of the states")
            }
            _ => Ok(()),
        }
    }
}

/// The first state, and everything asked of one in `stride` of the states: the count of both, or
/// a step that goes wrong.
fn every_step(
    states: &Arc<[Stance]>,
    reduce: bool,
    stride: usize,
) -> Result<(usize, usize), String> {
    let all: Arc<HashSet<Stance>> = Arc::new(states.iter().copied().collect());
    let first = Stance::of(&Workspace::new());
    if !first.is_some_and(|first| all.contains(&first)) {
        return Err(format!("the first state is one of them: {first:?}"));
    }
    let tokens = MotionTokens {
        reduce,
        ..MotionTokens::default()
    };
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    // The first of them, whichever worker gets there first.
    let failed = Arc::new(AtomicUsize::new(usize::MAX));
    let work =
        move |worker: usize, states: &[Stance], all: &HashSet<Stance>, failed: &AtomicUsize| {
            let mut steps = 0;
            let mut fixture =
                Fixture::new().map_err(|error| (0, format!("a screen can be told: {error}")))?;
            // Widely spread first, so that a defect shows early; every one of them in the end.
            let turns = (0..SPREAD).flat_map(|turn| states.iter().skip(turn).step_by(SPREAD));
            for (at, state) in turns
                .step_by(stride)
                .enumerate()
                .skip(worker)
                .step_by(workers)
            {
                if failed.load(Ordering::Relaxed) < at {
                    break;
                }
                let ask = Ask {
                    state,
                    states: all,
                    tokens,
                };
                steps += ask.all(&mut fixture).map_err(|wrong| {
                    failed.fetch_min(at, Ordering::Relaxed);
                    (at, wrong)
                })?;
            }
            Ok(steps)
        };
    let (done, results) = mpsc::channel();
    for worker in 0..workers {
        let (states, all, failed) = (states.clone(), all.clone(), failed.clone());
        let done = done.clone();
        std::thread::spawn(move || done.send(work(worker, &states, &all, &failed)));
    }
    drop(done);
    // Ends once every worker has answered or gone.
    let results: Vec<Result<usize, (usize, String)>> = results.into_iter().collect();
    if results.len() < workers {
        return Err("a step ends: a worker panicked".to_owned());
    }
    let (steps, wrong): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    if let Some((_, wrong)) = wrong.into_iter().filter_map(Result::err).min() {
        return Err(wrong);
    }
    let steps = steps.into_iter().flatten().sum();
    Ok((states.len(), steps))
}

#[allow(clippy::print_stdout)] // The count is what the runner reports.
fn check(states: &Arc<[Stance]>, reduce: bool, stride: usize) {
    let done = every_step(states, reduce, stride);
    assert!(done.is_ok(), "{done:?}");
    println!("{done:?} states, steps, one in {stride}, reduce: {reduce}");
}

/// A sample of what the two below run whole.
#[test]
fn some_steps() {
    let states = every_state().into();
    check(&states, false, 9973);
    check(&states, true, 9973);
}

#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn every_step_from_every_state() {
    check(&every_state().into(), false, 1);
}

#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn every_step_from_every_state_reduced() {
    check(&every_state().into(), true, 1);
}
