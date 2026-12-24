//! Every state the notification centre, the toast queue and the heads-up banner reach, on the
//! production code.
//!
//! Each is a breadth-first search: the real type goes from its first state through every
//! operation the shell asks of it until no new state appears, and every step is held to a
//! statement of what that operation does that shares no code with it.
//!
//! - The **centre** is exhaustive within its bounds: [`KEPT`] rows of [`IDS`] ids from the
//!   [`SOURCES`], persistent or not.
//! - The **toasts** and the **banner** run on a clock of whole frames with short tweens and
//!   holds, so a state is told apart by [`toast_key`] and [`banner_key`]: the frames left on a
//!   hold, and a position to an eighth of its travel. The fingers and velocities are samples.
//!   Within those the search is complete.
//!
//! A frame is the shell's: what was asked since the last one, the tick, then the finger. After a
//! frame that asks for no other the shell sleeps until the next deadline, so the toasts are also
//! held to it that such a sleep misses nothing, and the banner to it that it is then on its clock.

use super::heads_up::NO_FINGER;
use super::{
    CenterChange, HeadsUp, HeadsUpAction, HeadsUpPhase, Notification, NotificationCenter,
    NotificationId, OverflowPolicy, Toast, ToastPhase, ToastQueue,
};
use crate::motion::Tween;
use crate::theme::{ComponentMetrics, MotionTokens, ToastMetrics};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// The steps that led to a state: the state it came from and what was done there.
type Way<Op> = Vec<Option<(usize, Op)>>;

fn way_to<Op: Copy + std::fmt::Debug>(came_from: &Way<Op>, at: usize, op: Op) -> String {
    let mut way = vec![format!("{op:?}")];
    let mut from = came_from.get(at).copied().flatten();
    while let Some((index, op)) = from {
        way.push(format!("{op:?}"));
        from = came_from.get(index).copied().flatten();
    }
    way.reverse();
    way.join(", ")
}

// ── The centre ───────────────────────────────────────────────────────────────

const IDS: u64 = 4;
const SOURCES: [&str; 3] = ["", "x", "y"];
/// The centre's cap.
const KEPT: usize = 3;

/// A row: its id, its [`SOURCES`] entry and whether it is persistent.
type Row = (u64, usize, bool);

/// What the centre holds: the rows in order, and the unread ids in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Rows {
    rows: Vec<Row>,
    unread: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CenterOp {
    Push(Row),
    Dismiss(u64),
    Clear,
    Seen,
}

/// What the centre said of an operation.
#[derive(Debug, PartialEq)]
enum Said {
    Change(CenterChange),
    Dismissed(bool),
    Nothing,
}

fn rows(center: &NotificationCenter) -> Rows {
    let mut unread: Vec<u64> = center.unread_ids().iter().map(|id| id.0).collect();
    unread.sort_unstable();
    Rows {
        rows: center
            .iter()
            .map(|n| {
                let source = SOURCES.iter().position(|s| *s == n.source);
                (n.id.0, source.unwrap_or(usize::MAX), n.persistent)
            })
            .collect(),
        unread,
    }
}

fn note((id, source, persistent): Row) -> Notification {
    let note = Notification::new(NotificationId(id), "title")
        .source(SOURCES.get(source).copied().unwrap_or_default());
    if persistent {
        note.persistent()
    } else {
        note
    }
}

fn center_ops() -> Vec<CenterOp> {
    let mut ops = vec![CenterOp::Clear, CenterOp::Seen];
    for id in 0..IDS {
        ops.push(CenterOp::Dismiss(id));
        for source in 0..SOURCES.len() {
            ops.extend([false, true].map(|persistent| CenterOp::Push((id, source, persistent))));
        }
    }
    ops
}

fn ask(center: &mut NotificationCenter, op: CenterOp) -> Said {
    match op {
        CenterOp::Push(row) => Said::Change(center.push(note(row))),
        CenterOp::Dismiss(id) => Said::Dismissed(center.dismiss(NotificationId(id))),
        CenterOp::Clear => {
            center.clear();
            Said::Nothing
        }
        CenterOp::Seen => {
            center.mark_seen();
            Said::Nothing
        }
    }
}

/// A new row goes first, with the rows of its source after it and the rest after those.
fn put_first(rows: &mut Vec<Row>, new: Row) {
    let (same, rest): (Vec<Row>, Vec<Row>) =
        rows.iter().partition(|row| new.1 != 0 && row.1 == new.1);
    *rows = [vec![new], same, rest].concat();
}

