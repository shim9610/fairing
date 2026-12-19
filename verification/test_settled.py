"""Compile isolated product mutations and require the input, file and render
proofs of effect_gate.settle to leave each one open."""
from types import SimpleNamespace

import effect_gate
from mediation import require
from test_credential_writes import run

PROMPT = 'crates/fairing/src/access/prompt.rs'
ROUTE = 'crates/fairing/src/osk/route.rs'
FONTS = 'crates/fairing-widgets/src/fonts.rs'
FIELD = 'fairing_widgets::widgets::text_field::TextField'
# label: (file, old text or None to append, new text)
CASES = {
    'credential filter adds an event': (
        PROMPT, '    events.retain(|event| {', '    events.push(egui::Event::Copy);\n    events.retain(|event| {'),
    'pointer reset also writes an event': (
        ROUTE, 'i.pointer = egui::PointerState::default();',
        'i.pointer = egui::PointerState::default();\n                            i.events.push(Event::Copy);'),
    'keyboard writes egui input past its queue': (
        'crates/fairing/src/osk/inject.rs', 'pub(super) fn cancel_delete(ctx: &egui::Context) {',
        'pub(super) fn cancel_delete(ctx: &egui::Context) {\n    ctx.input_mut(|i| i.events.push(Event::Copy));'),
    'shell reads a file on its own': ('crates/fairing/src/config.rs', None, """
impl crate::Shell {
    #[allow(dead_code)]
    pub(crate) fn reload(&mut self) -> bool {
        ShellConfig::load("shell.toml").is_ok()
    }
}
"""),
    'font scan removes a file': (
        FONTS, '            out.push(path);', '            let _ = std::fs::remove_file(&path);\n            out.push(path);'),
    'text buffer read outside the approved render': ('crates/fairing-widgets/src/widgets/text_field.rs', None, """
impl TextField<'_> {
    #[allow(dead_code)]
    pub(crate) fn peek(&self) -> usize {
        self.text.as_str().len()
    }
}
"""),
}


def check(data):
    """Every body with mutable input, every input access and every file call is credited, and the buffer is read in render."""
    gaps = []
    for crate in data:
        for body in crate['bodies']:
            name = crate['crate'] + '::' + body['id']
            if effect_gate.mutable_input(body) and body['canonical_id'] != effect_gate.HOOK:
                gaps.append({'kind': 'mutable-input', 'body': name})
            for block in body['blocks']:
                callee = block.get('canonical_callee') or ''
                kind = ('authority-or-input' if callee.endswith(('::input_mut', '::input_mut_for'))
                        else 'system-call' if callee.startswith('std::fs::') else None)
                if kind:
                    gaps.append({'kind': kind, 'body': name, 'block': block['block'], 'callee': callee})
    left, proved = effect_gate.settle(data, {}, set(), gaps)
    require(not left, 'left open: ' + str([(g['kind'], g['body'].split('::', 1)[1], g.get('block')) for g in left][:3]))
    require(effect_gate.rendered_only(data, FIELD), 'text buffer read outside its render')
    return proved


if __name__ == '__main__':
    run(SimpleNamespace(check=check), CASES, PROMPT, None, whole=True)
