//! Every placement of a few icons, and every state the pages reach, on the production code.
//!
//! **Placement** is exhaustive within its bounds: every way [`ICONS`] icons can be declared and
//! overridden, on every grid up to two by two, goes through the real [`DesktopView::rebuild`] and
//! is held to a statement of where each icon belongs that shares no code with it.
//!
//! **Paging** is a breadth-first search: the real view goes from its first state through every
//! operation the shell asks of it — a frame's layout and finger, a tick, the page calls, a
//! rebuild — until no new state appears. The fingers, velocities and widths are the samples
//! listed in [`asked`]; a state is told apart by [`key`], which keeps the page position to an
//! eighth of a page. Within those the search is complete.

use super::{DesktopView, Metrics, MotionTokens, Rect};
use crate::config::{DesktopConfig, IconOverride, PageConfig};
use crate::screen::{screen_with, Cx, Decl, Registry, Screen};
use std::collections::HashSet;

struct Blank;

impl Screen for Blank {
    fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut Cx<'_>) {}
}

const IDS: [&str; 4] = ["a", "b", "c", "d"];

// ── Placement ────────────────────────────────────────────────────────────────

/// A cell asked for: `(page, column, row)`.
type Cell = (u8, u8, u8);

/// An override: its page, and the `(column, row)` where it pins one.
type Override = (u8, Option<(u8, u8)>);

/// The cells a declaration pins; the last is outside every grid searched.
const PINS: [Cell; 4] = [(0, 0, 0), (0, 1, 0), (1, 0, 0), (0, 2, 0)];
/// What `[[desktop.pages]]` says of an icon: the page, and the cell where it pins one.
const OVERRIDES: [Option<Override>; 4] = [
    None,
    Some((1, None)),
    Some((0, Some((0, 0)))),
    Some((1, Some((1, 1)))),
];

/// One icon as declared and configured.
#[derive(Debug, Clone, Copy)]
struct Asked {
    /// The declaration: 0 is no placement, 1 `.desktop()`, the rest `.desktop_at` a [`PINS`] cell.
    decl: usize,
    /// `.dock()`.
    dock: bool,
    /// The [`OVERRIDES`] entry.
    over: usize,
    /// Listed in `desktop.dock`.
    listed: bool,
}

const WAYS: usize = (2 + PINS.len()) * 2 * OVERRIDES.len() * 2;

fn way(index: usize) -> Asked {
    Asked {
        decl: index % 6,
        dock: (index / 6) % 2 == 1,
        over: (index / 12) % 4,
        listed: index / 48 == 1,
    }
}

fn registry(icons: &[Asked]) -> Registry {
    let mut registry = Registry::new();
    for (id, asked) in IDS.iter().zip(icons) {
        let mut decl = screen_with(*id, crate::once(|()| Blank)).icon(crate::icon::FOLDER);
        decl = match asked.decl {
            0 => decl,
            1 => decl.desktop(),
            pin => PINS
                .get(pin - 2)
                .map_or_else(|| unreachable!(), |(p, c, r)| decl.desktop_at(*p, *c, *r)),
        };
        if asked.dock {
            decl = decl.dock();
        }
        registry.add(Decl::Screen(decl));
    }
    registry
}

fn config(icons: &[Asked], columns: u8, rows: u8) -> DesktopConfig {
    let mut cfg = DesktopConfig {
        columns,
        rows,
        pages: vec![PageConfig::default(), PageConfig::default()],
        ..DesktopConfig::default()
    };
    // The list runs backwards, so its order is not the declarations'.
    for (id, asked) in IDS.iter().zip(icons).rev() {
        if asked.listed {
            cfg.dock.push((*id).to_owned());
        }
        if let Some((page, cell)) = OVERRIDES.get(asked.over).copied().flatten() {
            if let Some(page) = cfg.pages.get_mut(usize::from(page)) {
                page.icons.push(IconOverride {
                    id: (*id).to_owned(),
                    col: cell.map(|c| c.0),
                    row: cell.map(|c| c.1),
                    ..IconOverride::default()
                });
            }
        }
    }
    cfg
}

