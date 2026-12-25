"""Compile each bypass the audit got past effect discovery into the shell and require
effect_gate.check to refuse it for its own reason."""
from types import SimpleNamespace

import effect_gate
from test_credential_writes import run

UPDATE = 'crates/fairing/src/shell/update.rs'
RUNTIME = 'crates/fairing/src/runtime.rs'
AT = '            ctx.set_cursor_icon(egui::CursorIcon::None);\n'
TAKE = 'let output = ctx.output_mut(std::mem::take);'
# label: (file, old text, new text, what the refusal must say)
CASES = {
    'clipboard written from the frame': (
        UPDATE, AT, '            ctx.copy_text("secret".to_owned());\n' + AT, 'Unclassified foreign call'),
    'address opened from the frame': (
        UPDATE, AT, '            ctx.open_url(egui::OpenUrl::new_tab("https://example.invalid"));\n' + AT,
        'Unclassified foreign call'),
    'working directory changed': (
        UPDATE, AT, '            let _ = std::env::set_current_dir("/");\n' + AT, 'Unclassified foreign call'),
    'socket opened': (
        UPDATE, AT, '            let _ = std::os::unix::net::UnixStream::connect("/tmp/x");\n' + AT,
        'Unclassified foreign call'),
    'focus taken at a new site': (
        UPDATE, AT, '            ctx.memory_mut(|m| m.request_focus(egui::Id::NULL));\n' + AT,
        'Unreviewed effect sites'),
    'state kept in a new static': (
        UPDATE, AT, '            static GRANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);\n'
        '            GRANTED.store(true, std::sync::atomic::Ordering::Relaxed);\n' + AT, 'Unreviewed static'),
    'host output written through a held field': (
        RUNTIME, TAKE, 'let output = ctx.output_mut(|o| { o.commands.push(egui::OutputCommand::CopyText('
        '"secret".to_owned())); std::mem::take(o) });', 'Unreviewed effect sites'),
}


def check(data):
    try:
        return effect_gate.check('all', data)
    except AssertionError as exc:
        # A refusal for another reason would hide a hole in the one under test.
        expected = WANT.get('reason')
        if expected and expected not in str(exc):
            raise SystemExit('Refused for another reason: ' + str(exc)[:200])
        raise


WANT = {}


class Cases(dict):
    """Hand run() its three fields and remember the reason the next refusal must give."""
    def items(self):
        for label, (file, old, new, reason, *more) in super().items():
            WANT['reason'] = reason
            yield label, [(file, old, new), *more] if more else (file, old, new)


if __name__ == '__main__':
    run(SimpleNamespace(check=check), Cases(CASES), UPDATE, None, whole=True)