/// What the centre holds and says after `op`.
fn belongs(before: &Rows, op: CenterOp) -> (Rows, Said) {
    let mut after = before.clone();
    let said = match op {
        CenterOp::Push(new) => {
            if let Some(at) = after.rows.iter().position(|row| row.0 == new.0) {
                if after.rows.get(at).is_some_and(|old| old.1 == new.1) {
                    after.rows.splice(at..=at, [new]);
                } else {
                    after.rows.remove(at);
                    put_first(&mut after.rows, new);
                }
                Said::Change(CenterChange::Updated)
            } else {
                let oldest = after.rows.iter().rposition(|row| !row.2);
                match (after.rows.len() == KEPT, oldest) {
                    (true, None) => return (after, Said::Change(CenterChange::Rejected)),
                    (true, Some(at)) => {
                        let gone = after.rows.remove(at).0;
                        after.unread.retain(|id| *id != gone);
                    }
                    (false, _) => {}
                }
                put_first(&mut after.rows, new);
                after.unread.push(new.0);
                after.unread.sort_unstable();
                Said::Change(CenterChange::Added)
            }
        }
        CenterOp::Dismiss(id) => {
            let at = after.rows.iter().position(|row| row.0 == id && !row.2);
            if let Some(at) = at {
                after.rows.remove(at);
                after.unread.retain(|unread| *unread != id);
            }
            Said::Dismissed(at.is_some())
        }
        CenterOp::Clear => {
            after.rows.retain(|row| row.2);
            after.unread.clear();
            Said::Nothing
        }
        CenterOp::Seen => {
            after.unread.clear();
            Said::Nothing
        }
    };
    (after, said)
}

/// What the centre's own readings say of the rows it holds.
fn reads_true(center: &NotificationCenter, held: &Rows) -> Result<(), &'static str> {
    let ids: HashSet<u64> = held.rows.iter().map(|row| row.0).collect();
    let unread: HashSet<u64> = held.unread.iter().copied().collect();
    if held.rows.len() > KEPT || center.len() != held.rows.len() {
        return Err("the centre holds no more than its cap");
    }
    if ids.len() != held.rows.len() {
        return Err("no notification is held twice");
    }
    if unread.len() != held.unread.len()
        || !unread.is_subset(&ids)
        || center.unread() != unread.len()
    {
        return Err("only a notification that is held is unread, once");
    }
    let groups: Vec<(&str, &[Notification])> = center.groups().collect();
    let flat: Vec<u64> = groups
        .iter()
        .flat_map(|(_, notes)| notes.iter().map(|n| n.id.0))
        .collect();
    if flat != held.rows.iter().map(|row| row.0).collect::<Vec<_>>() {
        return Err("the groups are the rows, in order");
    }
    for (index, (source, notes)) in groups.iter().enumerate() {
        let alone = source.is_empty();
        let apart = groups
            .iter()
            .enumerate()
            .all(|(other, (name, _))| other == index || name != source);
        if notes.iter().any(|n| n.source != *source)
            || (alone && notes.len() != 1)
            || (!alone && (!apart || center.group_len(source) != notes.len()))
        {
            return Err("a source's notifications are one group");
        }
    }
    if held
        .rows
        .iter()
        .any(|row| center.get(NotificationId(row.0)).is_none())
    {
        return Err("a notification that is held is found");
    }
    Ok(())
}

fn center_states() -> Result<usize, String> {
    let ops = center_ops();
    let first = NotificationCenter::new(KEPT);
    let mut seen = HashSet::from([rows(&first)]);
    let mut states = vec![first];
    let mut came_from: Way<CenterOp> = vec![None];
    let mut at = 0;
    while let Some(before) = states.get(at).map(NotificationCenter::fork) {
        let held = rows(&before);
        for op in &ops {
            let mut center = before.fork();
            let said = ask(&mut center, *op);
            let now = rows(&center);
            let fail = |what: &str| format!("{what}: {}", way_to(&came_from, at, *op));
            reads_true(&center, &now).map_err(fail)?;
            if (now.clone(), said) != belongs(&held, *op) {
                return Err(fail("the centre does what was asked of it"));
            }
            if seen.insert(now) {
                states.push(center);
                came_from.push(Some((at, *op)));
            }
        }
        at += 1;
    }
    Ok(states.len())
}

// ── The clock ────────────────────────────────────────────────────────────────

/// One frame, in milliseconds.
const FRAME_MS: u64 = 16;
/// A tween of the search: two frames.
const TWEEN: Duration = Duration::from_millis(2 * FRAME_MS);
/// How long the shell sleeps when nothing is due.
const SLEEP_MS: u64 = 10_000;
/// The frames in which everything that is going to happen has happened.
const SETTLE: usize = 600;

/// The search's clock: milliseconds from where it started.
#[derive(Clone, Copy)]
struct Clock(Instant);

impl Clock {
    fn at(self, ms: u64) -> Instant {
        self.0 + Duration::from_millis(ms)
    }

    /// The frames from `ms` until `until` is reached, none for one that has passed: `None` for
    /// no deadline.
    fn frames_left(self, ms: u64, until: Option<Instant>) -> Option<i64> {
        let left = until?.saturating_duration_since(self.at(ms)).as_nanos();
        let frame = u128::from(FRAME_MS) * 1_000_000;
        Some(i64::try_from(left.div_ceil(frame)).unwrap_or(i64::MAX))
    }

    /// The millisecond the shell wakes at for `deadline`, a frame from `ms` at the soonest.
    fn wake(self, ms: u64, deadline: Option<Instant>) -> u64 {
        let due = deadline.map_or(ms + SLEEP_MS, |at| {
            let left = at.saturating_duration_since(self.0).as_millis();
            u64::try_from(left).unwrap_or(u64::MAX)
        });
        due.max(ms + FRAME_MS)
    }
}

