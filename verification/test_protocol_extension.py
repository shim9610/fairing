"""Compile a downstream-compatible but unreviewed change to the product trait."""
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from unittest.mock import patch

import responsibility
import state_schema
from validation import require


def main():
    root = state_schema.ROOT
    profile = 'minimal'
    policy = json.loads(responsibility.REVIEW.read_text())[profile]
    name = 'fairing::access::auth::Authenticator'
    with tempfile.TemporaryDirectory(dir=root / 'target') as temp:
        work = Path(temp)
        # Only copy tracked product inputs. Reuse dependency builds, never the
        # emitted inventory of the original workspace.
        tracked = subprocess.check_output(['git', 'ls-files', '-z'], cwd=root).decode().split('\0')
        for rel in tracked:
            if rel.startswith(('crates/', 'xtask/', '.cargo/', 'verification/')) or rel in (
                    'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'):
                source = root / rel
                if source.is_file():
                    (work / rel).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(source, work / rel)
        target = work / 'target'
        target.mkdir()
        (target / 'state-schema').symlink_to(root / 'target/state-schema', target_is_directory=True)
        auth = work / 'crates/fairing/src/access/auth.rs'
        marker = 'pub trait Authenticator {'
        original = auth.read_text()
        require(original.count(marker) == 1, 'Missing Authenticator mutation site')
        method = 'unreviewed_extension'
        def build_surface():
            with patch.object(state_schema, 'ROOT', work), patch.object(state_schema, 'OUT', target):
                state_schema.build(profile)
            doc = json.loads((target / profile / 'fairing.json').read_text())
            return responsibility.surface(doc, 'fairing')

        before = build_surface()
        require(all(policy['traits'].get(k) == v for k, v in before.items()),
                'Unmodified contract fixture did not match product')
        auth.write_text(original.replace(marker, marker + '\n    fn ' + method + '(&self) {}'))
        traits = build_surface()
        require(before.keys() == traits.keys() and
                {k for k in before if before[k] != traits[k]} == {name},
                'Mutation must affect only Authenticator')
        require(method in traits[name][1], 'Missing compiled extension')
        changed = dict(policy, traits=policy['traits'] | traits)
        try:
            responsibility.review(profile, changed, [], [])
        except AssertionError as e:
            require(str(e).startswith('Unreviewed minimal traits:') and name in str(e), str(e))
        else:
            raise AssertionError('New default method silently inherited a boundary')
    print('Compiled Authenticator extension rejected at contract review')


if __name__ == '__main__':
    main()
