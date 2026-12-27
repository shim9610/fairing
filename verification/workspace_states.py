#!/usr/bin/env python3
"""Search every state the workspace, the desktop and the notifications reach within their bounds, on
the production code.

`workspace/reachable.rs` holds the workspace's search, with three screens alive,
`desktop/reachable.rs` the desktop's: three icons placed every way, and the pages, and
`notify/reachable.rs` the notification centre's, the toast queue's and the heads-up banner's;
`tests/m7_notify_fixes.rs` runs every history of five asks through the shell that joins those
three to the shade. This runs them optimized, then puts one defect at a time into a copy of the
crate and requires a search to refuse each. Name modules to run only those.
"""
import os
import re
import sys
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'target/assurance/workspace-states'
SOURCE = 'crates/fairing/src/'

# Each defect, and what the search must say of it.
CONTROLS = [
    ('revoked-swipe-stays-drawn', 'workspace/lifecycle.rs', '                | StackTransition::DraggingBack { outgoing: Some(out), .. } if rule', '                    if rule', 'a revoked screen is off the glass'),
    ('revoked-fade-stays-drawn', 'workspace/lifecycle.rs', '            || self.clearing.iter().any(|v| rule.matches(v))\n', '', 'a revoked screen is off the glass'),
    ('finish-pops-another-screen', 'workspace/lifecycle.rs', '            if on_top(self) {\n                return', '            if true {\n                return', 'exactly what was asked to end ends'),
    ('launch-lost-to-a-leaving-pane', 'workspace/lifecycle.rs', '        self.settle_split();\n        self.finish_swap();\n        let from_home', '        self.finish_swap();\n        let from_home', 'what was launched is on show'),
    ('eviction-cuts-the-motion', 'workspace/split_flow.rs', 'all(|pane| self.task_of_pane(pane).is_some());', 'all(|pane| self.panes[pane].task.is_some());', 'memory policy leaves the motion alone'),
    ('unsplit-on-the-way-home', 'workspace/split_flow.rs', '        if self.split.is_none() {\n            return true;\n        }\n', '', 'the focus is on a pane'),
    ('focus-past-the-last-pane', 'workspace/split_flow.rs', '        if pane < self.panes.len() {\n            self.focus = pane;\n        }\n', '        self.focus = pane;\n', 'the focus is on a pane'),
    ('one-task-in-two-panes', 'workspace/split_flow.rs', '|| self.pane_task_index() == Some(task) {\n            return false;', '{\n            return false;', 'no task is in two panes'),
    ('cut-short-pane-never-resumed', 'workspace/split_flow.rs', '        if entering {\n', '        if false {\n', 'a screen on show is resumed'),
    ('covered-screen-resumed', 'workspace/mod.rs', 'if self.covered || self.overview.is_some() {', 'if self.overview.is_some() {', 'a covered screen is paused'),
    ('background-screen-not-stopped', 'workspace/instance.rs', 'match self.pending.iter().rev().find(|e| is_visibility(e)) {', 'match self.pending.front().filter(|_| false) {', 'a screen out of sight is stopped'),
    ('panes-point-past-a-removed-task', 'workspace/split_flow.rs', 'Some(i) if i > index => Some(i.saturating_sub(1)),', 'Some(i) if i > index => Some(i),', 'a screen out of sight is stopped'),
    ('ended-task-not-destroyed', 'workspace/lifecycle.rs', '            if let Some(task) = self.closing_task.take() {\n                self.bury_task(task);\n            }\n', '            self.closing_task = None;\n', 'a screen on its way out is not lost'),
    ('swipe-under-a-slide', 'workspace/gestures.rs', '            || self.lift.is_some()\n            || self.switch.is_some()\n            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', '            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', 'no task is empty'),
    ('buried-screen-told-paused', 'workspace/lifecycle.rs', '    pub(super) fn bury(&mut self, mut instance: Instance) {\n        instance.queue(Lifecycle::Destroyed);\n', '    pub(super) fn bury(&mut self, mut instance: Instance) {\n        instance.queue(Lifecycle::Paused);\n', 'a buried screen is told `Destroyed`, last and once'),
    ('lift-under-the-cards', 'workspace/gestures.rs', '        if self.view != WorkspaceView::Tasks\n            || self.overview.is_some()\n            || self.lift.is_some()\n', '        if self.view != WorkspaceView::Tasks\n            || self.lift.is_some()\n', 'a lift is over a task'),
    ('id-of-a-screen-still-leaving-given-again', 'workspace/mod.rs', '        let id = InstanceId(self.next_id);\n        self.next_id = self.next_id.wrapping_add(1);\n        id\n', '        // One past the highest id alive.\n        let live = self.tasks.iter().flat_map(Task::iter).map(|i| i.id().0).max();\n        InstanceId(live.map_or(self.next_id, |id| id + 1))\n', 'a live screen is not on its way out'),
    ('home-leaves-two-panes', 'workspace/lifecycle.rs', '                self.panes.truncate(1);\n                if let Some(pane) = self.panes.first_mut() {', '                if let Some(pane) = self.panes.first_mut() {', 'a pane per half'),
    ('closed-task-stays-in-its-pane', 'workspace/lifecycle.rs', '            return false;\n        };\n        self.shift_panes_after_remove(index);\n', '            return false;\n        };\n', 'a pane shows a live task'),
    ('closed-screens-not-buried', 'workspace/lifecycle.rs', '        for instance in buried {\n            self.bury(instance);\n        }\n', '', 'a screen that ends is buried or on its way out'),
    ('slide-in-a-split', 'workspace/gestures.rs', '        if self.view != WorkspaceView::Tasks\n            || self.split.is_some()\n            || self.overview.is_some()\n', '        if self.view != WorkspaceView::Tasks\n            || self.overview.is_some()\n', 'a slide leaves the task on show'),
    ('closed-task-outlives-the-way-home', 'workspace/lifecycle.rs', '            if let Some(task) = self.closing_task.take() {\n                self.bury_task(task);\n            }\n', '', 'a task closes only on the way home'),
    ('pane-gone-its-task-not-buried', 'workspace/split_flow.rs', '        if let Some(task) = self.leaving_task.take() {\n            self.bury_task(task);\n        } else if let Some(task) = pane\n', '        if let Some(task) = pane\n', 'a task leaves only with its pane'),
    ('home-keeps-the-task-in-its-pane', 'workspace/lifecycle.rs', '            self.set_pane_task(None);\n            if let Some(task) = self.closing_task.take() {', '            if let Some(task) = self.closing_task.take() {', 'at home no pane has a task'),
    ('emptied-pane-keeps-its-half', 'workspace/lifecycle.rs', '        // A pane whose task has gone takes the split with it: the other pane fills the content.\n        self.collapse_to_live_pane();\n', '', 'both halves show a task'),
    ('home-from-the-cards-stays', 'workspace/lifecycle.rs', '            self.drop_overview();\n            if self.view == WorkspaceView::Tasks {\n                self.view = WorkspaceView::Home;\n                self.finish_home(true);\n            }\n            return;', '            self.drop_overview();\n            return;', 'home is home'),
    ('last-task-gone-view-stays', 'workspace/lifecycle.rs', '        if self.view == WorkspaceView::Tasks && self.active_task().is_none() {\n            // The active task has gone entirely — home, with no animation.\n            self.view = WorkspaceView::Home;\n            self.origin = None;\n            self.finish_home(true);\n        }\n', '', 'the Tasks view has a task'),
    ('tapped-card-not-brought-forward', 'workspace/overview_flow.rs', '        }\n        self.resume_task(index, None, tokens);\n    }\n}\n', '        }\n    }\n}\n', 'the card tapped is on show'),
    ('focus-stays-on-a-leaving-pane', 'workspace/split_flow.rs', '        self.start_leaving(leaving, tokens);\n        true\n', '        self.start_leaving(leaving, tokens);\n        self.focus = leaving.min(self.panes.len() - 1);\n        true\n', 'the focus is not on a pane that leaves'),
    ('unsplit-keeps-the-other-pane', 'workspace/split_flow.rs', '        let leaving = 1 - keep;\n', '        let leaving = keep;\n', 'the pane kept fills the content'),
    ('press-ignored-while-something-moves', 'workspace/split_flow.rs', '        if pane == self.focus || pane >= self.panes.len() {\n            return;\n        }\n        self.settle();\n', '        if pane == self.focus || pane >= self.panes.len() || self.blocks_input() {\n            return;\n        }\n        self.settle();\n', 'the pane pressed has the focus'),
    ('opened-beside-lands-in-the-same-pane', 'workspace/split_flow.rs', '        if self.split.is_some() {\n            self.focus = 1usize.saturating_sub(self.focus);\n            self.open(instance, None, tokens);', '        if self.split.is_some() {\n            self.open(instance, None, tokens);', 'what a screen opened is on show'),
    ('held-swipe-put-back-on-another-screen', 'workspace/split_flow.rs', '            && top == held.top\n', '', 'a swipe carries on only on the screen it held'),
]