fn tokens(reduce: bool) -> MotionTokens {
    let tween = if reduce {
        Tween::instant()
    } else {
        Tween::cubic_out(TWEEN)
    };
    MotionTokens {
        reduce,
        toast_in: tween,
        toast_out: tween,
        toast_shift: tween,
        heads_up_in: tween,
        heads_up_out: tween,
        heads_up_hold: Duration::from_millis(4 * FRAME_MS),
        ..MotionTokens::default()
    }
}

#[allow(clippy::cast_possible_truncation)] // A fraction of a travel, in eighths.
fn eighths(value: f32) -> i32 {
    (value * 8.0).round() as i32
}

// ── The toasts ───────────────────────────────────────────────────────────────

/// The toasts pushed; the last has no timed expiry.
const TEXTS: [&str; 5] = ["a", "b", "c", "d", "e"];
/// The toasts on screen at once, and the toasts that wait: one fewer than there are to push,
/// so the queue overflows.
const PLACES: usize = 2;
const WAITING: usize = 2;
/// A toast's hold, in frames.
const HOLD: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
enum ToastOp {
    /// `push`, then the frame.
    Push(usize),
    /// `try_push_text`, then the frame.
    Text(usize),
    /// The frame, then a tap on the toast at this index.
    Tap(usize),
    /// A frame.
    Frame,
    /// The shell sleeps until what is due.
    Sleep,
}

struct Toasts {
    queue: ToastQueue,
    ms: u64,
}

/// A toast on screen: its text, whether it is timed, its phase, how far in it is, how far it is
/// lifted and is to be, the frames left on its hold, and whether it was pushed again.
type Shown = (usize, bool, u8, i32, i32, i32, Option<i64>, bool);
type ToastKey = (Vec<(usize, bool)>, Vec<Shown>);

fn text(toast: &Toast) -> usize {
    TEXTS
        .iter()
        .position(|text| *text == toast.text)
        .unwrap_or(usize::MAX)
}

fn toast_key(clock: Clock, toasts: &Toasts, m: ToastMetrics) -> ToastKey {
    let waiting = toasts
        .queue
        .waiting()
        .map(|toast| (text(toast), toast.duration != Duration::MAX))
        .collect();
    let shown = toasts
        .queue
        .visible()
        .iter()
        .map(|item| {
            (
                text(&item.toast),
                item.toast.duration != Duration::MAX,
                item.phase as u8,
                eighths(item.t.value()),
                eighths(item.lift.value() / m.lift_step),
                eighths(item.lift.target() / m.lift_step),
                // A toast on its way out has no hold left to tell it by.
                (item.phase != ToastPhase::Leaving)
                    .then(|| clock.frames_left(toasts.ms, item.until))
                    .flatten(),
                item.renewed(),
            )
        })
        .collect();
    (waiting, shown)
}

fn fork_toasts(toasts: &Toasts) -> Toasts {
    Toasts {
        queue: toasts.queue.fork(),
        ms: toasts.ms,
    }
}

fn pushed(index: usize) -> Toast {
    let toast = Toast::new(TEXTS.get(index).copied().unwrap_or_default());
    if index + 1 == TEXTS.len() {
        toast.duration(Duration::MAX)
    } else {
        toast
    }
}

fn frame(clock: Clock, toasts: &mut Toasts, to: u64, tokens: &MotionTokens, m: ToastMetrics) {
    #[allow(clippy::cast_precision_loss)] // A few seconds, in milliseconds.
    let dt = (to - toasts.ms) as f32 / 1000.0;
    toasts.ms = to;
    toasts.queue.tick(dt, clock.at(to), tokens, m);
}

/// Whether the shell, after this frame, asks for another.
fn toasts_ask_for_a_frame(queue: &ToastQueue) -> bool {
    queue.is_animating() || queue.has_room_for_next()
}

/// Runs `op`; the answer is the toasts as the frame left them, before a tap.
fn run_toasts(
    clock: Clock,
    toasts: &mut Toasts,
    op: ToastOp,
    tokens: &MotionTokens,
    m: ToastMetrics,
) -> ToastKey {
    let next = toasts.ms + FRAME_MS;
    match op {
        ToastOp::Push(index) => {
            toasts.queue.push(pushed(index));
            frame(clock, toasts, next, tokens, m);
        }
        ToastOp::Text(index) => {
            let _ = toasts
                .queue
                .try_push_text(TEXTS.get(index).copied().unwrap_or_default());
            frame(clock, toasts, next, tokens, m);
        }
        ToastOp::Tap(index) => {
            frame(clock, toasts, next, tokens, m);
            let ticked = toast_key(clock, toasts, m);
            toasts.queue.dismiss(index, tokens);
            return ticked;
        }
        ToastOp::Frame => frame(clock, toasts, next, tokens, m),
        ToastOp::Sleep => {
            if !toasts_ask_for_a_frame(&toasts.queue) {
                let wake = clock.wake(toasts.ms, toasts.queue.next_deadline());
                frame(clock, toasts, wake, tokens, m);
            }
        }
    }
    toast_key(clock, toasts, m)
}

