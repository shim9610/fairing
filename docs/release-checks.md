# Release archive checks

The first published beta, `0.1.0-beta.2`, went to crates.io on November 30, 2026.
The [release tag](https://github.com/shim9610/fairing/tree/v0.1.0-beta.2)
identifies the source for both crates. The [release preflight](https://github.com/shim9610/fairing/actions/runs/46408876123)
ran in `verify` mode. Cargo uploaded `fairing-widgets` and then `fairing` from
the clean tagged checkout, and the crates.io checksums matched the upload archives.

## Publish a reviewed beta

The [Publish crates workflow](../.github/workflows/publish.yml) is manually
dispatched from `main`. Enter the release tag and choose a mode:

| Mode | Action |
| --- | --- |
| `verify` (default) | Check the tag and CI, seal both archives with SHA-256 digests, and test those exact archives on a runner with no registry credential. |
| `bootstrap` | Run verification, then publish with the `crates-io` environment's token. Use for the first release. |
| `trusted` | Run verification, then publish with a short-lived OpenID Connect (OIDC) token. Configure both crates as trusted publishers first. |

The tag must match the workspace version and point to a commit already merged
into `main`. Audit, the minimum supported Rust version (MSRV) check, GUI tours,
UI histories, proofs, Miri, assurance-gate and the three CodeQL analyses must
have succeeded on that exact commit. A pending
or failed rerun blocks publication. Verification resolves the tag to a commit;
the publication job rechecks the tag and CI and requires that same commit before
uploading. A changed tag blocks publication. Existing tags are not moved.
Ferrocene source compatibility runs on its own schedule. The publication
workflow's required checks are listed in [the release validator](../tools/release_check.py).

The release commit dates its section of the [changelog](../CHANGELOG.md), and moves the
version and the documentation links in the three READMEs, the guide and `SECURITY.md` to
the version being released, so that the archives name themselves. It also takes out the
notes there that the checkout is not on crates.io yet.

After the candidate is merged and its CI passes, tag that exact commit as
`v<workspace-version>`. Publication tools run from `main` and build the selected tagged
commit. The historical `v0.1.0-beta.1` tag points to
`d22d28c823f4570014349a5733a5afdfa41aac4b`. It predates the authentication fixes
and the replacement of the unmaintained `chrono` dependency with `jiff`.
See the [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0543.html).

The workflow packages only `fairing-widgets` and `fairing` with the lockfile and
all features. After archive verification, the publisher downloads the sealed
artifact by ID, confirms the source commit and both SHA-256 digests, and sends
the exact bytes to crates.io in dependency order. The publisher runs the
workflow revision's uploader without building candidate code. `xtask`, `fairing-fixed-heap` and `verification`
remain unpublished. The workflow serializes publication runs and does not publish
on pushes or tag creation.

### Token-based publishing

1. Sign into [crates.io](https://crates.io/) with `shim9610` and verify the account's
   email. Check that both crate names are available or owned by this account.
2. In [repository environments](https://github.com/shim9610/fairing/settings/environments),
   configure `crates-io` to permit deployment from `main` only.
3. Create a short-lived token in [crates.io token settings](https://crates.io/settings/tokens)
   with publication rights for the two crate names. New names need permission
   to create those crates. Store it as the environment secret
   `CARGO_REGISTRY_TOKEN`; do not put it in a workflow input, Git or a chat message.
4. Run `Publish crates` from `main` with mode `verify`. Inspect the
   `release-preflight` artifact, including the source commit, archive hashes,
   toolchain. Inspect the test logs in `release-verification`. Start a run
   in `bootstrap` mode to have the workflow verify and publish its own sealed pair.
5. Confirm both versions on crates.io and check their docs.rs builds.

If an upload is interrupted, re-run only failed jobs from the same run to reuse
the sealed archives. The uploader skips a crate if its public index checksum
matches and rejects a yanked version or a different checksum. The shell upload
waits for the registry to confirm the widgets checksum.

### Later releases: trusted publishing

After both crates exist, add a GitHub trusted publisher in each crate's settings:

| Field | Value |
| --- | --- |
| Repository owner | `shim9610` |
| Repository | `fairing` |
| Workflow filename | `publish.yml` |
| Environment | `crates-io` |

Use mode `trusted` for subsequent releases. Only the publication job has
`id-token: write`; the pinned authentication action obtains and revokes the
temporary registry token. Revoke the bootstrap token and remove its environment
secret after switching. A failed OIDC login does not fall back to that secret.

See the [crates.io trusted publishing documentation](https://crates.io/docs/trusted-publishing)
and [Cargo publication reference](https://doc.rust-lang.org/cargo/commands/cargo-publish.html).
The initial publication requires an API token because trusted publisher
configuration requires an existing crate.

## Local archive checks

Run from the repository root with Python 3.12+, rustup and the normal all-feature
Rust/system build inputs:

```sh
python3 tools/package_check.py
```

For an uncommitted local review, add `--allow-dirty`. CI runs without that option
after the strict audit and rejects dirty package inputs. This command builds and
tests archives; it does not publish to a registry.

To test an existing pair of sealed archives without repackaging it:

```sh
python3 tools/package_check.py --archives /path/to/archives --version 0.3.0-beta.1
```

## What is checked

1. `cargo package --locked -p fairing-widgets -p fairing --all-features` creates
   and verifies both archives locally. In the publication workflow, packaging
   seals the archives first and the separate verify job tests the sealed bytes.
2. The script extracts the `.crate` files into a temporary directory outside the
   checkout. It runs `cargo test` on the extracted widgets crate and all-feature
   `cargo test` on the extracted shell, including unit, integration and API doctests.
3. A standalone application is created beside those extracts. Its source is
   `tools/package_consumer.rs`: it uses the public bridge traits, submits a shell
   command, and verifies rendered screen text through the headless harness.
4. The consumer runs with no default features, the default feature set, and all
   public features. Cargo metadata must identify both dependencies as the extracted
   archives, never the source checkout. The external project also checks formatting.

Temporary manifests patch `fairing-widgets` to its extracted archive and update only
temporary lockfiles, seeded from the package lockfile. This tests the two candidate
archives together before their versions are available on crates.io. Other dependencies keep their
pinned versions and registry identities. Package construction uses the repository
lockfile, and extracted tests/consumers use offline,
locked resolution after their temporary lockfiles are prepared. Repository manifests,
lockfiles and Cargo source configuration are not rewritten.
The script rejects new third-party identities/versions in temporary resolution and
checks that the repository lockfile hash is unchanged.

## Fresh consumer resolution on the minimum Rust version

Install the declared minimum toolchain and the pinned `cargo-deny`, then run:

```sh
python3 tools/fresh_consumer_check.py
```

This separate CI gate extracts both archives and creates an external application
without a lockfile. It resolves permitted registry versions online, runs the
minimal/default/all-feature consumer with the declared minimum Rust version,
and checks advisories, bans, licences and sources with `deny.toml` for its
configured Linux targets. The candidate sibling uses a local patch.
The repository lockfile is unchanged. Logs, the newly resolved lockfile, metadata,
archive hashes and results are retained under `target/fresh-consumer-check/`.
Use `--allow-dirty` for local uncommitted reviews.

## Guide tests and package tests

The full guide reads `docs/guide/` outside the `fairing` crate directory. Those
pages and `src/guide_probe.rs` are intentionally absent from the release archive.
The audit sets `RUSTDOCFLAGS="--cfg fairing_repo_docs"` for its all-feature tests;
the Ferrocene compatibility test command uses the same explicit gate.

For a focused repository-guide run:

```sh
RUSTDOCFLAGS="--cfg fairing_repo_docs" \
  cargo test --locked -p fairing --all-features --doc
```

Ordinary archive doctests do not enable that cfg, and still test the public API
examples. The package script overrides inherited repository rustdoc flags with
`-D warnings` so excluded pages cannot be enabled accidentally. Font-warning tests
register valid egui-bundled font data in the Strong family and also exercise
unreadable-font rejection; they do not require the repository's example fonts.

## Evidence and scope

Logs, archive SHA-256 hashes, toolchain identity and command exit codes are retained
under `target/package-check/`, including a `summary.json`. The CI job uploads this
directory as the `package-check` artifact even on failure.

CI artifacts are temporary: 90 days for `release-preflight`, 14 days for
package/assurance results and 7 days for tours. For a release or customer
verification delivery, export the selected run's
logs and artifacts to the project's retained evidence storage before they expire.
Include the source commit, lockfile and toolchain identities, feature/platform
configuration, test results, and applicable proof receipts and unresolved anomalies.
Preserve that bundle with the delivered version; ordinary development CI retention
is not the release evidence archive.

These checks cover the current host toolchain, packaged test suite and headless
consumer. They do not open a window, validate GPU presentation, publish either
crate, or test downloading the candidate sibling from crates.io. Publish the
widgets dependency before the shell.
