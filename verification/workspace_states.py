#!/usr/bin/env python3
"""Search every state the workspace and the desktop reach within their bounds, on the production code.

`workspace/reachable.rs` holds the workspace's search, with three screens alive, and
`desktop/reachable.rs` the desktop's: three icons placed every way, and the pages. This runs them
optimized, then puts one defect at a time into a copy of the crate and requires a search to refuse
each.
"""
import os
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
    ('launch-lost-to-a-leaving-pane', 'workspace/lifecycle.rs', '        self.settle_stack();\n        self.settle_split();\n        let from_home', '        self.settle_stack();\n        let from_home', 'what was launched is on show'),
    ('eviction-cuts-the-motion', 'workspace/split_flow.rs', 'all(|pane| self.task_of_pane(pane).is_some());', 'all(|pane| self.panes[pane].task.is_some());', 'memory policy leaves the motion alone'),
    ('unsplit-on-the-way-home', 'workspace/split_flow.rs', '        if self.split.is_none() {\n            return true;\n        }\n', '', 'the focus is on a pane'),
    ('focus-past-the-last-pane', 'workspace/split_flow.rs', '        if pane < self.panes.len() {\n            self.focus = pane;\n        }\n', '        self.focus = pane;\n', 'the focus is on a pane'),
    ('one-task-in-two-panes', 'workspace/split_flow.rs', '|| self.pane_task_index() == Some(task) {\n            return false;', '{\n            return false;', 'no task is in two panes'),
    ('cut-short-pane-never-resumed', 'workspace/split_flow.rs', '        if entering {\n', '        if false {\n', 'a screen on show is resumed'),
    ('covered-screen-resumed', 'workspace/mod.rs', 'if self.covered || self.overview.is_some() {', 'if self.overview.is_some() {', 'a covered screen is paused'),
    ('background-screen-not-stopped', 'workspace/instance.rs', 'match self.pending.iter().rev().find(|e| is_visibility(e)) {', 'match self.pending.front().filter(|_| false) {', 'a screen out of sight is stopped'),
    ('panes-point-past-a-removed-task', 'workspace/split_flow.rs', 'Some(i) if i > index => Some(i - 1),', 'Some(i) if i > index => Some(i),', 'a screen out of sight is stopped'),
    ('ended-task-not-destroyed', 'workspace/lifecycle.rs', '            if let Some(task) = self.closing_task.take() {\n                self.bury_task(task);\n            }\n', '            self.closing_task = None;\n', 'a screen on its way out is not lost'),
    ('swipe-under-a-slide', 'workspace/gestures.rs', '            || self.lift.is_some()\n            || self.switch.is_some()\n            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', '            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', 'no task is empty'),
]

DESKTOP = (('two_icons', 'pages_reduced', 'three_icons', 'pages_sprung'),)
DESKTOP_CONTROLS = [
    ('page-left-past-the-last', 'desktop/swipe.rs', 'if !self.pos.is_dragging() && self.pos.target() > max * self.width {', 'if false {', 'the page heads for a page there is'),
    ('settled-page-past-the-last', 'desktop/page_state.rs', '        *page_index = (*page_index).min(pages.len() - 1);\n', '', 'the settled page exists'),
    ('page-set-past-the-last', 'desktop/page_state.rs', 'if index < self.pages.len() {\n            self.page_index = index;', 'if true {\n            self.page_index = index;', 'the settled page exists'),
    ('fling-past-the-end', 'desktop/swipe.rs', '        .clamp(0.0, max);\n        self.spring = tokens.spring;', '        .max(0.0);\n        self.spring = tokens.spring;', 'the settled page exists'),
    ('spring-never-lands', 'desktop/page_state.rs', 'if !moving && !self.swipe.is_dragging() {', 'if false {', 'every page can be gone to'),
    ('docked-icon-also-on-the-grid', 'desktop/page_state.rs', 'dock.push(entry.slot.clone()) {\n                entry.placed = true;\n            }', 'dock.push(entry.slot.clone()) {\n            }', 'no icon is in two places'),
    ('full-desktop-drops-an-icon', 'desktop/mod.rs', '    pages.push(Page::new(columns, rows));\n    let last = pages.len() - 1;', '    let last = pages.len() - 1;', 'every icon asked for is on the desktop once'),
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
]


def search(root, module, *tests):
    """Run `module`'s named searches on `root`'s crate; the exit code and the output."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(OUT / 'build'), CARGO_PROFILE_TEST_OPT_LEVEL='2',
               CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0')
    command = ['cargo', 'test', '--locked', '-p', 'fairing', '--all-features', '--lib', '--', '--include-ignored',
               '--exact', '--nocapture', *(f'{module}::reachable::{name}' for name in tests)]
    result = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True)
    return result.returncode, result.stdout + result.stderr


def main():
    # One copy for every run: the build cache tells sources apart by path and time.
    copy = OUT / 'source'
    shutil.rmtree(copy, ignore_errors=True)
    names = subprocess.run(['git', 'ls-files', '-co', '--exclude-standard', '-z'], cwd=ROOT, check=True,
                           capture_output=True, text=True).stdout.split('\0')
    for name in filter(lambda name: name and (ROOT / name).is_file(), names):
        (copy / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, copy / name)

    for module, tests in (('workspace', ('two_alive', 'two_alive_reduced', 'three_alive', 'three_alive_reduced')),
                          ('desktop', DESKTOP[0])):
        code, log = search(copy, module, *tests)
        (OUT / f'{module}.log').write_text(log)
        if code or f'{len(tests)} passed; 0 failed' not in log:
            raise SystemExit(log[-6000:])
        print('\n'.join(line for line in log.splitlines() if ' states, ' in line), flush=True)

    # Three alive only where two do not reach the defect.
    workspace = (('two_alive', 'two_alive_reduced'), ('three_alive',))
    for module, runs, controls in (('workspace', workspace, CONTROLS), ('desktop', DESKTOP, DESKTOP_CONTROLS)):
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