fn toast_ops() -> Vec<ToastOp> {
    let mut ops = vec![ToastOp::Frame, ToastOp::Sleep];
    ops.extend((0..TEXTS.len()).map(ToastOp::Push));
    ops.extend((0..TEXTS.len() - 1).map(ToastOp::Text));
    ops.extend((0..PLACES).map(ToastOp::Tap));
    ops
}

fn toasts_well_formed(key: &ToastKey) -> Result<(), &'static str> {
    let (waiting, shown) = key;
    if shown.len() > PLACES {
        return Err("no more toasts are up than there are places");
    }
    if waiting.len() > WAITING {
        return Err("no more toasts wait than the queue holds");
    }
    let texts: HashSet<usize> = waiting
        .iter()
        .map(|toast| toast.0)
        .chain(shown.iter().map(|toast| toast.0))
        .collect();
    if texts.len() != waiting.len() + shown.len() {
        return Err("the same toast is not there twice");
    }
    for (index, toast) in shown.iter().enumerate() {
        let later = i32::try_from(shown.len() - 1 - index).unwrap_or(i32::MAX);
        if toast.5 != 8 * later {
            return Err("a toast is lifted by each one after it");
        }
    }
    Ok(())
}

/// The toasts that wait once `index` is pushed.
fn joins(
    before: &ToastKey,
    index: usize,
    timed: bool,
    policy: OverflowPolicy,
) -> Vec<(usize, bool)> {
    let (waiting, shown) = before;
    let mut after = waiting.clone();
    let there =
        shown.iter().any(|toast| toast.0 == index) || waiting.iter().any(|toast| toast.0 == index);
    if !there {
        if after.len() == WAITING {
            if policy == OverflowPolicy::RejectNew {
                return after;
            }
            after.remove(0);
        }
        after.push((index, timed));
    }
    after
}

/// The frame's part of a step: `waiting` are the toasts that waited as the frame began, `was`
/// the toasts that were up, `renewed` those among them pushed again; `left` counts the frames a
/// hold had from the frame's end.
fn frame_was_right(
    waiting: &[(usize, bool)],
    was: &[Shown],
    renewed: Option<usize>,
    after: &ToastKey,
    frames: i64,
    tween: i64,
) -> Result<(), &'static str> {
    let entered = waiting.len().min(PLACES - was.len());
    if after.0 != waiting.get(entered..).unwrap_or_default() {
        return Err("the toasts that wait come up in their order, as places allow");
    }
    let mut now = after.1.iter();
    for (index, toast) in was.iter().enumerate() {
        let again = renewed == Some(index) || toast.7;
        let due = toast.6.is_some_and(|left| left - frames <= 0);
        let stayed = now.clone().next().filter(|next| next.0 == toast.0);
        let Some(stayed) = stayed else {
            if again || !(toast.2 == ToastPhase::Leaving as u8 || due) {
                return Err("a toast goes only when its time is up or it was tapped");
            }
            continue;
        };
        now.next();
        let leaving = stayed.2 == ToastPhase::Leaving as u8;
        if again && (leaving || stayed.7 || stayed.6 != toast.1.then_some(HOLD)) {
            return Err("a toast pushed again starts its hold over");
        }
        if !again && toast.2 == ToastPhase::Holding as u8 && due && !leaving {
            return Err("a toast whose time is up leaves");
        }
    }
    let came: Vec<&Shown> = now.collect();
    let asked = waiting.get(..entered).unwrap_or_default();
    if came.len() != asked.len()
        || came.iter().zip(asked).any(|(toast, (index, timed))| {
            toast.0 != *index || toast.6 != timed.then_some(tween + HOLD)
        })
    {
        return Err("a toast that comes up is the next that waited, with its whole hold");
    }
    Ok(())
}

fn toasts_did_what_was_asked(
    before: &ToastKey,
    op: ToastOp,
    (ticked, after): (&ToastKey, &ToastKey),
    frames: i64,
    tokens: &MotionTokens,
    policy: OverflowPolicy,
) -> Result<(), &'static str> {
    let tween = if tokens.reduce { 0 } else { 2 };
    let (waiting, renewed) = match op {
        ToastOp::Push(index) | ToastOp::Text(index) => {
            let timed = matches!(op, ToastOp::Text(_)) || index + 1 != TEXTS.len();
            (
                joins(before, index, timed, policy),
                before.1.iter().position(|toast| toast.0 == index),
            )
        }
        _ => (before.0.clone(), None),
    };
    frame_was_right(&waiting, &before.1, renewed, ticked, frames, tween)?;
    // A tap comes after the frame: it turns that toast to leave and touches nothing else.
    let mut tapped = ticked.clone();
    if let ToastOp::Tap(index) = op {
        if let Some(toast) = tapped.1.get_mut(index) {
            (toast.2, toast.6) = (ToastPhase::Leaving as u8, None);
            if tokens.reduce {
                toast.3 = 0;
            }
        }
    }
    if tapped != *after {
        return Err("a tapped toast leaves, and no other");
    }
    Ok(())
}

fn toasts_left_alone(
    clock: Clock,
    toasts: &Toasts,
    tokens: &MotionTokens,
    m: ToastMetrics,
) -> Result<(), &'static str> {
    let mut alone = fork_toasts(toasts);
    for _ in 0..SETTLE {
        run_toasts(clock, &mut alone, ToastOp::Frame, tokens, m);
    }
    let (waiting, shown) = toast_key(clock, &alone, m);
    if !waiting.is_empty()
        || shown.iter().any(|toast| toast.1)
        || toasts_ask_for_a_frame(&alone.queue)
    {
        return Err("every toast comes up, and a timed one goes");
    }
    Ok(())
}

