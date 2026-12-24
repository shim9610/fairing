#!/usr/bin/env python3
"""Prove the shell's joint state against its specification on verbatim production bodies.

`kani_joint_state.rs` names production items in `/*@ file :: scope :: item */` markers. Each is
replaced by that item's exact source; an item that is missing, or that occurs twice, stops the
run. Two source checks cover what the template declares by hand: every write to a field with an
invariant lies in a proved body, and the helpers stubbed there write none of the modelled fields.
"""
import argparse
import json
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TEMPLATE = ROOT / 'verification/kani_joint_state.rs'
OUT = ROOT / 'target/assurance/joint-state'
MARKER = re.compile(r'/\*@ (\S+)(?: :: (.*?):: (.*?))? \*/')
OVERVIEW = 'crates/fairing/src/workspace/overview.rs'
SPLIT = 'crates/fairing/src/workspace/split.rs'
OSK = 'crates/fairing/src/osk/mod.rs'
MOVES = r'(?:to|snap|drag|release|release_scaled)\('

# Fields with an invariant, and every form that writes them.
WRITERS = {
    OVERVIEW: rf'returning = |presence(?: = |\.{MOVES})|\.going = |self\.throw = |throw\.dy\.{MOVES}|Drag::Throw \{{ start_y: ',
    SPLIT: rf'\.phase = |presence(?: = |\.{MOVES})',
}
# Each body that writes a field of the overview's invariant, and the harness that takes it from
# any valid overview (the way back through its one caller) to a valid one.
EVERY = 'every_other_writer_keeps_a_valid_overview_valid'
HOLD = 'taking_hold_of_a_card_loses_no_earlier_throw'
KEPT = {
    'pub(crate) fn open(': 'an_opened_overview_is_valid',
    'pub(crate) fn go_back(': 'a_returning_overview_goes_when_it_stops',
    'pub(crate) fn take_thrown(': EVERY,
    'pub(crate) fn tick(': EVERY,
    'fn end_drag(': EVERY,
    'if let Some(throw) = self.throw.as_mut() {': EVERY,
    'if let Some(earlier) =': HOLD,
    'self.drag = Some(Drag::Throw': HOLD,
    'self.throw = key.map(': HOLD,
}
# Helpers the template stubs, and the modelled fields they must leave alone.
KEYBOARD = r'self\.(?:shown|manual|dismissed|press_held_while_dismissed|press_while_dismissed) = |self\.(?:hide|toggle|raise|update)\('
REPLACES = r'self\.overview = |\.go_back\(|drop_overview|close_overview|finish_overview_return|Overview::open'
SLOTS = 'crates/fairing/src/shell/slots.rs'
INERT = [('mod without_overlay {', 'fn is_closed(', 'true'), ('mod without_osk {', 'fn is_shown(', 'false')]
FRAME = [
    (OSK, 'fn release_press(', KEYBOARD),
    (OSK, 'fn flush_composer(', KEYBOARD),
    (OSK, 'fn invalidate_labels(', KEYBOARD),
    (OSK, 'pub(crate) fn revoke_edits(', KEYBOARD),
    ('crates/fairing/src/workspace/overview_flow.rs', 'pub(super) fn close_card(', REPLACES),
    ('crates/fairing/src/workspace/mod.rs', 'pub(crate) fn queue_focused(', REPLACES),
    ('crates/fairing/src/workspace/mod.rs', 'fn resume_focused(', REPLACES),
]


def production(text):
    return re.split(r'\n#\[cfg\(test\)\]\s*\n(?:pub\(crate\) )?mod ', text)[0]


def end_of_item(text, start):
    """The end of the item at `start`: its closing brace, or its semicolon."""
    depth, at = 0, start
    while at < len(text):
        if text.startswith('//', at):
            at = text.index('\n', at)
        elif text[at] == '"':
            at = re.compile(r'"(?:[^"\\]|\\.)*"').match(text, at).end() - 1
        elif text[at] in '([{':
            depth += 1
        elif text[at] in ')]}':
            depth -= 1
            if depth == 0 and text[at] == '}':
                return at + 1
        elif text[at] == ';' and depth == 0:
            return at + 1
        at += 1
    raise SystemExit('Unterminated production item')