# What every step from every state of up to six screens must say of each defect.
STEPS = ('every_step_from_every_state', 'every_step_from_every_state_reduced')
STEP_CONTROLS = [
    ('card-tapped-found-before-the-thrown-one-goes', 'workspace/overview_flow.rs', '        self.settle();\n        self.end_thrown();\n        let Some(index) = self.task_by_key(key) else {\n            return;\n        };\n', '        self.settle();\n        let Some(index) = self.task_by_key(key) else {\n            return;\n        };\n        self.end_thrown();\n', 'the card tapped is on show'),
    ('card-tapped-while-a-screen-ends-under-it', 'workspace/overview_flow.rs', '        self.settle();\n        self.end_thrown();\n', '        self.end_thrown();\n', 'each screen has heard where it stands'),
    ('home-from-the-cards-leaves-a-pop-behind', 'workspace/lifecycle.rs', '            self.settle();\n            self.drop_overview();\n', '            self.drop_overview();\n', 'nothing slides over the desktop'),
    ('task-renamed-when-its-first-screen-ends', 'workspace/task.rs', '        self.key\n', '        self.stack.first().map_or(self.key, Instance::id)\n', 'a slide leaves the task on show'),
    ('thrown-card-lost-with-the-cards', 'workspace/overview_flow.rs', '        self.end_thrown();\n        self.overview = None;', '        self.overview = None;', 'exactly what was asked to end ends'),
    ('thrown-card-goes-at-once', 'workspace/overview.rs', '        let _ = self.scroll.tick(dt);\n', '        let _ = self.scroll.tick(dt);\n        ticked.thrown = ticked.thrown.or(self.take_thrown());\n', 'a card thrown away flies until it is out of sight'),
    ('home-with-a-swap-under-way', 'workspace/lifecycle.rs', '        self.finish_swap();\n        self.drop_gestures();\n        // Split', '        self.drop_gestures();\n        // Split', 'a swap has the whole content'),
    ('task-brought-back-while-a-swap-leaves-it', 'workspace/lifecycle.rs', '        self.finish_swap();\n        let from_home', '        let from_home', 'a swap leaves another task'),
    ('removed-screen-still-swapped-out', 'workspace/lifecycle.rs', 'CloseRule::Revoked(_) | CloseRule::Decl(_))', 'CloseRule::Revoked(_))', 'a revoked screen is off the glass'),
    ('swap-comes-to-the-wrong-task', 'workspace/swap.rs', '            SwapTarget::Task(index) => index,\n            SwapTarget::New', '            SwapTarget::Task(index) => index.saturating_sub(1),\n            SwapTarget::New', 'the destination is on show'),
    ('slide-to-the-task-it-leaves', 'workspace/gestures.rs', '            order.retain(|&i| i != current);\n', '', 'another task slides in'),
    ('home-reached-with-the-way-out-still-moving', 'workspace/lifecycle.rs', '        self.home.finish();\n        self.layers_dirty', '        self.layers_dirty', 'a step leads to one of the states'),
    ('way-home-runs-as-an-opening', 'workspace/lifecycle.rs', '    pub(super) fn start_home_close(&mut self, icon_rect: Option<Rect>, tokens: &MotionTokens) {\n        if tokens.reduce {\n            self.finish_home(true);\n        } else {\n            self.home.close(icon_rect, tokens.home_close);', '    pub(super) fn start_home_close(&mut self, icon_rect: Option<Rect>, tokens: &MotionTokens) {\n        if tokens.reduce {\n            self.finish_home(true);\n        } else {\n            self.home.open(icon_rect, tokens.home_close);', 'home opens over a task'),
    ('home-with-a-pane-still-moving', 'workspace/lifecycle.rs', '        self.settle_split();\n        self.finish_swap();\n        self.drop_gestures();', '        self.finish_swap();\n        self.drop_gestures();', 'nothing else moves on the way home or from it'),
    ('lift-over-a-motion', 'workspace/gestures.rs', '            || self.is_animating()\n            || self.active_task().is_none()', '            || self.active_task().is_none()', 'one motion at a time over a task'),
    ('cards-over-a-push', 'workspace/overview_flow.rs', '            return;\n        }\n        self.settle();\n        let over_tasks', '            return;\n        }\n        self.drop_gestures();\n        let over_tasks', 'only a screen that ends moves under the cards'),
    ('swipe-with-nothing-under-it', 'workspace/gestures.rs', '        if task.len() < 2 {\n            return false;\n        }\n', '', 'there is a screen under the one that slides'),
    ('slide-through-to-nothing', 'workspace/gesture_nav.rs', 'through && self.side(sign).is_some()', 'through', 'a step leads to one of the states'),
    ('run-of-slides-ends-the-slide', 'workspace/gestures.rs', '        self.quick = None;\n', '        self.quick = None;\n        self.switch = None;\n', 'what moves nothing leaves the state alone'),
    ('workspace-starts-in-a-task', 'workspace/mod.rs', '            view: WorkspaceView::Home,\n            tasks: Vec::new(),', '            view: WorkspaceView::Tasks,\n            tasks: Vec::new(),', 'the first state is one of them'),
    ('return-of-the-cards-not-told', 'workspace/overview.rs', '        self.returning\n    }', '        false\n    }', 'a workspace stands as it was put'),
    ('split-ended-past-its-panes', 'workspace/split_flow.rs', '        let kept = self.panes.get(self.focus).copied();', '        let kept = Some(self.panes[self.focus + 1]);', 'a step ends'),
]

