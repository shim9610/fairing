#!/usr/bin/env python3
"""Offline regression checks for the sealed release handoff."""

import hashlib
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from package_check import check

from release_upload import CRATES, archive_members, load_archives, publish

VERSION = "0.1.0-beta.2"
COMMIT = "a" * 40


def fixture(name, commit=COMMIT, dirty=False):
    manifest = f"""[package]
name = "{name}"
version = "{VERSION}"
readme = "README.md"
rust-version = "1.95"
[dependencies]
alias = {{ package = "upstream", version = "0.5", default-features = false }}
"""
    members = {
        "Cargo.toml": manifest.encode(),
        ".cargo_vcs_info.json": json.dumps({"git": {"sha1": commit} | ({"dirty": True} if dirty else {})}).encode(),
        "README.md": b"Verified readme\n",
    }
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w:gz") as archive:
        for path, data in members.items():
            entry = tarfile.TarInfo(f"{name}-{VERSION}/{path}")
            entry.size = len(data)
            archive.addfile(entry, io.BytesIO(data))
    return stream.getvalue()


class ReleaseUploadTest(unittest.TestCase):
    def test_exact_archive_bytes_are_sent_in_dependency_order(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sealed = {name: fixture(name) for name in CRATES}
            for name, data in sealed.items():
                (root / f"{name}-{VERSION}.crate").write_bytes(data)
            hashes = [hashlib.sha256(data).hexdigest() for data in sealed.values()]
            archives = load_archives(root, f"v{VERSION}", COMMIT, hashes)
            received = {}

            def registry(host, method, path, *, body=None, headers=None):
                if method == "GET":
                    self.assertEqual(host, "index.crates.io")
                    self.assertNotIn("Authorization", headers)
                    name = path.rsplit("/", 1)[1]
                    if name not in received:
                        return 404, b""
                    return 200, json.dumps({"vers": VERSION, "cksum": received[name], "yanked": False}).encode()
                self.assertEqual((host, method, path), ("crates.io", "PUT", "/api/v1/crates/new"))
                self.assertEqual(headers["Authorization"], "fixture-token")
                header_size, = struct.unpack_from("<I", body)
                meta = json.loads(body[4:4 + header_size])
                archive_size, = struct.unpack_from("<I", body, 4 + header_size)
                data = body[8 + header_size:]
                self.assertEqual(meta["readme"], "Verified readme\n")
                self.assertEqual(meta["rust_version"], "1.95")
                self.assertEqual(meta["deps"][0]["explicit_name_in_toml"], "alias")
                self.assertFalse(meta["deps"][0]["default_features"])
                self.assertEqual(archive_size, len(data))
                self.assertEqual(data, sealed[meta["name"]])
                received[meta["name"]] = hashlib.sha256(data).hexdigest()
                return 200, b"{}"

            publish(archives, "fixture-token", registry)
            self.assertEqual(list(received), list(CRATES))
            publish(archives, "fixture-token", registry)
            # A corrupt second archive must fail validation before any network call.
            (root / f"fairing-{VERSION}.crate").write_bytes(b"replacement")
            with self.assertRaisesRegex(ValueError, "checksum"):
                load_archives(root, f"v{VERSION}", COMMIT, hashes)

    def test_archive_members_cannot_alias_or_overwrite_a_sibling_package(self):
        cases = [
            ("fairing-1.0.0/Cargo.toml", "fairing-widgets-1.0.0/Cargo.toml"),
            ("fairing-1.0.0/Cargo.toml", "fairing-1.0.0/./Cargo.toml"),
        ]
        for paths in cases:
            with self.subTest(paths=paths):
                stream = io.BytesIO()
                with tarfile.open(fileobj=stream, mode="w") as archive:
                    for path in paths:
                        archive.addfile(tarfile.TarInfo(path))
                stream.seek(0)
                with tarfile.open(fileobj=stream) as archive:
                    with self.assertRaisesRegex(ValueError, "Invalid path, duplicate"):
                        archive_members(archive, "fairing-1.0.0")

    def test_archive_checks_reject_credential_bearing_environment(self):
        for name in ("CARGO_REGISTRY_TOKEN", "CARGO_REGISTRIES_CRATES_IO_TOKEN"):
            with self.subTest(name=name), patch.dict(os.environ, {name: "fixture-token"}):
                with self.assertRaisesRegex(RuntimeError, "credential-free"):
                    check(archives=Path("."), version=VERSION)

    def test_build_script_receives_no_registry_credential(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text(
                '[package]\nname = "archive-check-canary"\nversion = "0.1.0"\nedition = "2021"\n'
            )
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text("pub fn canary() {}\n")
            (root / "build.rs").write_text(
                'fn main() { for (name, _) in std::env::vars_os() {'
                ' let name = name.to_string_lossy();'
                ' assert!(!(name.starts_with("CARGO_REGISTR") && name.ends_with("_TOKEN"))); } }'
            )
            for command in (["package", "--offline"], ["test", "--offline"]):
                result = subprocess.run(
                    ["cargo", *command], cwd=root, text=True, capture_output=True, timeout=120,
                )
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_source_identity_is_checked_even_with_the_right_digest(self):
        for label, options, error in (
            ("other commit", {"commit": "b" * 40}, "source identity"),
            ("dirty checkout", {"dirty": True}, "dirty checkout"),
        ):
            with self.subTest(label), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                hashes = []
                for name in CRATES:
                    data = fixture(name, **options)
                    (root / f"{name}-{VERSION}.crate").write_bytes(data)
                    hashes.append(hashlib.sha256(data).hexdigest())
                with self.assertRaisesRegex(ValueError, error):
                    load_archives(root, f"v{VERSION}", COMMIT, hashes)


if __name__ == "__main__":
    unittest.main()
