"""Compile isolated product mutations, then challenge the MIR confinement check directly.

Faults in the decisions themselves are rejected by Kani in credential_writes.prove.
These cases change which compiled path reaches a mutation, or where one is made.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import credential_writes as proof
import mediation as m
from validation import require

KERNEL = 'crates/fairing/src/access/credential_kernel.rs'
ACCESS = 'crates/fairing/src/access/mod.rs'
BYPASS = '''
#[cfg(feature = "settings")]
impl Access {
    pub(crate) fn remove_unchecked(&mut self, id: &str) {
        if let Some(admin) = self.authenticator.as_deref_mut().and_then(|a| a.admin()) {
            let _ = admin.remove(id);
        }
    }
}
'''
SECOND = '''
    pub(super) fn remove_again(&mut self, id: &str) -> AdminResult {
        self.admin.remove(id)
    }
}
'''
# label: (file, old text or None to append, new text)
CASES = {label: (KERNEL, *proof.MUTANTS[label]) for label in (
    'set_level: missing permission', 'set_level: ignored decision', 'set_level: wrong permission',
    'set_level: wrong account', 'set_level: wrong level', 'set_level: execute on denial',
    'set_level: inverted ceiling', 'set_level: wrong scope', 'set_secret: scope removed',
    'remove: scope removed', 'remove: permission removed', 'add: ceiling removed',
    'add: shadow check removed', 'set_secret: execute on denial', 'set_secret: wrong account',
    'add: execute on denial', 'add: wrong level', 'remove: execute on denial', 'remove: wrong account')} | {
    'mutation outside the kernel': (ACCESS, None, BYPASS),
    'second mutation inside the kernel': (KERNEL, '''        let result = self.admin.remove(id);
        self.settle(result)
    }
}
''', '''        let result = self.admin.remove(id);
        self.settle(result)
    }
''' + SECOND),
    'administrator lent out of the kernel': (KERNEL, '''    /// List again after a change''', '''    pub(super) fn lend(&mut self) -> &mut dyn CredentialAdmin {
        self.admin
    }

    /// List again after a change'''),
    'policy read outside the guard decisions': (KERNEL, '''    /// List again after a change''', '''    pub(super) fn policy(&self) -> Option<&dyn super::AccessPolicy> {
        self.guard.policy
    }

    /// List again after a change'''),
    'second administrator acquisition': (KERNEL, *proof.MUTANTS['administrator reached on refusal']),
}


def run(proof, cases, touched, baseline, whole=False):
    channel = m.install.PINS['kani_toolchain']
    sysroot = Path(subprocess.check_output(
        ['rustup', 'run', channel, 'rustc', '--print', 'sysroot'], text=True).strip())
    with tempfile.TemporaryDirectory(dir=m.OUT) as temp:
        root = Path(temp)
        for name in ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'crates', 'xtask', '.cargo'):
            src = m.ROOT / name
            if src.is_dir():
                shutil.copytree(src, root / name)
            elif src.exists():
                shutil.copy2(src, root / name)
        output = root / 'fairing.json'
        env = dict(os.environ, CARGO_INCREMENTAL='0', CARGO_TARGET_DIR=str(m.OUT / 'build'),
                   RUSTC_WORKSPACE_WRAPPER=str(m.OUT / 'driver'), FAIRING_MEDIATION_OUTPUT=temp,
                   CARGO_ENCODED_RUSTFLAGS='-Zalways-encode-mir',
                   LD_LIBRARY_PATH=os.pathsep.join([str(sysroot / 'lib'),
                                                   str(sysroot / 'lib/rustlib/x86_64-unknown-linux-gnu/lib')]))
        env.pop('RUSTFLAGS', None)

        def compiled():
            output.unlink(missing_ok=True)
            # Copied sources keep their times. A fresh inventory needs a rebuild of the crate.
            os.utime(root / touched)
            if whole:
                os.utime(root / 'crates/fairing-widgets/src/lib.rs')
            subprocess.run(['cargo', '+' + channel, 'check', '--locked', '--all-features',
                            '-p', 'fairing', '-p', 'fairing-widgets'], env=env, cwd=root, check=True)
            data = json.loads(output.read_text())
            if whole:
                return [data, json.loads((root / 'fairing_widgets.json').read_text())]
            return {'fairing::' + body['id']: body for body in data['bodies']}

        accepted = proof.check(compiled())
        require(baseline is None or baseline == len(accepted), 'Missing baseline proof')
        for label, edits in cases.items():
            # One defect is one edit, or several where the compiler needs them together.
            edits = [edits] if isinstance(edits[0], str) else list(edits)
            originals = {}
            try:
                for file, old, new in edits:
                    path = root / file
                    current = path.read_text()
                    originals.setdefault(path, current)
                    if old is not None:
                        require(current.count(old) == 1, 'Mutation site changed: ' + label)
                    path.write_text(current + new if old is None else current.replace(old, new))
                bodies = compiled()
            finally:
                for path, original in originals.items():
                    path.write_text(original)
            try:
                proof.check(bodies)
            except AssertionError as exc:
                print(label, 'rejected', str(exc)[:160], flush=True)
            else:
                raise AssertionError('Accepted mutation: ' + label)


if __name__ == '__main__':
    run(proof, CASES, KERNEL, 8)