DESKTOP = (('two_icons', 'pages_reduced', 'three_icons', 'pages_sprung'),)
DESKTOP_CONTROLS = [
    ('page-left-past-the-last', 'desktop/swipe.rs', 'if !self.pos.is_dragging() && self.pos.target() > max * self.width {', 'if false {', 'the page heads for a page there is'),
    ('settled-page-past-the-last', 'desktop/page_state.rs', '        *page_index = (*page_index).min(pages.len().saturating_sub(1));\n', '', 'the settled page exists'),
    ('page-set-past-the-last', 'desktop/page_state.rs', 'if index < self.pages.len() {\n            self.page_index = index;', 'if true {\n            self.page_index = index;', 'the settled page exists'),
    ('fling-past-the-end', 'desktop/swipe.rs', '        .max(0.0)\n        .min(max);\n        self.spring = tokens.spring;', '        .max(0.0);\n        self.spring = tokens.spring;', 'the settled page exists'),
    ('spring-never-lands', 'desktop/page_state.rs', 'if !moving && !self.swipe.is_dragging() {', 'if false {', 'every page can be gone to'),
    ('docked-icon-also-on-the-grid', 'desktop/page_state.rs', 'dock.push(entry.slot.clone()) {\n                entry.placed = true;\n            }', 'dock.push(entry.slot.clone()) {\n            }', 'no icon is in two places'),
    ('full-desktop-drops-an-icon', 'desktop/mod.rs', '    pages.push(Page::new(columns, rows));\n    let last = pages.len().saturating_sub(1);', '    let last = pages.len().saturating_sub(1);', 'every icon asked for is on the desktop once'),
    ('pinned-icon-overwrites', 'desktop/mod.rs', 'Some(cell) if cell.is_none() => {', 'Some(cell) => {', 'every icon asked for is on the desktop once'),
    ('free-cell-read-sideways', 'desktop/mod.rs', '        Some((col, row))\n    }\n\n    /// Place.', '        Some((row, col))\n    }\n\n    /// Place.', 'every icon asked for is on the desktop once'),
    ('taken-cell-loses-the-icon', 'desktop/page_state.rs', '            if put {\n                entry.placed = true;\n            } else {', '            entry.placed = true;\n            if !put {', 'every icon asked for is on the desktop once'),
    ('page-hint-ignored', 'desktop/page_state.rs', 'entry.page_hint.unwrap_or(0),', '0,', 'an icon fills the first page with room, from its own page on'),
    ('pinned-icon-read-sideways', 'desktop/page_state.rs', 'page.put(p.col, p.row, entry.slot.clone())', 'page.put(p.row, p.col, entry.slot.clone())', 'a pinned icon is in its cell'),
    ('docked-icon-has-no-record', 'desktop/page_state.rs', '            .chain(dock.slots.iter())\n', '', 'nothing is on the desktop that was not asked for'),
    ('last-page-cannot-be-set', 'desktop/page_state.rs', 'if index < self.pages.len() {\n            self.page_index = index;', 'if index + 1 < self.pages.len() {\n            self.page_index = index;', 'the page asked for is the page shown'),
    ('settle-forgets-the-page', 'desktop/page_state.rs', '        self.swipe.snap(page);\n        self.page_index = page;\n', '        self.swipe.snap(page);\n', 'at rest the settled page is on show'),
    ('release-skips-a-page', 'desktop/swipe.rs', '                from + 1.0\n', '                from + 2.0\n', 'a release moves one page at most'),
    ('press-off-the-grid-turns-the-page', 'desktop/page_state.rs', ' && self.pages.len() > 1 && grid.contains(origin) {', ' && self.pages.len() > 1 {', 'what cannot turn the page leaves it'),
    ('lifted-finger-keeps-the-page', 'desktop/page_state.rs', '            if self.drag.active {\n                let target = self.swipe.release', '            if false {\n                let target = self.swipe.release', 'a page is dragged only by a finger'),
    ('spring-never-rests', 'desktop/swipe.rs', '        self.pos.tick(dt)\n', '        self.pos.tick(dt);\n        true\n', 'the page comes to rest'),
    ('dock-list-order-ignored', 'desktop/mod.rs', 'Some(entry) => entry.dock_order = Some(order),', 'Some(entry) => entry.dock_order = Some(0),', 'the dock holds what was asked, in order'),
    ('fling-ignored', 'desktop/swipe.rs', '        let target = if vx.abs() > tokens.fling_px_s {', '        let target = if vx.abs() > f32::INFINITY {', 'a fling turns the page its way'),
    ('drag-inverted', 'desktop/swipe.rs', '        self.pos.drag(-dx, -vx);', '        self.pos.drag(dx, vx);', 'a dragged page follows the finger'),
    ('rebuild-leaves-the-page-where-it-was', 'desktop/page_state.rs', '        self.swipe.configure(self.pages.len(), self.swipe_width());\n        self.swipe\n            .snap(self.page_index.min(self.pages.len().saturating_sub(1)));\n', '        self.swipe.configure(self.pages.len(), self.swipe_width());\n', 'a page is drawn'),
]