def locate(text, marker, where):
    if text.count(marker) != 1:
        raise SystemExit(f'Production item is not unique: {where} :: {marker} ({text.count(marker)})')
    start = text.index(marker)
    return start, end_of_item(text, start)


def expand(template, sources):
    """The harness, and the production ranges it executes."""
    ranges = {}

    def item(match):
        path, scope, name = match.groups()
        text = sources(path)
        if name is None:
            ranges.setdefault(path, []).append((0, len(text), None))
            return re.sub(r'\A(?://!.*\n|\s*\n)*', '', text)
        base, limit = 0, len(text)
        for outer in filter(None, scope.strip().split(' >> ')):
            inner, end = locate(text[base:limit], outer, path)
            base, limit = base + inner, base + end
        start, end = locate(text[base:limit], name.strip(), path)
        ranges.setdefault(path, []).append((base + start, base + end, name.strip()))
        return text[base + start:base + end]
    return MARKER.sub(item, template), ranges


def check_sources(sources, ranges, kept=None, proofs=None):
    for path, pattern in WRITERS.items():
        for write in re.finditer(pattern, sources(path)):
            bodies = [name for start, end, name in ranges[path] if start <= write.start() < end]
            if not bodies:
                raise SystemExit(f'Unproved write to an invariant field: {path}: {write.group()}')
            # The overview's invariant: the body is one a named harness proves from every valid state.
            if path == OVERVIEW and proofs is not None:
                for body in bodies:
                    if (KEPT if kept is None else kept).get(body) not in proofs:
                        raise SystemExit(f'No proof that this body keeps the overview valid: {body} ({write.group()})')
    for path, name, forbidden in FRAME:
        text = sources(path)
        start, end = locate(text, name, path)
        if re.search(forbidden, text[start:end]):
            raise SystemExit(f'A stubbed helper writes modelled state: {path}: {name}')


    # Without their features the slots are constants, so those shells are among the proved states.
    for module, name, value in INERT:
        text = sources(SLOTS)
        start, end = locate(text, module, SLOTS)
        first, last = locate(text[start:end], name, SLOTS)
        if not re.search(r'\{\s*' + value + r'\s*\}$', text[start:end][first:last]):
            raise SystemExit(f'An absent feature no longer has a constant state: {module} {name}')


def inputs():
    template = TEMPLATE.read_text()
    paths = {match.group(1) for match in MARKER.finditer(template)} | {p for p, _, _ in FRAME}
    return [TEMPLATE, Path(__file__).resolve(), *(ROOT / path for path in sorted(paths))]


