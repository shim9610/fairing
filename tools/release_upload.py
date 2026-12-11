#!/usr/bin/env python3
"""Check sealed release archives and upload their bytes without invoking Cargo."""

import argparse
import gzip
import hashlib
import http.client
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import struct
import tarfile
import time
import tomllib


CRATES = ("fairing-widgets", "fairing")
API_HOST = "crates.io"
INDEX_HOST = "index.crates.io"
MAX_ARCHIVE = 10 * 1024 * 1024
MAX_UNPACKED = 64 * 1024 * 1024
MAX_MEMBERS = 4096


def open_crate(stream):
    with gzip.GzipFile(fileobj=stream) as compressed:
        data = compressed.read(MAX_UNPACKED + 1)
    if len(data) > MAX_UNPACKED:
        raise ValueError("Crate expands beyond the verification limit")
    return tarfile.open(fileobj=io.BytesIO(data), mode="r:")


def archive_members(archive, prefix):
    entries = {}
    total = 0
    for entry in archive:
        path = PurePosixPath(entry.name)
        total += entry.size
        if (path.is_absolute() or not path.parts or path.parts[0] != prefix
                or ".." in path.parts or path in entries
                or not (entry.isreg() or entry.isdir()) or entry.size < 0
                or total > MAX_UNPACKED or len(entries) >= MAX_MEMBERS):
            raise ValueError("Invalid path, duplicate, link or oversized crate archive")
        entries[path] = entry
    return entries


def member(archive, entries, name):
    path = PurePosixPath(name)
    if path.is_absolute() or ".." in path.parts:
        raise ValueError("Invalid archive member path")
    entry = entries.get(path)
    if entry is None or not entry.isreg() or entry.size > MAX_ARCHIVE:
        raise ValueError("Missing or invalid archive member")
    with archive.extractfile(entry) as source:
        return source.read().decode("utf-8")


def dependencies(manifest, target=None):
    for kind, table in (
        ("normal", "dependencies"), ("dev", "dev-dependencies"), ("build", "build-dependencies")
    ):
        for key, spec in manifest.get(table, {}).items():
            spec = {"version": spec} if isinstance(spec, str) else spec
            if not spec.keys() <= {"version", "package", "features", "optional", "default-features"}:
                raise ValueError("Unsupported dependency source or metadata in archive")
            yield {
                "name": spec.get("package", key),
                "explicit_name_in_toml": key if "package" in spec else None,
                "version_req": spec["version"],
                "features": spec.get("features", []),
                "optional": spec.get("optional", False),
                "default_features": spec.get("default-features", True),
                "target": target,
                "kind": kind,
                "registry": None,
            }


def metadata(data, name, version, commit):
    prefix = f"{name}-{version}"
    with open_crate(io.BytesIO(data)) as archive:
        entries = archive_members(archive, prefix)
        manifest = tomllib.loads(member(archive, entries, f"{prefix}/Cargo.toml"))
        vcs = json.loads(member(archive, entries, f"{prefix}/.cargo_vcs_info.json"))["git"]
        package = manifest["package"]
        if (package["name"], package["version"], vcs["sha1"]) != (name, version, commit):
            raise ValueError("Archive package or source identity differs from the release")
        if vcs.get("dirty"):
            raise ValueError("Release archive was built from a dirty checkout")
        deps = list(dependencies(manifest))
        for target, tables in manifest.get("target", {}).items():
            deps.extend(dependencies(tables, target))
        readme = package.get("readme")
        return {
            "name": name,
            "vers": version,
            "deps": deps,
            "features": manifest.get("features", {}),
            "authors": package.get("authors", []),
            "keywords": package.get("keywords", []),
            "categories": package.get("categories", []),
            "badges": manifest.get("badges", {}),
            "readme": member(archive, entries, f"{prefix}/{readme}") if readme else None,
            "readme_file": readme or None,
            **{
                key.replace("-", "_"): package.get(key)
                for key in (
                    "description", "documentation", "homepage", "repository", "license",
                    "license-file", "links", "rust-version",
                )
            },
        }