# The centre, the toasts and the banner: a defect for every statement their searches check.
NOTIFY = ('center', 'toasts_reduced', 'toasts_tweened', 'banner_reduced', 'banner_sprung')
NOTIFY_CONTROLS = [
    ('centre-holds-one-too-many', 'notify/center.rs', 'max_items.min(65_536)\n', 'max_items.min(65_536) + 1\n', 'the centre holds no more than its cap'),
    ('same-id-held-twice', 'notify/center.rs', 'if let Some(index) = self.items.iter().position(|n| n.id == notification.id) {', 'if let Some(index) = self.items.iter().position(|_| false) {', 'no notification is held twice'),
    ('unread-counts-what-is-held', 'notify/center.rs', '    pub fn unread(&self) -> usize {\n        self.unread.len()', '    pub fn unread(&self) -> usize {\n        self.items.len()', 'only a notification that is held is unread, once'),
    ('evicted-row-stays-unread', 'notify/center.rs', 'take_at(&mut self.items, index)) {\n            self.unread.retain(|id| *id != removed.id);\n        }', 'take_at(&mut self.items, index)) {\n            drop(removed);\n        }', 'only a notification that is held is unread, once'),
    ('last-group-left-out', 'notify/center.rs', '            .filter_map(|chunk| Some((chunk.first()?.source.as_str(), chunk)))', '            .filter_map(|chunk| Some((chunk.first()?.source.as_str(), chunk)))\n            .skip(1)', 'the groups are the rows, in order'),
    ('sourceless-rows-grouped', 'notify/center.rs', '.chunk_by(|a, b| !a.source.is_empty() && a.source == b.source)', '.chunk_by(|a, b| a.source == b.source)', "a source's notifications are one group"),
    ('persistent-row-not-found', 'notify/center.rs', 'self.items.iter().find(|n| n.id == id)', 'self.items.iter().find(|n| n.id == id && !n.persistent)', 'a notification that is held is found'),
    ('group-not-brought-forward', 'notify/center.rs', '                    prefix.rotate_right(end.saturating_sub(start).min(prefix.len()));\n', '', "a source's notifications are one group"),
    ('persistent-row-dismissed', 'notify/center.rs', 'Some(pos) if !self.items.get(pos).is_some_and(|n| n.persistent) => {', 'Some(pos) => {', 'the centre does what was asked of it'),
    ('full-centre-evicts-a-persistent-row', 'notify/center.rs', 'let Some(index) = self.items.iter().rposition(|n| !n.persistent) else {\n                return Err', 'let Some(index) = self.items.iter().rposition(|_| true) else {\n                return Err', 'the centre does what was asked of it'),
    ('clear-all-keeps-the-unread-count', 'notify/center.rs', '        self.items.retain(|n| n.persistent);\n        self.unread.clear();', '        self.items.retain(|n| n.persistent);\n        self.unread.retain(|id| self.items.iter().any(|n| n.id == *id));', 'the centre does what was asked of it'),
    ('toast-over-the-places', 'notify/toast.rs', 'for _ in self.visible.len()..self.max_visible {', 'for _ in self.visible.len()..=self.max_visible {', 'no more toasts are up than there are places'),
    ('toast-over-the-queue', 'notify/toast.rs', 'if self.queue.len() >= self.pending_capacity\n', 'if self.queue.len() > self.pending_capacity\n', 'no more toasts wait than the queue holds'),
    ('same-toast-waits-twice', 'notify/toast.rs', '            .any(|item| item.text == toast.text && item.level == toast.level)\n        {\n            return Ok(());', '            .any(|_| false)\n        {\n            return Ok(());', 'the same toast is not there twice'),
    ('lift-counted-from-the-front', 'notify/toast.rs', 'let later =\n                u16::try_from(count.saturating_sub(1).saturating_sub(index)).unwrap_or(u16::MAX);', 'let later = u16::try_from(index).unwrap_or(u16::MAX);', 'a toast is lifted by each one after it'),
    ('last-toast-to-wait-comes-up-first', 'notify/toast.rs', 'let Some(toast) = self.queue.pop_front() else {', 'let Some(toast) = self.queue.pop_back() else {', 'the toasts that wait come up in their order, as places allow'),
    ('keep-latest-drops-the-newest', 'notify/toast.rs', '        if self.queue.pop_front().is_none() {', '        if self.queue.pop_back().is_none() {', 'the toasts that wait come up in their order, as places allow'),
    ('holding-toast-swept-away', 'notify/toast.rs', '.retain(|item| item.phase != ToastPhase::Leaving || item.t.is_animating());', '.retain(|item| item.t.is_animating());', 'a toast goes only when its time is up or it was tapped'),
    ('pushed-again-keeps-the-old-hold', 'notify/toast.rs', '            item.until = now.checked_add(duration);\n', '', 'a toast pushed again starts its hold over'),
    ('toast-outstays-its-hold', 'notify/toast.rs', 'ToastPhase::Holding if item.until.is_some_and(|until| now >= until) => {', 'ToastPhase::Holding if item.until.is_some_and(|until| now > until) => {', 'a toast whose time is up leaves'),
    ('toast-comes-up-without-its-hold', 'notify/toast.rs', '                    .and_then(|t| t.checked_add(duration)),\n', '                    .and_then(Some),\n', 'a toast that comes up is the next that waited, with its whole hold'),
    ('tapped-toast-stays', 'notify/toast.rs', '            item.phase = ToastPhase::Leaving;\n            item.t.to(0.0, tokens.toast_out);\n        }\n    }\n\n    /// The toasts on screen', '            item.t.to(0.0, tokens.toast_out);\n        }\n    }\n\n    /// The toasts on screen', 'a tapped toast leaves, and no other'),
    ('leaving-toast-never-removed', 'notify/toast.rs', '.retain(|item| item.phase != ToastPhase::Leaving || item.t.is_animating());', '.retain(|_| true);', 'every toast comes up, and a timed one goes'),
    ('tapped-toast-asks-for-no-frame', 'notify/toast.rs', ' || i.lift.is_animating() || i.phase == ToastPhase::Leaving', ' || i.lift.is_animating()', 'a sleep until what is due misses nothing'),
    ('banner-shown-without-its-hold', 'notify/heads_up.rs', '            .and_then(|t| t.checked_add(tokens.heads_up_hold));\n', ';\n', 'a notification shown comes down from the top with its whole hold'),
    ('shade-leaves-the-banner-up', 'notify/heads_up.rs', '    pub(crate) fn absorb(&mut self) {\n        self.current = None;\n', '    pub(crate) fn absorb(&mut self) {\n', 'an absorbed banner is gone'),
    ('dismissed-banner-keeps-the-finger', 'notify/heads_up.rs', '            b.phase = HeadsUpPhase::Leaving;\n            b.pressed = false;\n            b.y.to(-h, tokens.heads_up_out);', '            b.phase = HeadsUpPhase::Leaving;\n            b.y.to(-h, tokens.heads_up_out);', 'a dismissed banner leaves'),
    ('update-lifts-the-finger', 'notify/heads_up.rs', '        banner.pressed = pressed;\n', '', 'an update, or nothing, leaves the banner as it is'),
    ('hold-runs-under-a-finger', 'notify/heads_up.rs', 'HeadsUpPhase::Holding if b.pressed => {', 'HeadsUpPhase::Holding if false => {', 'a tick runs the hold down unless a finger rests on it, and leaves when it is out'),
    ('banner-outstays-its-hold', 'notify/heads_up.rs', 'HeadsUpPhase::Holding if b.until.is_some_and(|at| now >= at) => {', 'HeadsUpPhase::Holding if b.until.is_some_and(|at| now > at) => {', 'a tick runs the hold down unless a finger rests on it, and leaves when it is out'),
    ('resting-banner-swept-away', 'notify/heads_up.rs', 'HeadsUpPhase::Leaving if !was_moving => {', '_ if !was_moving => {', 'a banner goes only by leaving'),
    ('release-ignores-the-fling', 'notify/heads_up.rs', 'if rule.confirm(progress, -vy) {', 'if rule.confirm(progress, 0.0) {', 'the finger does to the banner what it did'),
    ('tap-does-not-dismiss', 'notify/heads_up.rs', '        if clicked {\n            self.dismiss(tokens);\n', '        if clicked {\n', 'the finger does to the banner what it did'),
    ('resting-finger-not-seen', 'notify/heads_up.rs', '        banner.pressed = down;\n', '        banner.pressed = false;\n', 'the finger does to the banner what it did'),
    ('drag-down-not-held-back', 'notify/heads_up.rs', '    max: 16.0,\n', '    max: 160.0,\n', 'a dragged banner is between off the top and its rest, the rubber band aside'),
    ('returned-banner-stays-where-dropped', 'notify/heads_up.rs', '            if reduce {\n                b.y.snap(0.0);\n            } else {', '            if reduce {\n            } else {', 'the finger does to the banner what it did'),
    ('timed-out-banner-heads-nowhere', 'notify/heads_up.rs', '                b.phase = HeadsUpPhase::Leaving;\n                b.y.to(-h, out);\n', '                b.phase = HeadsUpPhase::Leaving;\n', 'a banner heads for its rest, or off the top when it leaves'),
    ('held-banner-is-the-one-on-a-clock', 'notify/heads_up.rs', '.filter(|b| b.phase == HeadsUpPhase::Holding && !b.pressed)', '.filter(|b| b.phase == HeadsUpPhase::Holding && b.pressed)', 'a banner no finger is on is moving or on its clock'),
    ('leaving-banner-never-removed', 'notify/heads_up.rs', '            HeadsUpPhase::Leaving if !was_moving => {\n                self.current = None;\n', '            HeadsUpPhase::Leaving if !was_moving => {\n', 'a banner left alone goes'),
    ('drag-lost-off-the-screen', 'notify/heads_up.rs', 'released.or(lost.then_some(0.0))', 'released', 'a banner kept off the screen still goes'),
    ('update-changes-nothing', 'notify/heads_up.rs', '        let Some(banner) = self.current.as_mut().filter(|b| b.id == notification.id) else {\n            return;\n        };\n        let (rect, pressed, needed)', '        let Some(banner) = self.current.as_mut().filter(|b| b.id != notification.id) else {\n            return;\n        };\n        let (rect, pressed, needed)', 'the banner says what it was last shown or told'),
    ('update-is-dropped', 'notify/heads_up.rs', '        let Some(banner) = self.current.as_mut().filter(|b| b.id == notification.id) else {\n            return;\n        };\n        let (rect, pressed, needed)', '        let Some(banner) = self.current.as_mut().filter(|_| false) else {\n            return;\n        };\n        let (rect, pressed, needed)', 'the banner says what it was last shown or told'),
]