/// A sleep until what is due leaves the toasts as every frame in between would have.
fn toast_sleep_misses_nothing(
    clock: Clock,
    toasts: &Toasts,
    tokens: &MotionTokens,
    m: ToastMetrics,
) -> Result<(), &'static str> {
    if toasts_ask_for_a_frame(&toasts.queue) {
        return Ok(());
    }
    let mut slept = fork_toasts(toasts);
    run_toasts(clock, &mut slept, ToastOp::Sleep, tokens, m);
    let mut watched = fork_toasts(toasts);
    while watched.ms < slept.ms {
        run_toasts(clock, &mut watched, ToastOp::Frame, tokens, m);
    }
    if watched.ms != slept.ms || toast_key(clock, &watched, m) != toast_key(clock, &slept, m) {
        return Err("a sleep until what is due misses nothing");
    }
    Ok(())
}

fn toast_states(reduce: bool, policy: OverflowPolicy) -> Result<usize, String> {
    let (tokens, m, clock) = (
        tokens(reduce),
        ComponentMetrics::default().toast,
        Clock(Instant::now()),
    );
    let first = Toasts {
        queue: ToastQueue::new(
            PLACES,
            Duration::from_millis(HOLD.unsigned_abs() * FRAME_MS),
        )
        .with_pending_capacity(WAITING)
        .with_overflow_policy(policy),
        ms: 0,
    };
    let ops = toast_ops();
    let mut seen = HashSet::from([toast_key(clock, &first, m)]);
    let mut states = vec![first];
    let mut came_from: Way<ToastOp> = vec![None];
    let mut at = 0;
    while let Some(before) = states.get(at).map(fork_toasts) {
        let was = toast_key(clock, &before, m);
        toast_sleep_misses_nothing(clock, &before, &tokens, m)
            .and_then(|()| toasts_left_alone(clock, &before, &tokens, m))
            .map_err(|what| format!("{what}: {}", way_to(&came_from, at, ToastOp::Sleep)))?;
        for op in &ops {
            let mut toasts = fork_toasts(&before);
            let ticked = run_toasts(clock, &mut toasts, *op, &tokens, m);
            let now = toast_key(clock, &toasts, m);
            let frames = i64::try_from((toasts.ms - before.ms) / FRAME_MS).unwrap_or(i64::MAX);
            if frames > 0 {
                toasts_well_formed(&now)
                    .and_then(|()| {
                        toasts_did_what_was_asked(
                            &was,
                            *op,
                            (&ticked, &now),
                            frames,
                            &tokens,
                            policy,
                        )
                    })
                    .map_err(|what| format!("{what}: {}", way_to(&came_from, at, *op)))?;
            }
            if seen.insert(now) {
                states.push(toasts);
                came_from.push(Some((at, *op)));
            }
        }
        at += 1;
    }
    Ok(states.len())
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[allow(clippy::print_stdout)] // The count is what the runner reports.
#[test]
fn center() {
    let states = center_states();
    println!("{states:?} states, centre");
    assert!(states.is_ok(), "{states:?}");
}

#[allow(clippy::print_stdout)]
fn toasts(reduce: bool) {
    for policy in [OverflowPolicy::RejectNew, OverflowPolicy::KeepLatest] {
        let states = toast_states(reduce, policy);
        println!("{states:?} states, toasts, reduce: {reduce}, {policy:?}");
        assert!(states.is_ok(), "{states:?}");
    }
}

#[test]
fn toasts_reduced() {
    toasts(true);
}

#[test]
fn toasts_tweened() {
    toasts(false);
}

// ── The banner ───────────────────────────────────────────────────────────────

const HEIGHT: f32 = 80.0;
/// The banner's hold, in frames.
const BANNER_HOLD: i64 = 4;
/// How far a drag has gone from its press: past the third that dismisses, short of it, and down.
const PULLS: [f32; 3] = [-60.0, -10.0, 100.0];
/// The velocity a drag is let go at: a fling up, none, a fling down.
const FLINGS: [f32; 3] = [-1000.0, 0.0, 1000.0];

/// The finger as the search holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Held {
    No,
    Resting,
    Dragging,
}

/// What the shell asks of the banner before the frame's tick.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    Nothing,
    Show(u64),
    Update(u64),
    Absorb,
    Dismiss,
}

/// What the finger does on the frame, after its tick.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Touch {
    None,
    Rest,
    Start(usize),
    Drag(usize),
    Release(usize),
    Click,
    /// The layout keeps the banner off the screen.
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BannerOp {
    Frame(Asked, Touch),
    Sleep,
}

struct Banner {
    shown: HeadsUp,
    ms: u64,
    held: Held,
}

/// The banner: its id, its phase, where it is and is headed in eighths of its height, the
/// frames left on its hold, whether a finger rests on it and whether it asks for a frame.
type Up = (u64, HeadsUpPhase, i32, i32, Option<i64>, bool, bool);
type BannerKey = (Option<Up>, Held);