def load_archives(directory, tag, commit, hashes):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[1-9][0-9]*)?", tag):
        raise ValueError("Invalid release tag")
    if not re.fullmatch(r"[0-9a-f]{40}", commit) or len(hashes) != len(CRATES):
        raise ValueError("Invalid source commit or archive list")
    version = tag[1:]
    archives = []
    for name, expected in zip(CRATES, hashes, strict=True):
        path = directory / f"{name}-{version}.crate"
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Missing regular archive for {name}")
        with path.open("rb") as stream:
            data = stream.read(MAX_ARCHIVE + 1)
        digest = hashlib.sha256(data).hexdigest()
        if len(data) > MAX_ARCHIVE or digest != expected:
            raise ValueError(f"Archive checksum or size mismatch for {name}")
        archives.append((metadata(data, name, version, commit), data, digest))
    return archives


def framed_body(meta, data):
    header = json.dumps(meta, separators=(",", ":")).encode("utf-8")
    return struct.pack("<I", len(header)) + header + struct.pack("<I", len(data)) + data


def http_request(host, method, path, *, body=None, headers=None):
    connection = http.client.HTTPSConnection(host, timeout=30)
    try:
        connection.request(method, path, body=body, headers={
            "User-Agent": "Fairing release (https://github.com/shim9610/fairing)", **(headers or {}),
        })
        response = connection.getresponse()
        return response.status, response.read(2 * 1024 * 1024)
    finally:
        connection.close()


def registry_has(meta, digest, request):
    name = meta["name"]
    status, body = request(INDEX_HOST, "GET", f"/{name[:2]}/{name[2:4]}/{name}",
                           headers={"Cache-Control": "no-cache"})
    if status == 404:
        return False
    if status != 200:
        raise RuntimeError(f"Sparse index lookup failed for {name} (HTTP {status})")
    for line in body.splitlines():
        record = json.loads(line)
        if record["vers"] == meta["vers"]:
            if record["cksum"] != digest or record["yanked"]:
                raise ValueError(f"Existing {name} version is yanked or has a different checksum")
            return True
    return False


def publish(archives, token, request=http_request, sleep=time.sleep):
    # Check conflicts for both packages before attempting either upload. Matching
    # entries allow resuming after an interrupted publication of the first crate.
    available = [registry_has(meta, digest, request) for meta, _, digest in archives]
    for (meta, data, digest), already_published in zip(archives, available, strict=True):
        if already_published:
            print(f"{meta['name']} {meta['vers']} already has the verified checksum")
            continue
        status, response = request(
            API_HOST, "PUT", "/api/v1/crates/new", body=framed_body(meta, data),
            headers={"Authorization": token, "Accept": "application/json",
                     "Content-Type": "application/octet-stream"},
        )
        if status != 200 or json.loads(response).get("errors"):
            raise RuntimeError(f"Upload failed for {meta['name']} (HTTP {status})")
        for _ in range(24):
            if registry_has(meta, digest, request):
                print(f"Published {meta['name']} {meta['vers']} with verified checksum")
                break
            sleep(5)
        else:
            raise RuntimeError(f"Sparse index has not confirmed {meta['name']}; retry the same archives")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("check", "publish"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("commit")
    parser.add_argument("sha256", nargs=len(CRATES))
    args = parser.parse_args()
    try:
        archives = load_archives(args.directory, args.tag, args.commit, args.sha256)
        if args.mode == "publish":
            token = os.environ.get("CARGO_REGISTRY_TOKEN")
            if not token or not token.isascii() or not token.isprintable() or any(c.isspace() for c in token):
                raise ValueError("A valid crates.io publication credential is required")
            publish(archives, token)
        else:
            print("Release archive hashes, source commit and package identities checked")
    except (OSError, EOFError, ValueError, RuntimeError, KeyError, TypeError, tarfile.TarError,
            http.client.HTTPException) as error:
        # Error messages from our checks contain no credentials. Third-party
        # exceptions can include remote data or HTTP header values.
        if type(error) in (ValueError, RuntimeError) and not isinstance(error, json.JSONDecodeError):
            raise SystemExit(str(error)) from None
        raise SystemExit(f"Release archive operation failed ({type(error).__name__})") from None


if __name__ == "__main__":
    main()