# The shell that joins them to the shade: every history of three asks reaches each defect.
SHELL = ('histories::every_history_of_three_asks_keeps_the_centre_the_banner_and_the_shade_together',)
SHELL_CONTROLS = [
    ('dismissed-notification-keeps-its-banner', 'shell/render.rs', '        if self.heads_up.visible() == Some(id) {\n            self.heads_up.dismiss(&self.theme.motion);\n        }\n        self.events.push(ShellEvent::NotificationDismissed(id));', '        self.events.push(ShellEvent::NotificationDismissed(id));', 'a banner is up for a notification that is not held'),
    ('shade-opens-over-the-banner', 'shell/render.rs', '                self.notifications.mark_seen();\n                self.heads_up.absorb();\n', '                self.notifications.mark_seen();\n', 'a banner is up under the shade'),
    ('banner-shown-under-the-shade', 'shell/mod.rs', 'if self.config.notify.heads_up && self.overlay.is_closed() {', 'if self.config.notify.heads_up {', 'a banner is up under the shade'),
    ('new-notification-not-shown', 'shell/mod.rs', 'if self.config.notify.heads_up && self.overlay.is_closed() {', 'if false {', 'a new notification is not the one on the banner'),
    ('opened-shade-leaves-them-unread', 'shell/render.rs', '                self.notifications.mark_seen();\n                self.heads_up.absorb();\n', '                self.heads_up.absorb();\n', 'the unread count'),
]

