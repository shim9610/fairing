#!/usr/bin/env python3
"""Search every state the workspace reaches with three screens alive, on the production code.

`workspace/reachable.rs` holds the search. This runs it optimized, then puts one defect at a time
into a copy of the crate and requires the search to refuse each.
"""
import os
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'target/assurance/workspace-states'
FLOW = 'crates/fairing/src/workspace/'

# Each defect, and what the search must say of it.
CONTROLS = [
    ('revoked-swipe-stays-drawn', 'lifecycle.rs', '                | StackTransition::DraggingBack { outgoing: Some(out), .. } if rule', '                    if rule', 'a revoked screen is off the glass'),
    ('revoked-fade-stays-drawn', 'lifecycle.rs', '            || self.clearing.iter().any(|v| rule.matches(v))\n', '', 'a revoked screen is off the glass'),
    ('finish-pops-another-screen', 'lifecycle.rs', '            if on_top(self) {\n                return', '            if true {\n                return', 'exactly what was asked to end ends'),
    ('launch-lost-to-a-leaving-pane', 'lifecycle.rs', '        self.settle_stack();\n        self.settle_split();\n        let from_home', '        self.settle_stack();\n        let from_home', 'what was launched is on show'),
    ('eviction-cuts-the-motion', 'split_flow.rs', 'all(|pane| self.task_of_pane(pane).is_some());', 'all(|pane| self.panes[pane].task.is_some());', 'memory policy leaves the motion alone'),
    ('unsplit-on-the-way-home', 'split_flow.rs', '        if self.split.is_none() {\n            return true;\n        }\n', '', 'the focus is on a pane'),
    ('focus-past-the-last-pane', 'split_flow.rs', '        if pane < self.panes.len() {\n            self.focus = pane;\n        }\n', '        self.focus = pane;\n', 'the focus is on a pane'),
    ('one-task-in-two-panes', 'split_flow.rs', '|| self.pane_task_index() == Some(task) {\n            return false;', '{\n            return false;', 'no task is in two panes'),
    ('cut-short-pane-never-resumed', 'split_flow.rs', '        if entering {\n', '        if false {\n', 'a screen on show is resumed'),
    ('covered-screen-resumed', 'mod.rs', 'if self.covered || self.overview.is_some() {', 'if self.overview.is_some() {', 'a covered screen is paused'),
    ('background-screen-not-stopped', 'instance.rs', 'match self.pending.iter().rev().find(|e| is_visibility(e)) {', 'match self.pending.front().filter(|_| false) {', 'a screen out of sight is stopped'),
    ('panes-point-past-a-removed-task', 'split_flow.rs', 'Some(i) if i > index => Some(i - 1),', 'Some(i) if i > index => Some(i),', 'a screen out of sight is stopped'),
    ('ended-task-not-destroyed', 'lifecycle.rs', '            if let Some(task) = self.closing_task.take() {\n                self.bury_task(task);\n            }\n', '            self.closing_task = None;\n', 'a screen on its way out is not lost'),
    ('swipe-under-a-slide', 'gestures.rs', '            || self.lift.is_some()\n            || self.switch.is_some()\n            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', '            || self.is_animating()\n        {\n            return false;\n        }\n        let Some(task)', 'no task is empty'),
]


def search(root, *tests):
    """Run the named searches on `root`'s crate; the exit code and the output."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(OUT / 'build'), CARGO_PROFILE_TEST_OPT_LEVEL='2',
               CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0')
    command = ['cargo', 'test', '--locked', '-p', 'fairing', '--all-features', '--lib', '--', '--include-ignored',
               '--exact', '--nocapture', *(f'workspace::reachable::{name}' for name in tests)]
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

    tests = ('two_alive', 'two_alive_reduced', 'three_alive', 'three_alive_reduced')
    code, log = search(copy, *tests)
    (OUT / 'search.log').write_text(log)
    if code or f'{len(tests)} passed; 0 failed' not in log:
        raise SystemExit(log[-6000:])
    print('\n'.join(line for line in log.splitlines() if ' states, ' in line), flush=True)

    for name, path, old, new, refusal in CONTROLS:
        target = copy / FLOW / path
        original = target.read_text()
        if original.count(old) != 1:
            raise SystemExit('Review workspace-state control: ' + name)
        target.write_text(original.replace(old, new))
        # Three alive only where two do not reach the defect.
        for tests in (('two_alive', 'two_alive_reduced'), ('three_alive',)):
            code, log = search(copy, *tests)
            if code:
                break
        (OUT / (name + '.log')).write_text(log)
        target.write_text(original)
        if not code or refusal + ': ' not in log:
            raise SystemExit(f'Workspace-state control was not refused: {name}\n{log[-3000:]}')
        print(f'{name}: refused ({refusal})', flush=True)


if __name__ == '__main__':
    main()
