"""Compile isolated product mutations, then challenge the setting-write caller check.

Faults inside the kernel are rejected by Kani in setting_writes.prove. These
cases change who claims the gate-free origin or how a write reaches the backend.
"""
import setting_writes as proof
from test_credential_writes import run

KERNEL = 'crates/fairing/src/shell/setting_write.rs'
DISPATCH = 'crates/fairing/src/shell/settings_dispatch.rs'
# label: (file, old text or None to append, new text)
CASES = {
    'user write claims the restore origin': (
        DISPATCH, 'let origin = WriteOrigin::user(admission, airplane);',
        'let origin = { let _ = (admission, airplane); WriteOrigin::restore() };'),
    'restore origin claimed by a new caller': (DISPATCH, None, '''
impl Shell {
    pub(super) fn force_setting(&mut self, key: &SettingKey, on: bool) {
        self.send_bool_target(key, on, &WriteOrigin::restore());
    }
}
'''),
    'second submission of a built write': (DISPATCH, None, '''
impl Shell {
    pub(super) fn mute_again(&mut self, origin: &WriteOrigin) {
        if let Some(command) = WriteCommand::switch(&self.access, keys::AUDIO_MUTED, true, origin) {
            let _ = self.services.submit_write(command);
        }
    }
}
'''),
    'kernel hands out an unchecked write': (KERNEL, '''    /// Consume the command at the backend dispatch.''', '''    pub(crate) fn raw(on: bool) -> Self {
        Self(ServiceRequest::WifiEnabled(on))
    }

    /// Consume the command at the backend dispatch.'''),
}

if __name__ == '__main__':
    run(proof, CASES, KERNEL, 3)
