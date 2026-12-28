//! Every state the workspace can reach with a few screens, on the production code.
//!
//! A breadth-first search runs the real `Workspace` from its first state through every operation
//! the shell can ask of it until no new state appears: at rest, with any set of motions under
//! way, and at the one sample a held drag has. A motion is not stopped between its start and
//! its end. What a frame's `dt` decides is left open: each running motion may end next, in any
//! order. A state is
//! told apart by everything a later operation reads, screen positions and timings aside.
//!
//! The bounds are [`SCREENS`] and how many instances may be alive at once; within them the search
//! is complete. The operations follow the shell's own order of calls (`shell/navigation.rs`, `shell/render.rs`).

use super::lifecycle::CloseRule;
use super::overview::Mode as OverviewMode;
use super::{
    HomeTransition, Instance, InstanceId, InstanceScreen, Lifecycle, Phase, Picked, Rect, Split,
    SplitSupport, StackTransition, Task, Workspace, WorkspaceView,
};
use crate::motion::{Animated, Easing, Tween};
use crate::screen::{screen_with, Cx, Screen, ScreenDecl};
use crate::theme::MotionTokens;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::time::Duration;

mod consistent;

/// The screens declared; the last is never split.
const SCREENS: [&str; 3] = ["a", "b", "n"];

/// The tick that ends a motion at its last step, and moves any other by nothing to speak of.
const LAST_STEP: f32 = 5e-6;

struct Blank;

impl Screen for Blank {
    fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut Cx<'_>) {}
}

