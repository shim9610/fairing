"""Compile isolated product mutations, then challenge the MIR proof directly."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import credential_writes as proof
import mediation as m
from validation import require

GATE = 'guard.allows("settings.credentials.set_level")'
WRITE = 'admin.set_level(&id, level)'
DENIAL = 'Err(admin_says::LEVEL_ABOVE.to_owned())'
MUTANTS = {
    'missing permission': ('!' + GATE + '\n                        || ', ''),
    'ignored decision': (GATE, '{ let _ = ' + GATE + '; true }'),
    'wrong permission': (GATE, GATE.replace('set_level', 'remove')),
    'wrong account': (WRITE, 'admin.set_level("other", level)'),
    'wrong level': (WRITE, 'admin.set_level(&id, Level(65535))'),
    'execute on denial': (DENIAL, WRITE),
    'inverted ceiling': ('!guard.fits(level)', 'guard.fits(level)'),
    'wrong scope': ('guard.in_scope(&entries, &id)', 'guard.in_scope(&entries, "other")'),
}


def main():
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
        source = root / 'crates/fairing/src/access/mod.rs'
        original = source.read_text()
        start = original.index('CredentialOp::SetLevel { id, level } => (')
        end = original.index('CredentialOp::Add {', start)
        arm = original[start:end]

        def compile_arm(code):
            source.write_text(original[:start] + code + original[end:])
            output.unlink(missing_ok=True)
            subprocess.run(['cargo', '+' + channel, 'check', '--locked', '--all-features',
                            '-p', 'fairing', '-p', 'fairing-widgets'], env=env, cwd=root, check=True)
            data = json.loads(output.read_text())
            return proof.unique((b for b in data['bodies'] if 'fairing::' + b['id'] == proof.OWNER),
                                'compiled admin body')

        require(len(proof.check(compile_arm(arm))) == 4, 'Missing baseline proof')
        for label, (old, new) in MUTANTS.items():
            require(arm.count(old) == 1, 'Mutation site changed: ' + label)
            body = compile_arm(arm.replace(old, new))
            try:
                proof.check(body)
            except AssertionError as exc:
                print(label, 'rejected', exc, flush=True)
            else:
                raise AssertionError('Accepted mutation: ' + label)


if __name__ == '__main__':
    main()