fn up(clock: Clock, banner: &HeadsUp, ms: u64) -> Option<Up> {
    let phase = banner.phase()?;
    let (until, pressed) = banner.hold()?;
    let timed = matches!(phase, HeadsUpPhase::Entering | HeadsUpPhase::Holding);
    Some((
        banner.visible()?.0,
        phase,
        eighths(banner.y() / HEIGHT),
        eighths(banner.heading()? / HEIGHT),
        timed.then(|| clock.frames_left(ms, until)).flatten(),
        pressed,
        banner.is_animating(),
    ))
}

fn banner_key(clock: Clock, state: &Banner) -> BannerKey {
    (up(clock, &state.shown, state.ms), state.held)
}

fn fork_banner(state: &Banner) -> Banner {
    Banner {
        shown: state.shown.fork(),
        ms: state.ms,
        held: state.held,
    }
}

/// A frame's finger, as `HeadsUp::finger` reads it.
type Finger = (bool, bool, Option<(f32, f32)>, Option<f32>, bool);

fn finger(touch: Touch) -> Finger {
    let pull = |index: usize| Some((PULLS.get(index).copied().unwrap_or_default(), 0.0));
    match touch {
        Touch::None | Touch::Hidden => NO_FINGER,
        Touch::Rest => (true, false, None, None, false),
        Touch::Start(index) => (true, true, pull(index), None, false),
        Touch::Drag(index) => (true, false, pull(index), None, false),
        Touch::Release(index) => (false, false, None, FLINGS.get(index).copied(), false),
        Touch::Click => (false, false, None, None, true),
    }
}

fn touches(held: Held) -> Vec<Touch> {
    let each = |touch: fn(usize) -> Touch| (0..PULLS.len()).map(touch);
    let mut touches = vec![Touch::Hidden];
    match held {
        Held::No => touches.extend([Touch::None, Touch::Rest]),
        Held::Resting => {
            touches.extend([Touch::None, Touch::Rest, Touch::Click]);
            touches.extend(each(Touch::Start));
        }
        Held::Dragging => {
            touches.extend(each(Touch::Drag));
            touches.extend(each(Touch::Release));
        }
    }
    touches
}

fn banner_ops(held: Held) -> Vec<BannerOp> {
    let asked = [
        Asked::Nothing,
        Asked::Show(1),
        Asked::Show(2),
        Asked::Update(1),
        Asked::Absorb,
        Asked::Dismiss,
    ];
    let mut ops = vec![BannerOp::Sleep];
    for asked in asked {
        ops.extend(
            touches(held)
                .into_iter()
                .map(|touch| BannerOp::Frame(asked, touch)),
        );
    }
    ops
}

/// The banner as each part of a step left it — what was asked, the tick, the finger — with
/// where it stood after the tick and after the finger, and what the finger's part answered.
struct Step {
    asked: Option<Up>,
    ticked: Option<Up>,
    y: (f32, f32),
    said: Option<HeadsUpAction>,
    frames: i64,
}

/// Whether the shell, after this frame, asks for another.
fn banner_asks_for_a_frame(state: &Banner) -> bool {
    state.shown.is_animating() || state.held != Held::No
}

fn run_banner(clock: Clock, state: &mut Banner, op: BannerOp, tokens: &MotionTokens) -> Step {
    let (asked, touch, to) = match op {
        BannerOp::Frame(asked, touch) => (asked, touch, state.ms + FRAME_MS),
        BannerOp::Sleep if banner_asks_for_a_frame(state) => {
            (Asked::Nothing, Touch::None, state.ms)
        }
        BannerOp::Sleep => (
            Asked::Nothing,
            Touch::None,
            clock.wake(state.ms, state.shown.next_deadline()),
        ),
    };
    let note = |id: u64| Notification::new(NotificationId(id), "title");
    match asked {
        Asked::Nothing => {}
        Asked::Show(id) => state.shown.show(&note(id), clock.at(state.ms), tokens),
        Asked::Update(id) => state.shown.update(&note(id).body("more")),
        Asked::Absorb => state.shown.absorb(),
        Asked::Dismiss => state.shown.dismiss(tokens),
    }
    let mut step = Step {
        asked: up(clock, &state.shown, state.ms),
        ticked: None,
        y: (0.0, 0.0),
        said: None,
        frames: i64::try_from((to - state.ms) / FRAME_MS).unwrap_or(i64::MAX),
    };
    if to == state.ms {
        step.ticked = step.asked;
        return step;
    }
    #[allow(clippy::cast_precision_loss)] // A few seconds, in milliseconds.
    let dt = (to - state.ms) as f32 / 1000.0;
    state.ms = to;
    state.shown.tick(dt, clock.at(to), tokens);
    step.ticked = up(clock, &state.shown, to);
    step.y.0 = state.shown.y();
    step.said = state.shown.finger(finger(touch), clock.at(to), tokens);
    step.y.1 = state.shown.y();
    state.held = match touch {
        Touch::None | Touch::Release(_) | Touch::Click => Held::No,
        Touch::Rest => Held::Resting,
        Touch::Start(_) | Touch::Drag(_) => Held::Dragging,
        Touch::Hidden => state.held,
    };
    step
}