fn decl(id: &str) -> ScreenDecl {
    let decl = screen_with(id, crate::once(|()| Blank));
    if id == "n" {
        decl.split(SplitSupport::No)
    } else {
        decl
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Home,
    Stack,
    Clear,
    Split,
    Overview,
    Lift,
    Switch,
    Swap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// This motion ends on the next tick.
    Land(Motion),
    /// Every motion ends on the same tick.
    Together,
    /// A frame is drawn, in the content or in one with no room for two panes.
    Draw(bool),
    /// `launch`, or `open_in_other_pane` with `beside`.
    Launch(&'static str, bool),
    /// `launch` of a `LaunchMode::Multi` screen.
    Another(&'static str),
    /// A screen in the pane the user is not in opens something on its own.
    OnItsOwn(&'static str, bool),
    Back,
    Home,
    /// `cx.finish` from any screen.
    Finish(InstanceId),
    /// `evict_after` ran out.
    Evict(InstanceId),
    /// A destination on the rail: a task, or a new one.
    Swap(Option<usize>),
    /// The session lost the screen's gate.
    Revoke(&'static str),
    Overview(OverviewMode),
    Pick(Picked),
    Unsplit(usize),
    ShowBeside,
    Focus(usize),
    Swipe,
    SwipeEnd(bool),
    Slide(bool),
    SlideEnd(bool),
    Lift,
    LiftBack,
    LiftHome,
    LiftHold,
    /// The shade or the prompt comes over the screens, or goes.
    Cover,
    /// The shade's own swipe settles everything.
    Settle,
}

struct State {
    /// Dropped once everything has been asked of it.
    ws: Option<Workspace>,
    came_from: Option<(usize, Op)>,
}

fn fork_instance(instance: &Instance) -> Instance {
    instance.fork(&decl(instance.decl_id()), InstanceScreen::owned(Blank))
}

fn fork_task(task: &Task) -> Task {
    task.fork(task.iter().map(fork_instance).collect())
}

fn fork(ws: &Workspace) -> Workspace {
    let outgoing = |out: &Option<Box<Instance>>| out.as_deref().map(fork_instance).map(Box::new);
    let stack = match &ws.stack {
        StackTransition::Idle => StackTransition::Idle,
        StackTransition::Pushing { t } => StackTransition::Pushing { t: *t },
        StackTransition::Popping { t, outgoing: out } => StackTransition::Popping {
            t: *t,
            outgoing: outgoing(out),
        },
        StackTransition::DraggingBack {
            p,
            outgoing: out,
            confirmed,
        } => StackTransition::DraggingBack {
            p: *p,
            outgoing: outgoing(out),
            confirmed: *confirmed,
        },
    };
    Workspace {
        view: ws.view,
        tasks: ws.tasks.iter().map(fork_task).collect(),
        panes: ws.panes.clone(),
        home: ws.home,
        stack,
        closing_task: ws.closing_task.as_ref().map(fork_task),
        leaving_task: ws.leaving_task.as_ref().map(fork_task),
        clearing: ws.clearing.iter().map(fork_instance).collect(),
        clear_fade: ws.clear_fade,
        next_id: ws.next_id,
        last_content: ws.last_content,
        tokens: ws.tokens,
        focus: ws.focus,
        split: ws.split,
        overview: ws.overview.clone(),
        covered: ws.covered,
        lift: ws.lift,
        switch: ws.switch,
        quick: ws.quick.clone(),
        swap: ws.swap.as_ref().map(|swap| super::swap::Swap {
            popped: swap.popped.iter().map(fork_instance).collect(),
            ..*swap
        }),
        ..Workspace::new()
    }
}

/// Everything a later operation reads, with instances named by where they stand.
fn key(ws: &Workspace) -> String {
    let mut names: HashMap<InstanceId, usize> = HashMap::new();
    let mut key = String::new();
    // `a` and `b` differ in nothing but their names: the first met is called `a`.
    let mut first = None;
    let mut put = |out: &mut String, names: &mut HashMap<InstanceId, usize>, i: &Instance| {
        let name = names.len();
        names.insert(i.id(), name);
        let decl = match i.decl_id() {
            "n" => 'n',
            id if *first.get_or_insert_with(|| id.to_owned()) == id => 'a',
            _ => 'b',
        };
        let _ = write!(out, "{decl}{:?} ", i.visibility());
    };
    for task in &ws.tasks {
        let newer = ws
            .tasks
            .iter()
            .filter(|t| t.last_active() > task.last_active());
        let _ = write!(key, "[{} ", newer.count());
        task.iter().for_each(|i| put(&mut key, &mut names, i));
    }
    for task in [&ws.closing_task, &ws.leaving_task] {
        key.push('|');
        task.iter()
            .flat_map(Task::iter)
            .for_each(|i| put(&mut key, &mut names, i));
    }
    key.push('|');
    ws.clearing
        .iter()
        .for_each(|i| put(&mut key, &mut names, i));
    match &ws.stack {
        StackTransition::Idle => key.push('.'),
        StackTransition::Pushing { .. } => key.push('>'),
        StackTransition::Popping { outgoing, .. } => {
            key.push('<');
            if let Some(i) = outgoing {
                put(&mut key, &mut names, i);
            }
        }
        StackTransition::DraggingBack {
            outgoing,
            confirmed,
            ..
        } => {
            let _ = write!(key, "~{confirmed:?}");
            if let Some(i) = outgoing {
                put(&mut key, &mut names, i);
            }
        }
    }
    let name = |id: InstanceId| names.get(&id).copied();
    let home = match ws.home {
        HomeTransition::Idle => 0,
        HomeTransition::Opening { .. } => 1,
        HomeTransition::Closing { .. } => 2,
    };
    let _ = write!(
        key,
        "|{:?}{home}{}{} {:?} {:?}",
        ws.view,
        ws.focus,
        ws.covered,
        ws.panes.iter().map(|p| p.task).collect::<Vec<_>>(),
        ws.split.as_ref().map(|s| (s.phase(), s.is_moving())),
    );
    if let Some(o) = &ws.overview {
        let current = o.current().and_then(name);
        let _ = write!(
            key,
            "|O{}{}{}{current:?}",
            o.is_picker(),
            o.is_returning(),
            o.is_moving()
        );
    }
    let _ = write!(key, "|L{:?}", ws.lift.map(|l| l.is_released()));
    if let Some(s) = &ws.switch {
        let sides = [s.incoming().and_then(name), name(s.from)];
        let _ = write!(key, "|S{:?}{sides:?}", s.confirmed());
    }
    if let Some(run) = &ws.quick {
        let live = crate::once(|k| ws.task_by_key(k).is_some());
        let (older, newer) = run.neighbours(&live);
        let _ = write!(
            key,
            "|Q{:?}{:?}{:?}",
            run.current().and_then(name),
            older.and_then(name),
            newer.and_then(name)
        );
    }
    key
}

fn live(ws: &Workspace) -> BTreeSet<u64> {
    ws.tasks
        .iter()
        .flat_map(Task::iter)
        .map(|i| i.id().0)
        .collect()
}

/// What is on its way out and may still be drawn.
fn in_transit(ws: &Workspace) -> impl Iterator<Item = &Instance> {
    let outgoing = match &ws.stack {
        StackTransition::Popping { outgoing, .. }
        | StackTransition::DraggingBack { outgoing, .. } => outgoing.as_deref(),
        _ => None,
    };
    ws.closing_task
        .iter()
        .chain(&ws.leaving_task)
        .flat_map(Task::iter)
        .chain(&ws.clearing)
        .chain(ws.swap.iter().flat_map(|swap| &swap.popped))
        .chain(outgoing)
}

/// The motions a tick could finish.
fn motions(ws: &Workspace) -> Vec<Motion> {
    let dragged = matches!(
        ws.stack,
        StackTransition::DraggingBack {
            confirmed: None,
            ..
        }
    );
    [
        (Motion::Home, ws.home.is_active()),
        (Motion::Stack, ws.stack.is_active() && !dragged),
        (Motion::Clear, ws.is_clearing()),
        (
            Motion::Split,
            ws.split.as_ref().is_some_and(Split::is_tweening),
        ),
        (
            Motion::Overview,
            ws.overview
                .as_ref()
                .is_some_and(super::Overview::is_tweening),
        ),
        (Motion::Lift, ws.lift.is_some_and(|l| l.is_released())),
        (
            Motion::Switch,
            ws.switch.is_some_and(|s| s.confirmed().is_some()),
        ),
        (Motion::Swap, ws.swap.is_some()),
    ]
    .into_iter()
    .filter_map(|(motion, on)| on.then_some(motion))
    .collect()
}

fn last_step(t: &mut Animated<f32>) {
    let tween = Tween {
        duration: Duration::from_nanos(1),
        easing: Easing::Linear,
    };
    t.to(t.target(), tween);
}

/// Tick `motion` for as long as it goes on moving: one [`LAST_STEP`] more ends it.
fn to_last_step<T: Clone>(motion: &mut T, tick: fn(&mut T, f32) -> bool) {
    for dt in [0.05, 0.005, 5e-4, 5e-5, LAST_STEP] {
        loop {
            let mut next = motion.clone();
            if !tick(&mut next, dt) {
                break;
            }
            *motion = next;
        }
    }
}

fn land(ws: &mut Workspace, motion: Motion) {
    bring_to_end(ws, motion);
    ws.tick(LAST_STEP);
}

fn bring_to_end(ws: &mut Workspace, motion: Motion) {
    match motion {
        Motion::Home => {
            if let HomeTransition::Opening { t, .. } | HomeTransition::Closing { t, .. } =
                &mut ws.home
            {
                last_step(t);
            }
        }
        Motion::Stack => match &mut ws.stack {
            StackTransition::Pushing { t }
            | StackTransition::Popping { t, .. }
            | StackTransition::DraggingBack { p: t, .. } => last_step(t),
            StackTransition::Idle => {}
        },
        Motion::Clear => last_step(&mut ws.clear_fade),
        Motion::Split => {
            if let Some(split) = &mut ws.split {
                to_last_step(split, |s, dt| {
                    s.tick(dt);
                    s.is_tweening()
                });
            }
        }
        Motion::Overview => {
            if let Some(overview) = &mut ws.overview {
                to_last_step(overview, |o, dt| {
                    o.tick(dt);
                    o.is_tweening()
                });
            }
        }
        Motion::Lift => ws.lift.iter_mut().for_each(super::Lift::land),
        Motion::Switch => ws.switch.iter_mut().for_each(super::Switch::land),
        Motion::Swap => {
            if let Some(swap) = &mut ws.swap {
                last_step(&mut swap.out);
                last_step(&mut swap.inn);
            }
        }
    }
}

/// Let every motion end, and lift the finger from whatever it still holds.
fn at_rest(ws: &Workspace) -> Workspace {
    let mut ws = fork(ws);
    let tokens = ws.tokens;
    let _ = ws.release_gesture_back(false, &tokens);
    if ws.switch.is_some_and(|s| s.confirmed().is_none()) {
        ws.release_switch(false, &tokens);
    }
    if ws.lift.is_some_and(|l| !l.is_released()) {
        ws.lift_back(&tokens);
    }
    for _ in 0..16 {
        let Some(motion) = motions(&ws).first().copied() else {
            break;
        };
        land(&mut ws, motion);
    }
    ws
}

/// `Shell::open_screen`, for a screen the session may open.
fn launch(ws: &mut Workspace, id: &str, beside: bool, single: bool) {
    let tokens = ws.tokens;
    ws.clear_overview();
    ws.drop_gestures();
    if single {
        if !ws.is_home() && ws.clear_top_to(id) {
            return;
        }
        if let Some(index) = ws.find_task(id) {
            if beside && ws.show_in_other_pane(index, &tokens) {
                return;
            }
            if ws.resume_task(index, None, &tokens) {
                return;
            }
        }
    }
    let instance = Instance::new(ws.alloc_id(), &decl(id), InstanceScreen::owned(Blank));
    if beside && ws.can_split(instance.split_support()) {
        ws.open_in_other_pane(instance, &tokens);
    } else {
        ws.open(instance, None, &tokens);
    }
}

/// `Shell::back_in`, past a screen that does not take it.
fn back(ws: &mut Workspace) {
    let tokens = ws.tokens;
    if ws.is_overview_open() {
        ws.close_overview(&tokens);
    } else if !ws.is_home() {
        ws.drop_gestures();
        if ws.active_task().is_some_and(|task| task.len() <= 1) {
            ws.close_active_task_with(None, &tokens);
        } else {
            ws.pop(&tokens);
        }
    }
}

#[allow(clippy::too_many_lines)] // One operation after another.
fn run(ws: &mut Workspace, op: Op) {
    let tokens = ws.tokens;
    match op {
        Op::Land(motion) => land(ws, motion),
        Op::Together => {
            for motion in motions(ws) {
                bring_to_end(ws, motion);
            }
            ws.tick(LAST_STEP);
        }
        Op::Draw(small) => {
            let size = ws.last_content.size() * if small { 0.01 } else { 1.0 };
            ws.hold_split(Rect::from_min_size(egui::Pos2::ZERO, size));
        }
        Op::Launch(id, beside) => launch(ws, id, beside, true),
        Op::Another(id) => launch(ws, id, false, false),
        Op::OnItsOwn(id, beside) => {
            let user = ws.focused_pane();
            let held = ws.hold_back_gesture();
            let from = ws
                .task_of_pane(1 - user)
                .and_then(Task::top)
                .map(Instance::id);
            let from_pane = from.and_then(|from| ws.pane_holding(from));
            if let Some(from) = from {
                ws.focus_pane_of(from);
            }
            launch(ws, id, beside, true);
            if Some(ws.focused_pane()) == from_pane {
                ws.return_focus(user);
            }
            if let Some(held) = held {
                ws.resume_back_gesture(held);
            }
        }
        Op::Back => back(ws),
        Op::Home => {
            if !ws.is_home() {
                ws.go_home(None, &tokens);
            } else if ws.is_overview_open() {
                ws.close_overview(&tokens);
            }
        }
        Op::Finish(id) => {
            ws.close_instance(id, &tokens);
        }
        Op::Evict(id) => {
            ws.close_matching(CloseRule::Instance(id), &tokens);
        }
        Op::Revoke(id) => {
            ws.close_matching(CloseRule::Decl(id), &tokens);
        }
        Op::Swap(task) => {
            let target = task.map_or_else(
                || {
                    let screen = InstanceScreen::owned(Blank);
                    let new = Instance::new(ws.alloc_id(), &decl("a"), screen);
                    super::swap::SwapTarget::New(Box::new(new))
                },
                super::swap::SwapTarget::Task,
            );
            ws.swap_to(target, 1.0, &tokens);
        }
        Op::Overview(mode) => {
            if ws.is_overview_open() {
                ws.close_overview(&tokens);
            } else {
                ws.open_overview(mode, &tokens);
            }
        }
        Op::Pick(picked) => {
            ws.apply_overview(picked);
        }
        Op::Unsplit(keep) => {
            ws.unsplit(keep, &tokens);
        }
        Op::ShowBeside => {
            if let Some(task) = ws.most_recent_other_task() {
                ws.show_in_other_pane(task, &tokens);
            }
        }
        Op::Focus(pane) => ws.focus_pane(pane),
        Op::Swipe => {
            ws.begin_gesture_back();
        }
        Op::SwipeEnd(through) => {
            ws.release_gesture_back(through, &tokens);
        }
        Op::Slide(right) => {
            if ws.begin_switch(100.0) {
                ws.drag_switch(if right { 50.0 } else { -50.0 }, 0.0);
            }
        }
        Op::SlideEnd(through) => ws.release_switch(through, &tokens),
        Op::Lift => {
            if ws.begin_lift(egui::Pos2::ZERO, 100.0) {
                ws.drag_lift(egui::vec2(0.0, -50.0), 0.0);
            }
        }
        Op::LiftBack => ws.lift_back(&tokens),
        Op::LiftHome => {
            ws.lift_home(None, &tokens);
        }
        Op::LiftHold => {
            let theme = crate::theme::Theme {
                motion: tokens,
                ..crate::theme::Theme::default()
            };
            ws.lift_to_overview(OverviewMode::Recents { beside: true }, &theme);
        }
        Op::Cover => {
            ws.set_covered(!ws.covered);
            if ws.covered || !ws.is_overview_open() {
                ws.queue_focused(if ws.covered {
                    Lifecycle::Paused
                } else {
                    Lifecycle::Resumed
                });
            }
        }
        Op::Settle => ws.settle_transitions(),
    }
}

/// What can be asked of `ws`.
fn asked(ws: &Workspace) -> Vec<Op> {
    let mut ops: Vec<Op> = motions(ws).into_iter().map(Op::Land).collect();
    ops.extend([Op::Back, Op::Home, Op::Cover, Op::Settle]);
    let split = ws.is_split();
    for id in SCREENS {
        ops.extend([Op::Launch(id, false), Op::Launch(id, true), Op::Revoke(id)]);
        if split {
            ops.extend([Op::OnItsOwn(id, false), Op::OnItsOwn(id, true)]);
        }
    }
    ops.extend([Op::Another("a"), Op::Another("b")]);
    for instance in ws.tasks.iter().flat_map(Task::iter) {
        ops.push(Op::Finish(instance.id()));
        if instance.visibility() == Lifecycle::Stopped {
            ops.push(Op::Evict(instance.id()));
        }
    }
    ops.push(Op::Overview(OverviewMode::Recents { beside: true }));
    if !split {
        ops.push(Op::Overview(OverviewMode::Picker));
    }
    if ws.is_overview_open() {
        for root in ws.tasks.iter().map(Task::key) {
            let picks = [
                Picked::Resume(root),
                Picked::Beside(root),
                Picked::Close(root),
            ];
            ops.extend(picks.map(Op::Pick));
        }
        ops.push(Op::Pick(Picked::CloseAll));
    } else {
        ops.push(Op::ShowBeside);
    }
    if split && !ws.is_overview_open() {
        ops.extend([Op::Unsplit(0), Op::Unsplit(1), Op::Focus(0), Op::Focus(1)]);
    }
    ops.extend([Op::Swipe, Op::Slide(true), Op::Slide(false), Op::Lift]);
    if matches!(
        ws.stack,
        StackTransition::DraggingBack {
            confirmed: None,
            ..
        }
    ) {
        ops.extend([Op::SwipeEnd(true), Op::SwipeEnd(false)]);
    }
    if ws.is_switching() {
        ops.extend([Op::SlideEnd(true), Op::SlideEnd(false)]);
    }
    if ws.is_lifting() {
        ops.extend([Op::LiftBack, Op::LiftHome, Op::LiftHold]);
    }
    ops
}

/// What holds of every state, whatever is moving.
fn well_formed(ws: &Workspace) -> Result<(), &'static str> {
    let ensure = |ok: bool, what| if ok { Ok(()) } else { Err(what) };
    let phase = ws.split.as_ref().map(Split::phase);
    ensure(
        ws.panes.len() == 1 + usize::from(ws.is_split()),
        "a pane per half",
    )?;
    ensure(ws.focus < ws.panes.len(), "the focus is on a pane")?;
    ensure(!ws.tasks.iter().any(Task::is_empty), "no task is empty")?;
    let shown: Vec<usize> = ws.panes.iter().filter_map(|p| p.task).collect();
    ensure(
        shown.iter().all(|i| *i < ws.tasks.len()),
        "a pane shows a live task",
    )?;
    ensure(
        shown.len() < 2 || shown.first() != shown.last(),
        "no task is in two panes",
    )?;
    ensure(
        ws.view == WorkspaceView::Home || ws.active_task().is_some(),
        "the Tasks view has a task",
    )?;
    ensure(
        ws.view == WorkspaceView::Tasks
            || ws.home.is_active()
            || (shown.is_empty() && !ws.is_split()),
        "at home no pane has a task",
    )?;
    ensure(
        !ws.is_split() || (0..2).all(|pane| ws.task_of_pane(pane).is_some()),
        "both halves show a task",
    )?;
    ensure(
        ws.leaving_task.is_none() || matches!(phase, Some(Phase::Leaving(_))),
        "a task leaves only with its pane",
    )?;
    ensure(
        !matches!(phase, Some(Phase::Leaving(pane)) if pane == ws.focus),
        "the focus is not on a pane that leaves",
    )?;
    ensure(
        ws.closing_task.is_none() || matches!(ws.home, HomeTransition::Closing { .. }),
        "a task closes only on the way home",
    )?;
    ensure(
        ws.lift.is_none() || (ws.view == WorkspaceView::Tasks && ws.overview.is_none()),
        "a lift is over a task",
    )?;
    ensure(
        ws.switch.is_none_or(|s| {
            ws.lift.is_none()
                && ws.overview.is_none()
                && !ws.is_split()
                && ws.view == WorkspaceView::Tasks
                && ws.active_task().map(Task::key) == Some(s.from)
        }),
        "a slide leaves the task on show",
    )
}

/// What holds once nothing moves: each screen has heard where it stands.
fn told_where_it_stands(ws: &Workspace) -> Result<(), &'static str> {
    if !motions(ws).is_empty() || ws.stack.is_active() || ws.lift.is_some() || ws.switch.is_some() {
        return Ok(());
    }
    let tops: Vec<InstanceId> = if ws.view == WorkspaceView::Tasks {
        (0..ws.panes.len())
            .filter_map(|pane| ws.task_of_pane(pane).and_then(Task::top).map(Instance::id))
            .collect()
    } else {
        Vec::new()
    };
    for instance in ws.tasks.iter().flat_map(Task::iter) {
        let on_top = tops.contains(&instance.id());
        match instance.visibility() {
            Lifecycle::Resumed if on_top && !ws.covered && ws.overview.is_none() => {}
            Lifecycle::Paused if on_top && (ws.covered || ws.overview.is_some()) => {}
            Lifecycle::Stopped if !on_top => {}
            _ if on_top && (ws.covered || ws.overview.is_some()) => {
                return Err("a covered screen is paused")
            }
            _ if on_top => return Err("a screen on show is resumed"),
            _ => return Err("a screen out of sight is stopped"),
        }
    }
    Ok(())
}

/// What `op` was asked to do, and nothing else: which screens end, and what is on show after.
#[allow(clippy::too_many_lines)] // One operation after another.
fn does_what_was_asked(before: &Workspace, op: Op, after: &Workspace) -> Result<(), &'static str> {
    let ensure = |ok: bool, what| if ok { Ok(()) } else { Err(what) };
    let was = live(before);
    let now = live(after);
    let ended: BTreeSet<u64> = was.difference(&now).copied().collect();
    let gone: BTreeSet<u64> = in_transit(after)
        .chain(&after.graveyard)
        .map(|i| i.id().0)
        .collect();
    ensure(
        ended.is_subset(&gone),
        "a screen that ends is buried or on its way out",
    )?;
    // The graveyard is emptied between states: what it holds, this operation buried.
    ensure(
        after.graveyard.iter().all(|i| {
            let told: Vec<Lifecycle> = i.queued().collect();
            told.last() == Some(&Lifecycle::Destroyed)
                && told.iter().filter(|e| **e == Lifecycle::Destroyed).count() == 1
        }),
        "a buried screen is told `Destroyed`, last and once",
    )?;
    ensure(
        now.is_disjoint(&gone),
        "a live screen is not on its way out",
    )?;
    let carried: BTreeSet<u64> = in_transit(before).map(|i| i.id().0).collect();
    ensure(
        carried.is_subset(&gone),
        "a screen on its way out is not lost",
    )?;

    // Where the operation finds things: what was moving lands first.
    let mut found = fork(before);
    found.settle();
    if matches!(op, Op::Launch(..) | Op::Another(_) | Op::OnItsOwn(..)) {
        found.clear_overview();
    }
    let ids = |task: Option<&Task>| -> BTreeSet<u64> {
        task.into_iter()
            .flat_map(Task::iter)
            .map(|i| i.id().0)
            .collect()
    };
    let expected: BTreeSet<u64> = match op {
        Op::Finish(id) | Op::Evict(id) => BTreeSet::from([id.0]),
        Op::Revoke(id) => {
            let mut left = after
                .tasks
                .iter()
                .flat_map(Task::iter)
                .chain(in_transit(after));
            ensure(
                !left.any(|i| i.decl_id() == id),
                "a revoked screen is off the glass",
            )?;
            before
                .tasks
                .iter()
                .flat_map(Task::iter)
                .filter(|i| i.decl_id() == id)
                .map(|i| i.id().0)
                .collect()
        }
        Op::Pick(Picked::CloseAll) => was.clone(),
        Op::Pick(Picked::Close(key)) => {
            ids(before.task_by_key(key).and_then(|i| before.tasks.get(i)))
        }
        Op::Back if !before.is_overview_open() && !before.is_home() => found
            .active_task()
            .and_then(Task::top)
            .map(|i| i.id().0)
            .into_iter()
            .collect(),
        Op::SwipeEnd(true) => before
            .active_task()
            .and_then(Task::top)
            .map(|i| i.id().0)
            .into_iter()
            .collect(),
        // The task left goes back to its root.
        Op::Swap(task) => found
            .active_task()
            .filter(|_| !found.is_home() && (task.is_none() || task != found.pane_task_index()))
            .into_iter()
            .flat_map(|left| left.iter().skip(1))
            .map(|i| i.id().0)
            .collect(),
        // Single: what stands over the screen in its own task goes.
        Op::Launch(id, _) => over(found.active_task(), id),
        // From a pane that was leaving, it lands in the one left.
        Op::OnItsOwn(id, _) => {
            let own = found.task_of_pane(1 - before.focus.min(1));
            over(own.or(found.active_task()), id)
        }
        _ => BTreeSet::new(),
    };
    let mut expected = expected;
    // A card thrown away ends its task once it is no longer flying, whatever ends the flight.
    let flying = |ws: &Workspace| ws.overview.as_ref().and_then(super::Overview::thrown);
    if let Some(thrown) = flying(before).filter(|key| flying(after) != Some(*key)) {
        expected.extend(ids(before
            .task_by_key(thrown)
            .and_then(|i| before.tasks.get(i))));
        let picked = matches!(
            op,
            Op::Land(Motion::Overview) | Op::Together | Op::Pick(Picked::Resume(_))
        );
        ensure(
            after.overview.is_none() || picked || !before.tasks.iter().any(|t| t.key() == thrown),
            "a card thrown away flies until it is out of sight",
        )?;
    }
    ensure(ended == expected, "exactly what was asked to end ends")?;

    if let Op::Evict(id) = op {
        let drawn = before.panes.iter().filter_map(|p| p.task).any(|i| {
            before
                .tasks
                .get(i)
                .is_some_and(|t| t.instance(id).is_some())
        });
        let coming = before.switch.and_then(|s| s.incoming());
        let sliding = coming.and_then(|k| before.task_by_key(k)).is_some_and(|i| {
            before
                .tasks
                .get(i)
                .is_some_and(|t| t.instance(id).is_some())
        });
        if !drawn && !sliding {
            ensure(
                motions(before) == motions(after),
                "memory policy leaves the motion alone",
            )?;
        }
    }

    let held = |ws: &Workspace| {
        matches!(
            ws.stack,
            StackTransition::DraggingBack {
                confirmed: None,
                ..
            }
        )
        .then(|| {
            (
                ws.focus,
                ws.active_task().and_then(Task::top).map(Instance::id),
            )
        })
    };
    if let (Op::OnItsOwn(..), Some(now)) = (op, held(after)) {
        ensure(
            held(before) == Some(now),
            "a swipe carries on only on the screen it held",
        )?;
    }

    let rest = at_rest(after);
    let on_show = |pane: usize| {
        (rest.view == WorkspaceView::Tasks)
            .then(|| rest.pane_task(pane))
            .flatten()
    };
    let focused = on_show(rest.focus);
    let root = |task: Option<&Task>| task.map(Task::key);
    match op {
        Op::Launch(id, _) | Op::Another(id) => ensure(
            focused.is_some_and(|t| t.find(id).is_some()),
            "what was launched is on show",
        ),
        Op::OnItsOwn(id, beside)
            if found.is_split()
                && matches!(before.split.as_ref().map(Split::phase), Some(Phase::Split)) =>
        {
            // In the pane it asked from, or beside it: the user's, where both screens share the
            // content. A screen already in a pane stays where it is, and one that ends the split
            // has the only pane.
            let own = 1 - before.focus.min(1);
            let shares = before
                .pane_task(own)
                .and_then(Task::top)
                .is_some_and(|top| top.split_support() != SplitSupport::No);
            let held =
                (0..2).any(|pane| before.pane_task(pane).is_some_and(|t| t.find(id).is_some()));
            // A task that holds it comes as it stands: its top is what must fit beside.
            let coming = found.find_task(id).and_then(|i| found.tasks.get(i));
            let fits = match coming.and_then(Task::top) {
                Some(top) => top.split_support() != SplitSupport::No,
                None => id != "n",
            };
            let pane = if beside && shares && fits {
                1 - own
            } else {
                own
            };
            ensure(
                (0..2)
                    .filter(|&p| held || !rest.is_split() || p == pane)
                    .filter_map(on_show)
                    .any(|t| t.find(id).is_some()),
                "what a screen opened is on show",
            )
        }
        Op::Home => ensure(rest.is_home(), "home is home"),
        Op::Swap(task) => {
            let left = found.active_task().filter(|_| !found.is_home());
            ensure(
                match task.and_then(|i| before.tasks.get(i)) {
                    Some(to) => root(focused) == Some(to.key()),
                    None => {
                        focused.is_some_and(|new| new.len() == 1) && root(focused) != root(left)
                    }
                },
                "the destination is on show",
            )
        }
        Op::Pick(Picked::Resume(key)) if flying(before) != Some(key) => {
            ensure(root(focused) == Some(key), "the card tapped is on show")
        }
        Op::Focus(pane) if matches!(found.split.as_ref().map(Split::phase), Some(Phase::Split)) => {
            ensure(
                before.split.as_ref().is_some_and(Split::is_tweening) || rest.focus == pane,
                "the pane pressed has the focus",
            )
        }
        Op::Unsplit(keep)
            if !matches!(
                before.split.as_ref().map(Split::phase),
                Some(Phase::Leaving(_))
            ) =>
        {
            ensure(
                !rest.is_split()
                    && (rest.is_home() || root(focused) == root(found.pane_task(keep))),
                "the pane kept fills the content",
            )
        }
        _ => Ok(()),
    }
}

fn over(task: Option<&Task>, id: &str) -> BTreeSet<u64> {
    let stack = || task.into_iter().flat_map(Task::iter);
    match stack().position(|i| i.decl_id() == id) {
        Some(at) => stack().skip(at + 1).map(|i| i.id().0).collect(),
        None => BTreeSet::new(),
    }
}

/// Search from the first state with at most `alive` instances at once: the count of states, or
/// the shortest way to a failure.
fn search(tokens: &MotionTokens, alive: usize) -> Result<usize, String> {
    let mut first = Workspace::new();
    first.set_motion(tokens);
    let content = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
    first.seed_content(content);
    let mut seen = HashSet::from([key(&first)]);
    let mut states = vec![State {
        ws: Some(first),
        came_from: None,
    }];
    let mut at = 0;
    while let Some(before) = states.get_mut(at).and_then(|state| state.ws.take()) {
        for op in asked(&before) {
            let mut ws = fork(&before);
            run(&mut ws, op);
            if live(&ws).len() > alive {
                continue;
            }
            well_formed(&ws)
                .and_then(|()| does_what_was_asked(&before, op, &ws))
                .and_then(|()| told_where_it_stands(&ws))
                .and_then(|()| told_where_it_stands(&at_rest(&ws)))
                .map_err(|what| format!("{what}: {}", way_to(&states, at, op)))?;
            ws.graveyard.clear();
            if seen.insert(key(&ws)) {
                states.push(State {
                    ws: Some(ws),
                    came_from: Some((at, op)),
                });
            }
        }
        at += 1;
    }
    Ok(states.len())
}

fn way_to(states: &[State], at: usize, op: Op) -> String {
    let before = |at: usize| states.get(at).and_then(|state| state.came_from);
    let mut way = vec![format!("{op:?}")];
    let mut from = before(at);
    while let Some((index, op)) = from {
        way.push(format!("{op:?}"));
        from = before(index);
    }
    way.reverse();
    way.join(", ")
}

#[allow(clippy::print_stdout)] // The count is what the runner reports.
fn check(reduce: bool, alive: usize) {
    let tokens = MotionTokens {
        reduce,
        ..MotionTokens::default()
    };
    let states = search(&tokens, alive);
    println!("{states:?} states, {alive} alive, reduce: {reduce}");
    assert!(states.is_ok(), "{states:?}");
}

#[test]
fn two_alive() {
    check(false, 2);
}

#[test]
fn two_alive_reduced() {
    check(true, 2);
}

/// A few minutes unoptimized: `verification/workspace_states.py` runs these two optimized.
#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn three_alive() {
    check(false, 3);
}

#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn three_alive_reduced() {
    check(true, 3);
}