# Each module: the searches to pass, the searches a control is put to in turn, and its controls.
ACCESS = ('every_history_of_four_asks_leaves_the_session_and_the_prompt_as_stated',)
A = 'shell/authentication.rs'
ACCESS_CONTROLS = [
    ('lock-screen-cancelled-away', A, '        if self.prompt.is_lock_screen() {\n            self.ask_lock_again();', '        if false {\n            self.ask_lock_again();', 'the lock screen after Cancel'),
    ('lower-grant-lowers-the-session', 'access/rules.rs', '            candidate > held', '            candidate != held', 'the level held after Answer(Some(0))'),
    ('lock-keeps-the-level', A, '        let now = self.mono;\n        if self.access.away_from_start() {\n            let from = self.access.reset(now, SessionEnd::Lock);', '        let now = self.mono;\n        if false {\n            let from = self.access.reset(now, SessionEnd::Lock);', 'the level held after Lock'),
    ('relock-keeps-what-waited', A, '        // A new lock starts with nothing waiting behind it.\n        self.after_lock = None;\n', '        // A new lock starts with nothing waiting behind it.\n', 'the prompt after Answer(Some(0))'),
    ('action-runs-below-its-gate', 'shell/navigation.rs', '        if !self.access.allows(&gate) {\n            self.request_unlock(gate, Some(LaunchAction::run(id)));', '        if false {\n            self.request_unlock(gate, Some(LaunchAction::run(id)));', 'what ran after Run(1)'),
    ('logout-keeps-the-prompt', A, '        } else if self.prompt.is_open() {\n            self.cancel_prompt();\n        }\n        if !self.access.away_from_start() {', '        }\n        if !self.access.away_from_start() {', 'the prompt after Logout'),
    ('answer-taken-for-a-retired-request', 'access/auth.rs', '        super::rules::transition_response(\n            active.map(|(id, request)| (id.0, request)),\n            self.0,', '        let answered = active.as_ref().map_or(self.0, |(id, _)| id.0);\n        super::rules::transition_response(\n            active.map(|(id, request)| (id.0, request)),\n            answered,', 'what ran after Replay(2)'),
    ('logout-keeps-the-level', A, '        if !self.access.away_from_start() {\n            return;\n        }\n        let from = self.access.reset(self.mono, SessionEnd::Logout);', '        if true {\n            return;\n        }\n        let from = self.access.reset(self.mono, SessionEnd::Logout);', 'the level held after Logout'),
    ('cancel-never-reaches-the-authenticator', A, '        self.pending_auth = None;\n        if let Some(auth) = self.access.authenticator_mut() {\n            auth.cancel();\n        }\n        self.prompt.close(self.mono);', '        self.pending_auth = None;\n        self.prompt.close(self.mono);', 'the credential in hand after Logout'),
    ('refused-grant-never-counted', A, '            .and_then(|auth| auth.refused(now));', '            .and_then(|_auth| None::<AuthOutcome>);', 'the grants turned down after Answer(Some(0))'),
    ('answer-at-once-is-dropped', A, '        if let Some(outcome) = outcome {\n            self.receive_timed_auth_response(request.respond(outcome), app, Instant::now());\n        }', '        let _ = (outcome, app);', 'what ran after Key'),
    ('session-times-out-thirty-times-early', 'access/mod.rs', '            session_timeout: secs_or_off(cfg.session_timeout_secs),', '            session_timeout: secs_or_off(cfg.session_timeout_secs).map(|d| d / 30),', 'the level held after Nap'),
    ('session-never-times-out', 'access/mod.rs', '        if self.session_timeout.is_some_and(|t| idle >= t) && self.away_from_start() {', '        if false {', 'the level held after Sleep'),
    ('grant-does-not-start-the-stretch-again', 'access/mod.rs', '        // Someone just proved who they are at the panel: the idle stretch starts again.\n        self.session.last_activity = now;\n', '        // Someone just proved who they are at the panel: the idle stretch starts again.\n', 'the level held after Answer(Some(1))'),
    ('key-does-not-keep-the-session', 'access/mod.rs', '    pub(crate) fn record_activity(&mut self, now: Instant) {\n        self.session.last_activity = now;', '    pub(crate) fn record_activity(&mut self, _now: Instant) {', 'the level held after Nap'),
]
# Searches that are integration tests; the rest are in the crate.
SUITES = {'shell': 'm7_notify_fixes', 'access': 'auth_histories'}
MODULES = {
    # Three alive only where two do not reach the defect, and one history of four where three do not.
    'workspace': (('two_alive', 'two_alive_reduced', 'three_alive', 'three_alive_reduced'),
                  (('two_alive', 'two_alive_reduced'), ('three_alive',),
                   ('a_swipe_is_not_put_back_on_a_task_that_took_its_pane',)), CONTROLS),
    'steps': (STEPS, tuple((name,) for name in STEPS), STEP_CONTROLS),
    'desktop': (DESKTOP[0], DESKTOP, DESKTOP_CONTROLS),
    'notify': (NOTIFY, (NOTIFY,), NOTIFY_CONTROLS),
    'shell': (('histories::every_history_of_five_asks_keeps_the_centre_the_banner_and_the_shade_together',), (SHELL,),
              SHELL_CONTROLS),
    # The key that keeps a session takes five asks: one history of them, where four do not reach the defect.
    'access': (('every_history_of_four_asks_leaves_the_session_and_the_prompt_as_stated', 'every_history_of_five_asks_leaves_the_session_and_the_prompt_as_stated'),
               (ACCESS, ('a_key_starts_the_wait_for_the_timeout_again',)), ACCESS_CONTROLS),
}