/// Where the grid holds `id`: `(page, column, row)`, once for each time it is there.
fn on_grid(view: &DesktopView, id: &str) -> Vec<Cell> {
    let mut found = Vec::new();
    for (index, page) in view.pages.iter().enumerate() {
        for (col, row, slot) in page.slots() {
            if slot.id == id {
                found.push((u8::try_from(index).unwrap_or(u8::MAX), col, row));
            }
        }
    }
    found
}

/// Whether what `rebuild` made of `icons` on a `columns` by `rows` grid is what was asked.
fn placed_as_asked(
    view: &DesktopView,
    icons: &[Asked],
    columns: u8,
    rows: u8,
) -> Result<(), &'static str> {
    let cells = usize::from(columns) * usize::from(rows);
    if view.pages.is_empty() || view.page_index >= view.pages.len() {
        return Err("the settled page exists");
    }
    // The dock: the list's order, then the declarations'.
    let docked = |asked: &Asked| asked.listed || asked.dock;
    let mut dock: Vec<&str> = Vec::new();
    for (id, asked) in IDS.iter().zip(icons).rev() {
        if asked.listed {
            dock.push(id);
        }
    }
    for (id, asked) in IDS.iter().zip(icons) {
        if asked.dock && !asked.listed {
            dock.push(id);
        }
    }
    if view
        .dock
        .slots
        .iter()
        .map(|slot| slot.id.as_str())
        .ne(dock.iter().copied())
    {
        return Err("the dock holds what was asked, in order");
    }
    // The grid: pinned cells go to the first to ask, the rest fill from their page on.
    let mut taken: Vec<Cell> = Vec::new();
    let mut expected = 0;
    for (id, asked) in IDS.iter().zip(icons) {
        let found = on_grid(view, id);
        let over = OVERRIDES.get(asked.over).copied().flatten();
        let wanted = over.is_some() || asked.decl != 0;
        if docked(asked) || !wanted {
            if !found.is_empty() {
                return Err("no icon is in two places");
            }
            continue;
        }
        expected += 1;
        let [at] = found.as_slice() else {
            return Err("every icon asked for is on the desktop once");
        };
        let pin = match over {
            Some((page, cell)) => cell.map(|(c, r)| (page, c, r)),
            None => PINS.get(asked.decl.wrapping_sub(2)).copied(),
        };
        let from = over.map_or(0, |(page, _)| page);
        if let Some(pin) = pin.filter(|pin| pin.1 < columns && pin.2 < rows && !taken.contains(pin))
        {
            taken.push(pin);
            if *at != pin {
                return Err("a pinned icon is in its cell");
            }
        } else {
            let full = |page: u8| {
                view.pages
                    .get(usize::from(page))
                    .is_some_and(|p| p.slots().count() == cells)
            };
            if at.0 < from || !(from..at.0).all(full) {
                return Err("an icon fills the first page with room, from its own page on");
            }
        }
    }
    let on_pages: usize = view.pages.iter().map(|page| page.slots().count()).sum();
    if on_pages != expected || view.records.len() != expected + dock.len() {
        return Err("nothing is on the desktop that was not asked for");
    }
    Ok(())
}

/// Every way to ask for `icons` icons, on every grid up to two by two.
fn placements(icons: usize) -> Result<usize, String> {
    let mut count = 0;
    let mut asked = vec![way(0); icons];
    for index in 0..WAYS.pow(u32::try_from(icons).unwrap_or(0)) {
        let mut rest = index;
        for slot in &mut asked {
            *slot = way(rest % WAYS);
            rest /= WAYS;
        }
        let registry = registry(&asked);
        for (columns, rows) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            let cfg = config(&asked, columns, rows);
            let mut view = DesktopView::from_config(&cfg);
            view.rebuild(&registry, &cfg);
            placed_as_asked(&view, &asked, columns, rows)
                .map_err(|what| format!("{what}: {asked:?} on {columns}x{rows}"))?;
            count += 1;
        }
    }
    Ok(count)
}