fn banner_well_formed(clock: Clock, state: &Banner) -> Result<(), &'static str> {
    let Some((_, phase, _, heading, _, _, moving)) = up(clock, &state.shown, state.ms) else {
        return Ok(());
    };
    let y = state.shown.y();
    if phase == HeadsUpPhase::Dragging && !(-HEIGHT - 16.5..=16.5).contains(&y) {
        return Err("a dragged banner is between off the top and its rest, the rubber band aside");
    }
    let rests = matches!(phase, HeadsUpPhase::Entering | HeadsUpPhase::Holding);
    if (rests && heading != 0) || (phase == HeadsUpPhase::Leaving && heading != -8) {
        return Err("a banner heads for its rest, or off the top when it leaves");
    }
    if state.held == Held::No && !moving && state.shown.next_deadline().is_none() {
        return Err("a banner no finger is on is moving or on its clock");
    }
    Ok(())
}

/// What was asked of the banner before the tick.
fn asked_was_done(
    before: Option<Up>,
    asked: Asked,
    after: Option<Up>,
    tokens: &MotionTokens,
) -> Result<(), &'static str> {
    let tween = if tokens.reduce { 0 } else { 2 };
    match (asked, before, after) {
        (Asked::Show(id), _, Some(up)) => {
            let from = if tokens.reduce { 0 } else { -8 };
            let wanted = (
                id,
                HeadsUpPhase::Entering,
                from,
                0,
                Some(tween + BANNER_HOLD),
            );
            if (up.0, up.1, up.2, up.3, up.4) != wanted {
                return Err("a notification shown comes down from the top with its whole hold");
            }
        }
        (Asked::Show(_), _, None) => {
            return Err("a notification shown comes down from the top with its whole hold");
        }
        (Asked::Absorb, _, after) => {
            if after.is_some() {
                return Err("an absorbed banner is gone");
            }
        }
        (Asked::Dismiss, Some(was), Some(up)) => {
            if (up.0, up.1, up.3, up.5) != (was.0, HeadsUpPhase::Leaving, -8, false) {
                return Err("a dismissed banner leaves");
            }
        }
        (Asked::Nothing | Asked::Update(_) | Asked::Dismiss, before, after) => {
            if before != after {
                return Err("an update, or nothing, leaves the banner as it is");
            }
        }
    }
    Ok(())
}

/// What the banner says after a step: what it was shown with, or what the update of its own
/// notification brought; another notification's update, and everything else, leaves its words.
fn says_what_it_was_told(
    before: &HeadsUp,
    asked: Asked,
    after: &HeadsUp,
) -> Result<(), &'static str> {
    let Some(words) = after.words() else {
        return Ok(());
    };
    let wanted = match asked {
        Asked::Show(_) => Some(("title", "")),
        Asked::Update(id) if before.visible() == Some(NotificationId(id)) => {
            Some(("title", "more"))
        }
        _ => before.words(),
    };
    if wanted == Some(words) {
        Ok(())
    } else {
        Err("the banner says what it was last shown or told")
    }
}

/// What a frame's tick does, `frames` frames after the last.
fn tick_was_right(before: Option<Up>, after: Option<Up>, frames: i64) -> Result<(), &'static str> {
    let Some(was) = before else {
        return Ok(());
    };
    let Some(now) = after else {
        return if was.1 == HeadsUpPhase::Leaving {
            Ok(())
        } else {
            Err("a banner goes only by leaving")
        };
    };
    let due = was.4.is_some_and(|left| left <= frames);
    let right = match was.1 {
        HeadsUpPhase::Entering => {
            matches!(now.1, HeadsUpPhase::Entering | HeadsUpPhase::Holding)
        }
        // The hold is put off by the frame's own length, which is not a whole frame to the nanosecond.
        HeadsUpPhase::Holding if was.5 => {
            now.1 == HeadsUpPhase::Holding
                && was
                    .4
                    .zip(now.4)
                    .is_some_and(|(was, now)| (was..=was + 1).contains(&now))
        }
        HeadsUpPhase::Holding if due => now.1 == HeadsUpPhase::Leaving,
        HeadsUpPhase::Holding => {
            now.1 == HeadsUpPhase::Holding && now.4 == was.4.map(|left| left - frames)
        }
        HeadsUpPhase::Dragging => now.1 == HeadsUpPhase::Dragging && now.2 == was.2,
        HeadsUpPhase::Leaving => now.1 == HeadsUpPhase::Leaving,
    };
    if now.0 != was.0 || !right {
        return Err(
            "a tick runs the hold down unless a finger rests on it, and leaves when it is out",
        );
    }
    Ok(())
}