def search(root, module, *tests):
    """Run `module`'s named searches on `root`'s crate; the exit code and the output."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(OUT / 'build'), CARGO_PROFILE_TEST_OPT_LEVEL='2',
               CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0')
    where, names = ((['--test', SUITES[module]], tests) if module in SUITES else
                    (['--lib'],
                    [f'{module}::reachable::{name}' if module != 'steps' else f'workspace::reachable::consistent::{name}'
                     for name in tests]))
    command = ['cargo', 'test', '--locked', '-p', 'fairing', '--all-features', *where, '--', '--include-ignored',
               '--exact', '--nocapture', *names]
    result = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True)
    return result.returncode, result.stdout + result.stderr


# Strings in a search that are not statements of it.
ASIDES = {'reduce', 'a screen can be told', 'run optimized by verification/workspace_states.py'}


def uncontrolled(text, controls):
    """The statements a search makes that no control is refused by: nothing shows they can fail."""
    refusals = {control[4] for control in controls}
    said = {s.partition(': {')[0].partition(': a ')[0]
            for s in re.findall(r'"([a-zA-Z][^"\n]{9,})"', text)} - ASIDES
    return sorted(s for s in said if not any(r.startswith(s) for r in refusals))


def main():
    for module, source in (('workspace', 'workspace/reachable.rs'), ('desktop', 'desktop/reachable.rs'),
                           ('notify', 'notify/reachable.rs'), ('steps', 'workspace/reachable/consistent.rs')):
        text = (ROOT / SOURCE / source).read_text()
        # The two searches of the workspace share what an operation was asked to do.
        controls = MODULES[module][2] + (STEP_CONTROLS if module == 'workspace' else [])
        if missing := uncontrolled(text, controls):
            raise SystemExit(f'Statements of the {module} search with no control: {missing}')
    if not uncontrolled('ensure(true, "a statement nobody challenges")', CONTROLS):
        raise SystemExit('A statement with no control was accepted')
    # One copy for every run: the build cache tells sources apart by path and time.
    copy = OUT / 'source'
    shutil.rmtree(copy, ignore_errors=True)
    names = subprocess.run(['git', 'ls-files', '-co', '--exclude-standard', '-z'], cwd=ROOT, check=True,
                           capture_output=True, text=True).stdout.split('\0')
    for name in filter(lambda name: name and (ROOT / name).is_file(), names):
        (copy / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, copy / name)

    chosen = sys.argv[1:] or list(MODULES)
    for module in chosen:
        tests = MODULES[module][0]
        code, log = search(copy, module, *tests)
        (OUT / f'{module}.log').write_text(log)
        if code or f'{len(tests)} passed; 0 failed' not in log:
            raise SystemExit(log[-6000:])
        print('\n'.join(line for line in log.splitlines() if ' states, ' in line), flush=True)

    for module in chosen:
        _, runs, controls = MODULES[module]
        for name, path, old, new, refusal in controls:
            target = copy / SOURCE / path
            original = target.read_text()
            if original.count(old) != 1:
                raise SystemExit('Review state-search control: ' + name)
            target.write_text(original.replace(old, new))
            for tests in runs:
                code, log = search(copy, module, *tests)
                if code:
                    break
            (OUT / (name + '.log')).write_text(log)
            target.write_text(original)
            if not code or refusal + ': ' not in log:
                raise SystemExit(f'State-search control was not refused: {name}\n{log[-3000:]}')
            print(f'{name}: refused ({refusal})', flush=True)


if __name__ == '__main__':
    main()