// ── Paging ───────────────────────────────────────────────────────────────────

/// The widths laid out, in icon cells: one, two and four columns of an automatic grid.
const WIDTHS: [f32; 3] = [1.4, 2.4, 4.4];
/// A frame at 60 Hz.
const FRAME: f32 = 1.0 / 60.0;
/// The ticks a spring is given to settle.
const SETTLE: usize = 900;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    /// A frame's `ui`: laid out at [`WIDTHS`]`[width]`, the finger down `dx` eighths of the
    /// width from where it pressed (`None` is up), at `vx` px/s.
    Ui {
        width: usize,
        dx: Option<i8>,
        vx: i16,
    },
    /// A frame's `ui` with the finger down outside the grid.
    Outside,
    Tick,
    SetPage(usize),
    SwipeTo(usize),
    /// The shell starting something of higher priority.
    Settle,
    /// The declarations changed: this many icons.
    Declare(usize),
}

struct State {
    view: Option<DesktopView>,
    icons: usize,
    came_from: Option<(usize, Op)>,
}

fn paging_config() -> DesktopConfig {
    DesktopConfig {
        columns: 0,
        rows: 1,
        ..DesktopConfig::default()
    }
}

fn declared(icons: usize) -> Registry {
    registry(&vec![way(1); icons])
}

fn fork(view: &DesktopView) -> DesktopView {
    let mut copy = DesktopView::from_config(&paging_config());
    copy.columns = view.columns;
    copy.rows = view.rows;
    copy.fitted = view.fitted;
    copy.entries.clone_from(&view.entries);
    copy.pages.clone_from(&view.pages);
    copy.dock = view.dock.clone();
    copy.page_index = view.page_index;
    copy.swipe = view.swipe;
    copy.drag = view.drag;
    copy.page_width = view.page_width;
    copy
}

fn rect(width: usize) -> Rect {
    let cell = Metrics::default().icon_cell;
    let cells = WIDTHS.get(width).copied().unwrap_or(1.0);
    Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(cells * cell, 2.0 * cell))
}

fn run(view: &mut DesktopView, icons: &mut usize, op: Op, tokens: &MotionTokens) {
    let metrics = Metrics::default();
    match op {
        Op::Ui { width, dx, vx } => {
            let rect = rect(width);
            let origin = egui::pos2(rect.center().x, 10.0);
            let raw = dx.map(|dx| {
                (
                    origin,
                    origin + egui::vec2(f32::from(dx) * rect.width() / 8.0, 0.0),
                )
            });
            view.page_frame(rect, &metrics, raw, f32::from(vx), tokens);
        }
        Op::Outside => {
            let rect = rect(0);
            let origin = egui::pos2(rect.center().x, rect.max.y + 50.0);
            view.page_frame(
                rect,
                &metrics,
                Some((origin, origin + egui::vec2(-90.0, 0.0))),
                0.0,
                tokens,
            );
        }
        Op::Tick => {
            view.tick(FRAME);
        }
        Op::SetPage(index) => view.set_page(index),
        Op::SwipeTo(index) => view.swipe_to(index, tokens),
        Op::Settle => view.settle_page(),
        Op::Declare(count) => {
            *icons = count;
            view.rebuild(&declared(count), &paging_config());
        }
    }
}

