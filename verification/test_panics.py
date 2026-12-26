"""Compile ways to panic into the product, all at once, and require panics.findings to name each
of them, for its own reason and where it stands, and nothing else."""
from types import SimpleNamespace

from compiled_bindings import Product
import panics
from test_credential_writes import run
from validation import require

F, W = 'crates/fairing/src/', 'crates/fairing-widgets/src/'
UNKNOWN = 'not reviewed: '
CORE = 'core::'
# label: (file, old text, new text, the function it is found in, what is found there)
CASES = {
    'a sum that overflows': (
        F + 'time.rs', 'days.saturating_add(719_468)', 'days + 719_468', 'time::civil_from_days', '`{} + {}`'),
    'a step that cannot be negated': (
        W + 'widgets/stepper.rs', 'widget.step.saturating_neg()', '-widget.step', 'Stepper<', 'negate'),
    'a count taken one too far': (
        F + 'access/session_rules.rs', 'if current < u64::MAX {', 'if current <= u64::MAX {',
        'session_rules::next_identity', '`{} + {}`'),
    'a page with no columns': (
        F + 'desktop/mod.rs', 'u8::try_from(i / columns.max(1))', 'u8::try_from(i / columns)', 'desktop::Page::slots', 'by zero'),
    'a point past the end of the outline': (
        F + 'brand/ribbon.rs', 'poly.get((i + 1) % n.max(1)).copied().unwrap_or(a)', 'poly[i + 1]',
        'ribbon::signed_area', 'index out of bounds'),
    'a shift by what the caller gives': (
        F + 'brand/noise.rs', '(mixed >> 8)', '(mixed >> channel)', 'noise::rand01', 'shift right'),
    'an unwrapped option': (
        F + 'alarm.rs', 'let at = self.latched.iter().position(|alarm| alarm.id == id)?;',
        'let at = self.latched.iter().position(|alarm| alarm.id == id).unwrap();',
        'AlarmBook::take', UNKNOWN + CORE + 'option::Impl::unwrap'),
    'a state called impossible': (
        F + 'notify/toast.rs', '        if self.queue.pop_front().is_none() {\n            return false;',
        '        if self.queue.pop_front().is_none() {\n            unreachable!();',
        'ToastQueue::evict_pending', UNKNOWN + CORE + 'panicking::'),
    'an assertion on a setting': (
        F + 'workspace/gesture_nav.rs', '            .skip(self.at.saturating_add(1))',
        '            .skip({ assert!(self.at < 9); self.at })', 'QuickOrder', UNKNOWN + CORE + 'panicking::'),
    'a text cut at any byte': (
        F + 'time.rs', '        out.push_str(half);\n', '        out.push_str(&half[..out.len()]);\n', 'time::around',
        UNKNOWN + CORE + 'ops::index::Index::index'),
    'a comparison that lets the end through': (
        F + 'runtime.rs', 'if at < list.len() {', 'if at <= list.len() {', 'runtime::take_at', 'alloc::vec::Impl::remove'),
    'a list emptied by more than it holds': (
        F + 'shell/mod.rs', 'len.saturating_sub(MAX_PENDING_EVENTS)', 'MAX_PENDING_EVENTS.saturating_sub(len)',
        'Shell::trim_events', 'alloc::vec::Impl::drain'),
    'a length read before the list shrinks': (
        W + 'icons/painter.rs', '        self.entries.drain(..remove);', '        self.entries.pop();\n        self.entries.drain(..remove);',
        'IconCache::with_capacity_limit', 'alloc::vec::Impl::drain'),
    'the first of a list that may be empty': (
        W + 'icons/painter.rs', '            if self.entries.is_empty() {', '            if self.status.discarded > 9 {',
        'IconCache::try_get', 'alloc::vec::Impl::remove'),
    'an item put second in an empty list': (
        F + 'notify/center.rs', 'self.items.insert(0, notification);', 'self.items.insert(1, notification);',
        'NotificationCenter::insert_grouped', 'alloc::vec::Impl::insert'),
    'a group turned past its end': (
        F + 'notify/center.rs', 'end.saturating_sub(start).min(prefix.len())', 'end.saturating_add(start)',
        'NotificationCenter::insert_grouped', CORE + 'slice::Impl::rotate_right'),
    'a stack cut past its end': (
        F + 'workspace/task.rs', 'pos.saturating_add(1).min(self.stack.len())', 'pos.saturating_add(1)',
        'Task::clear_top', 'alloc::vec::Impl::split_off'),
    'digits exchanged outside the pad': (
        W + 'widgets/pin_pad.rs', 'order.swap(i, j.min(i));', 'order.swap(i, j);', 'PinPad::', CORE + 'slice::Impl::swap'),
    'rows of no width': (
        F + 'shell/render.rs', 'pixels.chunks(size[0].max(1))', 'pixels.chunks(size[0])', 'paint_display_notice',
        CORE + 'slice::Impl::chunks'),
    'a picture shrunk by nothing': (
        F + 'overlay/backdrop.rs', 'width.div_ceil(f.max(1))', 'width.div_ceil(f)', 'backdrop::frost',
        CORE + 'num::Impl::div_ceil'),
    'bounds that may be the wrong way round': (
        F + 'workspace/split_flow.rs', 'ratio.max(lo).min(hi)', 'ratio.clamp(lo, hi)', 'split_flow', CORE + 'f32::Impl::clamp'),
    'constant bounds the wrong way round': (
        F + 'brand/ribbon.rs', '.clamp(0.0, 1.0)', '.clamp(1.0, 0.0)', 'ribbon::sample_chain_n', CORE + 'f32::Impl::clamp'),
    'a deadline past the end of the clock': (
        F + 'access/mod.rs', 'later(self.session.last_activity, after)', 'self.session.last_activity + after',
        'Access::next_deadline', CORE + 'ops::arith::Add::add'),
    'a cache borrowed while it is held': (
        F + 'brand/abyss.rs', '        let Ok(mut cache) = self.cache.try_borrow_mut() else {\n            return;\n        };\n',
        '        let mut cache = self.cache.borrow_mut();\n', 'Abyss::paint', UNKNOWN + CORE + 'cell::Impl::borrow_mut'),
    'a key list borrowed inside its own borrow': (
        F + 'access/tracked.rs', 'KEYS.with_borrow_mut(|keys| keys.push(', 'KEYS.with_borrow_mut(|keys| if current() { keys.push(',
        'tracked::watch', 'std::thread::local::Impl::with_borrow_mut',
        (F + 'access/tracked.rs', 'expected.clone())));', 'expected.clone())) });')),
    'the policy read where there is none': (
        W + 'kernel.rs', '    if POLICY.is_set() {\n        POLICY.with(|current| admits(security, Some(current)))',
        '    if CHECKING.replace(false) {\n        POLICY.with(|current| admits(security, Some(current)))', 'POLICY<', CORE + 'option::Impl::expect'),
    'an atomic read that releases': (
        F + 'runtime.rs', 'CAUGHT.load(Ordering::Relaxed)', '{ let order = Ordering::Release; CAUGHT.load(order) }',
        'runtime::panic_cleanup_stats', CORE + 'sync::atomic::Impl::load'),
    'a caught panic let go on': (
        F + 'runtime.rs', '            dispose_payload(payload);\n            Err(())', '            std::panic::resume_unwind(payload)',
        'runtime::attempt', 'std::panic::resume_unwind'),
    'a count of keys that overflows': (
        F + 'osk/hooks.rs', '.fold(0, |keys: usize, row| keys.saturating_add(row.keys.len()))', '.map(|row| row.keys.len()).sum()',
        'OskKeyLayoutCx::', CORE + 'iter::traits::iterator::Iterator::sum'),
    'a sort without a total order': (
        W + 'widgets/pattern_pad.rs', 'crossed.sort_by(|x, y| x.0.total_cmp(&y.0));',
        'crossed.sort_by(|x, y| if x.0 < y.0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater });',
        'pattern_pad::', 'alloc::slice::Impl::sort_by'),
    'a copy between different lengths': (
        F + 'overlay/backdrop.rs', '        for (o, a) in out.iter_mut().zip(&*acc) {\n            *o = *a;\n        }',
        '        out.copy_from_slice(acc);', 'backdrop::box_columns', UNKNOWN + CORE + 'slice::Impl::copy_from_slice'),
}
rounds = iter((False, True))


def check(crates):
    found = sorted(set(panics.findings(Product(crates))))
    if not next(rounds):
        require(not found, 'The product may panic already: ' + str(found[:3]))
        return []
    explained, missed = set(), []
    for label, (_, _, _, where, what, *_) in CASES.items():
        named = [f for f in found if where in f[1] and what in f[0]]
        if not named:
            missed.append(label)
            continue
        print(label, 'found:', named[0][0], 'in', named[0][1][:100], flush=True)
        explained.update(named)
    if missed:
        raise SystemExit('Accepted defects: ' + ', '.join(missed))
    if set(found) - explained:
        raise SystemExit('Found without a defect: ' + str(sorted(set(found) - explained)[:3]))
    require(not found, f'{len(CASES)} defects refused')
    return []


if __name__ == '__main__':
    edits = [edit for file, old, new, _, _, *more in CASES.values() for edit in ((file, old, new), *more)]
    run(SimpleNamespace(check=check), {f'{len(CASES)} ways to panic': edits}, F + 'runtime.rs', None, whole=True)