/// One history the searches' three screens alive cannot hold: the user drags a screen back in
/// their pane while the screen in the other pane brings a third task into it.
#[test]
fn a_swipe_is_not_put_back_on_a_task_that_took_its_pane() {
    for reduce in [false, true] {
        let mut ws = Workspace::new();
        ws.set_motion(&MotionTokens {
            reduce,
            ..MotionTokens::default()
        });
        ws.seed_content(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 600.0),
        ));
        let history = [
            Op::Launch("c", false),
            Op::Home,
            Op::Launch("a", false),
            Op::Launch("b", false),
            Op::Launch("d", true),
            Op::Focus(0),
            Op::Swipe,
            Op::OnItsOwn("c", true),
        ];
        for (at, op) in history.into_iter().enumerate() {
            let before = fork(&ws);
            run(&mut ws, op);
            let held = well_formed(&ws)
                .and_then(|()| told_where_it_stands(&ws))
                .and_then(|()| does_what_was_asked(&before, op, &ws));
            let held = held.map_err(|what| format!("{what}: {:?}", history.get(..=at)));
            assert!(held.is_ok(), "{held:?}, reduce: {reduce}");
            for motion in motions(&ws) {
                if !matches!(op, Op::Swipe) {
                    land(&mut ws, motion);
                }
            }
        }
        assert!(
            matches!(ws.stack, StackTransition::Idle),
            "reduce: {reduce}"
        );
    }
}