fn asked() -> Vec<Op> {
    let mut ops = vec![Op::Outside, Op::Tick, Op::Settle];
    for width in 0..WIDTHS.len() {
        for vx in [0, -900, 900, -20_000, 20_000] {
            ops.push(Op::Ui {
                width,
                dx: None,
                vx,
            });
        }
        for dx in [-20, -8, -5, -2, 0, 2, 5, 8, 20] {
            for vx in [0, -20_000, 20_000] {
                ops.push(Op::Ui {
                    width,
                    dx: Some(dx),
                    vx,
                });
            }
        }
    }
    for index in 0..=IDS.len() {
        ops.extend([Op::SetPage(index), Op::SwipeTo(index)]);
    }
    ops.extend((1..=IDS.len()).map(Op::Declare));
    ops
}

/// What a later operation reads, the page position to an eighth of a page.
#[allow(clippy::cast_possible_truncation)]
fn key(view: &DesktopView, icons: usize) -> (usize, [usize; 4], [bool; 4], [i32; 2]) {
    let swipe = view.swipe();
    (
        icons,
        [
            usize::from(view.columns),
            view.pages.len(),
            view.page_index,
            swipe.page(),
        ],
        [
            view.drag.origin.is_some(),
            view.drag.active,
            swipe.is_dragging(),
            swipe.is_animating(),
        ],
        [(swipe.pos() * 8.0).round() as i32, view.page_width as i32],
    )
}

fn at_rest(view: &DesktopView) -> bool {
    !view.swipe().is_dragging() && !view.swipe().is_animating()
}

/// Whether the settled page is drawn where it belongs.
fn shows(view: &DesktopView, page: usize) -> bool {
    view.swipe()
        .visible()
        .iter()
        .any(|(index, x)| *index == page && x.abs() < 0.5)
}

fn well_formed(view: &DesktopView) -> Result<(), &'static str> {
    let pages = view.pages.len();
    if view.page_index >= pages {
        return Err("the settled page exists");
    }
    if !view.swipe().is_dragging() && view.swipe().page() >= pages {
        return Err("the page heads for a page there is");
    }
    if !view
        .swipe()
        .visible()
        .iter()
        .any(|(index, _)| *index < pages)
    {
        return Err("a page is drawn");
    }
    if view.swipe().is_dragging() && !view.drag.active {
        return Err("a page is dragged only by a finger");
    }
    if at_rest(view) && !shows(view, view.page_index) {
        return Err("at rest the settled page is on show");
    }
    Ok(())
}

fn does_what_was_asked(
    before: &DesktopView,
    op: Op,
    after: &DesktopView,
    tokens: &MotionTokens,
) -> Result<(), &'static str> {
    let same_pages = after.pages.len() == before.pages.len()
        && after.page_width.to_bits() == before.page_width.to_bits();
    let last = after.pages.len().saturating_sub(1);
    match op {
        // The same finger the other way: the page is never further along than under this one,
        // and where either is between the first page and the last, it is behind.
        Op::Ui {
            width,
            dx: Some(dx),
            vx,
        } if dx > 0 && after.drag.active && same_pages => {
            let (mut other, mut icons) = (fork(before), 0);
            let mirrored = Op::Ui {
                width,
                dx: Some(-dx),
                vx,
            };
            run(&mut other, &mut icons, mirrored, tokens);
            let (right, left) = (after.swipe().pos(), other.swipe().pos());
            let between = |pos: f32| pos > 0.0 && pos < last as f32;
            if other.drag.active
                && (right > left || (right >= left && (between(right) || between(left))))
            {
                return Err("a dragged page follows the finger");
            }
        }
        // Far faster than any threshold: the page it heads for is the next one that way, or the end.
        Op::Ui { dx: None, vx, .. } if before.drag.active && same_pages && vx.abs() >= 20_000 => {
            let (from, to) = (before.swipe().pos(), after.swipe().page());
            let turned = if vx < 0 {
                to as f32 > from || to == last
            } else {
                (to as f32) < from || to == 0
            };
            if !turned {
                return Err("a fling turns the page its way");
            }
        }
        _ => {}
    }
    match op {
        Op::SetPage(index) if index < before.pages.len() => {
            if after.page_index != index || !shows(after, index) {
                return Err("the page asked for is the page shown");
            }
        }
        // A press that began outside the grid; one under way keeps where it began.
        Op::Outside if before.drag.origin.is_some() => {}
        Op::SetPage(_) | Op::Outside => {
            if after.page_index != before.page_index
                || after.swipe().page() != before.swipe().page()
            {
                return Err("what cannot turn the page leaves it");
            }
        }
        // A4: a release moves one page at most.
        Op::Ui { dx: None, .. }
            if before.drag.active
                && after.pages.len() == before.pages.len()
                && (after.swipe().page() as f32 - before.swipe().pos()).abs() > 1.2 =>
        {
            return Err("a release moves one page at most");
        }
        _ => {}
    }
    Ok(())
}