# Each defect, and the harness that must reject it.
CONTROLS = [
    ('overview-opens-returning', 'overview::an_opened_overview_is_valid',
     OVERVIEW, 'returning: false,', 'returning: true,'),
    ('motion-ends-off-target', 'motion::motion_ends_only_on_its_target',
     'crates/fairing-widgets/src/motion/mod.rs', '                    self.snap(self.target);\n                    self.velocity', '                    self.mode = Mode::Idle;\n                    self.velocity'),
    ('back-skips-keyboard', 'shell::back_puts_away_exactly_the_top_owner',
     'crates/fairing/src/shell/navigation.rs', 'self.osk.hide();', ''),
    ('back-reads-wrong-owner', 'shell::back_puts_away_exactly_the_top_owner',
     'crates/fairing/src/shell/navigation.rs', 'info: self.desktop.info_open(),', 'info: false,'),
    ('regions-ignore-overview', 'shell::regions_and_modal_owners_are_disjoint',
     'crates/fairing/src/shell/gesture_regions.rs', 'self.workspace.is_overview_open(),\n        )\n    }', 'false,\n        )\n    }'),
    ('prompt-stays-open', 'shell::back_puts_away_exactly_the_top_owner',
     'crates/fairing/src/access/prompt.rs', 'self.closing = Some(Closing { open, at: now });', 'self.open = Some(open);'),
    ('overview-waits-forever', 'overview::a_returning_overview_goes_when_it_stops',
     OVERVIEW, '        !self.presence.is_animating()\n', '        tokens.reduce\n'),
    ('throw-waits-forever', 'overview::a_thrown_card_always_ends_its_task',
     OVERVIEW, 'if !throw.dy.is_animating() {', 'if reduce {'),
    ('landed-throw-is-kept', 'overview::every_other_writer_keeps_a_valid_overview_valid',
     OVERVIEW, '                }\n                self.throw = None;\n            }\n        }\n        ticked', '                }\n            }\n        }\n        ticked'),
    ('released-card-stays-held', 'overview::every_other_writer_keeps_a_valid_overview_valid',
     OVERVIEW, 'match self.drag.take() {\n            Some(Drag::Scroll { .. }) => {\n                let v =', 'match self.drag {\n            Some(Drag::Scroll { .. }) => {\n                let v ='),
    ('throw-replaced-and-lost', 'overview::taking_hold_of_a_card_loses_no_earlier_throw',
     OVERVIEW, 'self.gone = Some(earlier.key);', ''),
    ('split-waits-forever', 'split::a_split_never_waits_on_a_stopped_animation',
     SPLIT, 'if !split.presence.is_animating() {', 'if tokens.reduce {'),
    ('panes-leave-a-gap', 'split::geometry::the_panes_and_the_band_tile_the_content',
     SPLIT, 'let second = (first + band).min(end);', 'let second = first + divider;'),
    ('edges-round-past-each-other', 'split::geometry::the_panes_and_the_band_tile_the_content',
     SPLIT, '.min(end - band)\n        .max(start);', '.clamp(start, end - band);'),
    ('minimum-moves-the-outer-edge', 'split::geometry::a_screen_is_never_laid_out_below_its_minimum',
     SPLIT, 'spanning(rect, axis, end - min, end)', 'spanning(rect, axis, start, start + min)'),
    ('minimum-is-halved', 'split::geometry::a_laid_out_screen_has_its_minimum_length',
     SPLIT, 'spanning(rect, axis, end - min, end)', 'spanning(rect, axis, end - min * 0.5, end)'),
    ('dim-runs-backwards', 'split::geometry::a_pane_is_dimmed_only_below_its_minimum',
     SPLIT, '((min - axis.along(rect.size())) / min)', '(axis.along(rect.size()) / min)'),
    ('pane-slides-over-the-other', 'split::geometry::frame::panes_never_overlap',
     SPLIT, 'let sliding = beside(band, axis,', 'let sliding = beside(staying, axis,'),
    ('release-ignores-the-bounds', 'split::geometry::the_divider_comes_to_rest_inside_the_bounds',
     SPLIT, 'let target = ratio.clamp(lo, hi);', 'let target = ratio;'),
    ('screen-taller-than-the-pane', 'split::geometry::a_minimum_is_a_touch_target_or_a_refusal',
     SPLIT, '(axis.across(size) <= axis.across(content.size()))', '(axis.across(size) >= 0.0)'),
    ('shade-never-closes', 'shade::a_closing_shade_closes_when_it_stops',
     'crates/fairing/src/overlay/shade.rs', 'if !moving {', 'if !moving && opening {'),
    ('popover-never-goes', 'info::a_closing_popover_goes_when_it_stops',
     'crates/fairing/src/desktop/info.rs', 'if self.closing && !self.t.is_animating() {', 'if false {'),
    ('keyboard-comes-back', 'osk::a_hidden_keyboard_is_down_on_the_next_update',
     OSK, 'self.dismissed = Some(true);', 'self.dismissed = Some(false);'),
    ('tween-stops-short', 'motion::a_started_tween_runs_or_has_landed',
     'crates/fairing-widgets/src/motion/mod.rs', 'self.current = target;\n        self.target = target;\n        self.velocity = T::ZERO;', 'self.target = target;\n        self.velocity = T::ZERO;'),
    ('tween-starts-behind', 'motion::a_started_tween_has_spent_no_time',
     'crates/fairing-widgets/src/motion/mod.rs', 'from: self.current,\n            elapsed: 0.0,', 'from: self.current,\n            elapsed: -1.0,'),
    ('step-that-is-no-number-is-kept', 'motion::a_running_tween_loses_no_time',
     'crates/fairing-widgets/src/motion/mod.rs', 'let dt = if dt > 0.0 { dt.min(MAX_DT) } else { 0.0 };', 'let dt = dt.clamp(0.0, MAX_DT);'),
    ('tween-stands-still', 'motion::a_running_tween_makes_bounded_progress',
     'crates/fairing-widgets/src/motion/mod.rs', 'let elapsed = elapsed + dt;\n                let secs', 'let elapsed = elapsed + dt * 0.1;\n                let secs'),
    ('swipe-outlives-its-press', 'gesture::every_lifted_press_returns_the_recognizer_to_idle',
     'crates/fairing/src/gesture/mod.rs', 'if phase != Phase::Moved {\n            self.still = None;\n            return Recognizer::Idle;', 'if phase == Phase::Cancelled {\n            self.still = None;\n            return Recognizer::Idle;'),
    ('fresh-press-is-dropped', 'gesture::an_idle_recognizer_takes_every_fresh_press',
     'crates/fairing/src/gesture/mod.rs', 'let Some(origin) = pressed else {', 'let Some(origin) = pressed.filter(|_| frame.keyboard.is_none()) else {'),
    ('held-over-end-said-every-frame', 'gesture::an_end_held_over_is_said_by_the_next_update_and_held_no_longer',
     'crates/fairing/src/gesture/mod.rs', 'if let Some(end) = self.held_over.take() {', 'if let Some(end) = self.held_over {'),
    ('held-over-end-is-dropped', 'gesture::an_end_held_over_is_said_by_the_next_update_and_held_no_longer',
     'crates/fairing/src/gesture/mod.rs', 'if let Some(end) = self.held_over.take() {\n            self.current = Some(end);', 'if let Some(_end) = self.held_over.take() {'),
    ('cancel-goes-unreported', 'gesture::a_cancelled_gesture_is_reported_and_owns_nothing',
     'crates/fairing/src/gesture/mod.rs', 'self.held_over = self.current;', ''),
    ('refused-lease-is-kept', 'interaction::the_adapter_returns_exactly_the_live_owner',
     'crates/fairing-widgets/src/interaction/mod.rs', 'if payload.is_none() {', 'if false {'),
    ('take-leaves-a-copy', 'interaction::the_adapter_returns_exactly_the_live_owner',
     'crates/fairing-widgets/src/interaction/mod.rs', 'ctx.data_mut(|data| data.remove_temp_raw(raw))', 'ctx.data_mut(|data| data.remove_temp_raw(raw).filter(|_| false))'),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--generate-only', action='store_true')
    args = parser.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    template = TEMPLATE.read_text()
    originals = {str(path.relative_to(ROOT)): production(path.read_text()) for path in inputs()[2:]}
    harness, ranges = expand(template, originals.__getitem__)
    proofs = set(re.findall(r'#\[kani::proof\]\s+(?:#\[.*\]\s+)?fn (\w+)', template))
    check_sources(originals.__getitem__, ranges, None, proofs)
    (OUT / 'joint-state.rs').write_text(harness)
    if args.generate_only:
        return
    if proofs != {harness.split('::')[-1] for _, harness, *_ in CONTROLS}:
        raise SystemExit('Every joint-state proof needs a defect that it rejects')
    env = dict(os.environ, RUSTFLAGS='--cfg feature="osk"')

    def kani(name, *options):
        # A directory each: Kani names its intermediate files after the crate.
        place = OUT / name
        place.mkdir(exist_ok=True)
        (OUT / (name + '.rs')).rename(place / 'joint_state.rs')
        command = [os.environ['KANI'], '--default-unwind', '3', *options, 'joint_state.rs']
        result = subprocess.run(command, cwd=place, env=env, capture_output=True, text=True)
        log = result.stdout + result.stderr
        (OUT / (name + '.log')).write_text(log)
        return result.returncode, log
    full = {harness.split('::')[-1]: harness for _, harness, *_ in CONTROLS}

    def prove(proof):
        # One run a proof, in full: the terse summary hides an assertion that no path reaches.
        (OUT / (proof + '.rs')).write_text(harness)
        code, log = kani(proof, '--exact', '--harness', full[proof])
        if code or 'VERIFICATION:- SUCCESSFUL' not in log:
            raise SystemExit(log[-12000:])
        if re.search(r'Status: UNREACHABLE\n\t - Description: "assertion failed', log):
            raise SystemExit('A joint-state proof passed with an assertion it never reached: ' + proof)
        return proof
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(prove, sorted(proofs)))
    print(f'{len(proofs)} joint-state proofs verified', flush=True)

    def control(case):
        name, harness, path, old, new = case
        if originals[path].count(old) != 1:
            raise SystemExit('Review joint-state control: ' + name)
        mutant = dict(originals, **{path: originals[path].replace(old, new, 1)})
        (OUT / (name + '.rs')).write_text(expand(template, mutant.__getitem__)[0])
        code, log = kani(name, '--exact', '--harness', harness)
        bound(name, code, log)
        return name
    with ThreadPoolExecutor(4) as pool:
        for name in pool.map(control, CONTROLS):
            print(name + ': rejected contract violation', flush=True)
    check_source_controls(originals, ranges, proofs)
    try:
        bound('tween-starts-behind', 1, 'Failed Checks: attempt to add with overflow\n')
    except SystemExit:
        print('control-broke-another-check: rejected', flush=True)
    else:
        raise SystemExit('A control that broke another check than the one it is bound to was accepted')