/// What the finger's part of a frame does.
fn finger_was_right(
    touch: Touch,
    step: &Step,
    after: Option<Up>,
    tokens: &MotionTokens,
) -> Result<(), &'static str> {
    let wrong = Err("the finger does to the banner what it did");
    let (Some(was), Some(now)) = (step.ticked, after) else {
        return if step.ticked.is_none() && after.is_none() && step.said.is_none() {
            Ok(())
        } else {
            wrong
        };
    };
    let id = NotificationId(was.0);
    // A drag let go: up and away past a third of the way or on a fling up, back otherwise.
    let let_go = |vy: f32| {
        let past = (-step.y.0 / HEIGHT).clamp(0.0, 1.0) >= 1.0 / 3.0;
        let away = vy <= -tokens.fling_px_s || (vy < tokens.fling_px_s && past);
        if away {
            (now.1, now.3, now.5) == (HeadsUpPhase::Leaving, -8, false)
                && step.said == Some(HeadsUpAction::Swiped(id))
        } else {
            (now.1, now.3, now.4, now.5) == (HeadsUpPhase::Holding, 0, Some(BANNER_HOLD), false)
                && step.said.is_none()
        }
    };
    let lost = was.1 == HeadsUpPhase::Dragging;
    let right = match touch {
        Touch::None | Touch::Hidden if lost => let_go(0.0),
        Touch::None | Touch::Hidden => {
            step.said.is_none() && now == (was.0, was.1, was.2, was.3, was.4, false, was.6)
        }
        Touch::Rest => {
            step.said.is_none() && now == (was.0, was.1, was.2, was.3, was.4, true, was.6)
        }
        Touch::Start(index) => {
            let to = step.y.0 + PULLS.get(index).copied().unwrap_or_default();
            let followed = if to > 0.0 {
                step.y.1 > 0.0 && step.y.1 < to
            } else if to < -HEIGHT {
                step.y.1 <= -HEIGHT
            } else {
                (step.y.1 - to).abs() < 1e-3
            };
            step.said.is_none() && now.1 == HeadsUpPhase::Dragging && now.5 && followed
        }
        Touch::Drag(_) => step.said.is_none() && now.1 == HeadsUpPhase::Dragging && now.5,
        Touch::Release(index) => let_go(FLINGS.get(index).copied().unwrap_or_default()),
        Touch::Click => {
            (now.1, now.3, now.5) == (HeadsUpPhase::Leaving, -8, false)
                && step.said == Some(HeadsUpAction::Tapped(id))
        }
    };
    if now.0 != was.0 || !right {
        return wrong;
    }
    Ok(())
}

/// A banner goes, given frames: with the finger lifted, and when it is kept off the screen.
fn banner_left_alone(
    clock: Clock,
    state: &Banner,
    tokens: &MotionTokens,
) -> Result<(), &'static str> {
    let mut alone = fork_banner(state);
    if alone.held == Held::Dragging {
        run_banner(
            clock,
            &mut alone,
            BannerOp::Frame(Asked::Nothing, Touch::Release(1)),
            tokens,
        );
    }
    let mut hidden = fork_banner(state);
    for _ in 0..SETTLE {
        run_banner(
            clock,
            &mut alone,
            BannerOp::Frame(Asked::Nothing, Touch::None),
            tokens,
        );
        run_banner(
            clock,
            &mut hidden,
            BannerOp::Frame(Asked::Nothing, Touch::Hidden),
            tokens,
        );
    }
    if alone.shown.visible().is_some() {
        return Err("a banner left alone goes");
    }
    if hidden.shown.visible().is_some() {
        return Err("a banner kept off the screen still goes");
    }
    Ok(())
}

fn banner_states(reduce: bool) -> Result<usize, String> {
    let (tokens, clock) = (tokens(reduce), Clock(Instant::now()));
    let first = Banner {
        shown: HeadsUp::new(HEIGHT),
        ms: 0,
        held: Held::No,
    };
    let mut seen = vec![banner_key(clock, &first)];
    let mut states = vec![first];
    let mut came_from: Way<BannerOp> = vec![None];
    let mut at = 0;
    while let Some(before) = states.get(at).map(fork_banner) {
        let was = up(clock, &before.shown, before.ms);
        banner_left_alone(clock, &before, &tokens)
            .map_err(|what| format!("{what}: {}", way_to(&came_from, at, BannerOp::Sleep)))?;
        for op in banner_ops(before.held) {
            let mut state = fork_banner(&before);
            let step = run_banner(clock, &mut state, op, &tokens);
            let now = up(clock, &state.shown, state.ms);
            if let BannerOp::Frame(asked, touch) = op {
                asked_was_done(was, asked, step.asked, &tokens)
                    .and_then(|()| tick_was_right(step.asked, step.ticked, step.frames))
                    .and_then(|()| finger_was_right(touch, &step, now, &tokens))
                    .and_then(|()| banner_well_formed(clock, &state))
                    .and_then(|()| says_what_it_was_told(&before.shown, asked, &state.shown))
                    .map_err(|what| format!("{what}: {}", way_to(&came_from, at, op)))?;
            }
            let key = banner_key(clock, &state);
            if !seen.contains(&key) {
                seen.push(key);
                states.push(state);
                came_from.push(Some((at, op)));
            }
        }
        at += 1;
    }
    Ok(states.len())
}

#[allow(clippy::print_stdout)]
fn banner(reduce: bool) {
    let states = banner_states(reduce);
    println!("{states:?} states, banner, reduce: {reduce}");
    assert!(states.is_ok(), "{states:?}");
}

#[test]
fn banner_reduced() {
    banner(true);
}

#[test]
fn banner_sprung() {
    banner(false);
}