/// From here, with the finger up, every page there is can be gone to and comes to rest on show.
fn every_page_is_reached(view: &DesktopView, tokens: &MotionTokens) -> Result<(), &'static str> {
    for page in 0..view.pages.len() {
        let mut view = fork(view);
        let mut icons = 0;
        let width = WIDTHS
            .iter()
            .position(|w| (rect_width(*w) - view.page_width).abs() < 1.0);
        run(
            &mut view,
            &mut icons,
            Op::Ui {
                width: width.unwrap_or(0),
                dx: None,
                vx: 0,
            },
            tokens,
        );
        view.swipe_to(page, tokens);
        let mut ticks = 0;
        while view.tick(FRAME) {
            ticks += 1;
            if ticks > SETTLE {
                return Err("the page comes to rest");
            }
        }
        if view.page_index != page || !at_rest(&view) || !shows(&view, page) {
            return Err("every page can be gone to");
        }
    }
    Ok(())
}

fn rect_width(cells: f32) -> f32 {
    cells * Metrics::default().icon_cell
}

fn search(tokens: &MotionTokens) -> Result<usize, String> {
    let mut first = DesktopView::from_config(&paging_config());
    first.rebuild(&declared(IDS.len()), &paging_config());
    let mut seen = HashSet::from([key(&first, IDS.len())]);
    let mut states = vec![State {
        view: Some(first),
        icons: IDS.len(),
        came_from: None,
    }];
    let ops = asked();
    let mut at = 0;
    while let Some((before, icons)) = states
        .get_mut(at)
        .and_then(|state| state.view.take().map(|view| (view, state.icons)))
    {
        for op in &ops {
            let (mut view, mut icons) = (fork(&before), icons);
            run(&mut view, &mut icons, *op, tokens);
            well_formed(&view)
                .and_then(|()| does_what_was_asked(&before, *op, &view, tokens))
                .and_then(|()| every_page_is_reached(&view, tokens))
                .map_err(|what| format!("{what}: {}", way_to(&states, at, *op)))?;
            if seen.insert(key(&view, icons)) {
                states.push(State {
                    view: Some(view),
                    icons,
                    came_from: Some((at, *op)),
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
fn pages(reduce: bool) {
    let tokens = MotionTokens {
        reduce,
        ..MotionTokens::default()
    };
    let states = search(&tokens);
    println!("{states:?} states, pages, reduce: {reduce}");
    assert!(states.is_ok(), "{states:?}");
}

#[allow(clippy::print_stdout)]
fn icons(count: usize) {
    let placed = placements(count);
    println!("{placed:?} states, {count} icons placed");
    assert!(placed.is_ok(), "{placed:?}");
}

#[test]
fn two_icons() {
    icons(2);
}

#[test]
fn pages_reduced() {
    pages(true);
}

/// Minutes unoptimized: `verification/workspace_states.py` runs these two optimized.
#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn three_icons() {
    icons(3);
}

#[test]
#[ignore = "run optimized by verification/workspace_states.py"]
fn pages_sprung() {
    pages(false);
}