def bound(name, code, log):
    """The control failed, and by exactly the checks it is bound to: an assertion of the proof
    it names (a panic in the product for one), not whatever else Kani found to fail."""
    wanted = json.loads((ROOT / 'verification/control-bindings.json').read_text())['joint_state']
    failed = sorted({line[len('Failed Checks: '):].strip() for line in log.splitlines() if line.startswith('Failed Checks:')})
    if not code or not failed or failed != wanted.get(name):
        raise SystemExit(f'Joint-state control did not break what it is bound to: {name} {failed}')


def check_source_controls(originals, ranges, proofs):
    """The source checks refuse a write outside the proved bodies, a helper that writes, and a
    writing body with no harness that keeps the invariant."""
    for name, kept in [('writer-without-a-proof', {k: v for k, v in KEPT.items() if k != 'pub(crate) fn tick('}),
                       ('writer-with-a-missing-proof', dict(KEPT, **{'fn end_drag(': 'no_such_harness'}))]:
        try:
            check_sources(originals.__getitem__, ranges, kept, proofs)
        except SystemExit:
            print(name + ': rejected', flush=True)
        else:
            raise SystemExit('Joint-state source control was not rejected: ' + name)
    stray = originals[OVERVIEW] + '\nfn stray(o: &mut Overview) { o.returning = true; }\n'
    moved = originals[OSK].replace('fn release_press(&mut self) {', 'fn release_press(&mut self) { self.shown = true;', 1)
    for name, path, text in [('stray-write', OVERVIEW, stray), ('helper-write', OSK, moved)]:
        try:
            check_sources(dict(originals, **{path: text}).__getitem__, ranges)
        except SystemExit:
            print(name + ': rejected', flush=True)
        else:
            raise SystemExit('Joint-state source control was not rejected: ' + name)


if __name__ == '__main__':
    main()
