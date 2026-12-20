# Contributing to rmfakecloud-rs

How to build, test, change and release. The repository follows the layout, naming and document rules of the
maintainer's other repositories, described in rmObsidian's
[STANDARDS.md](https://github.com/MaymiPR/rmObsidian/blob/main/STANDARDS.md); the differences are at the end.
[CLAUDE.md](CLAUDE.md) is the short form for a session.

## The one rule

A reMarkable's documents are someone's notes. A change to what the server stores, sends to a reMarkable or removes
runs on a device before it is released; the tests prove the logic, only a reMarkable proves what a reMarkable does.

## Build and test

The tools and commands are in [docs/BUILDING.md](docs/BUILDING.md). In short:

```sh
scripts/check.sh                       # lint, clippy, unit tests, the web ui build, the image build's files
scripts/check.sh --e2e /path/to/rmapi  # also the end-to-end run
```

| Where | Covers |
|---|---|
| unit tests in `src/` | storage, hash tree, tokens, files the Go server wrote, PDF export and `.rm` reading, email, MQTT, calendar feeds, the command line, the Paprika integration against a Paprika inside the test |
| `tests/parity/` | one scripted session against the Go server and the Rust server, every answer compared |
| `tests/e2e/` | rmapi against the server, the added features as two users (`features.py`), the web ui in headless Chrome (`ui.py`, its steps in `ui/` by area), with a stand-in for Paprika (`fake_paprika.py`; `RM_PAPRIKA_API` points the server at it) |
| `src/real_services.rs` | the integrations, email, NATS and the S3 backup against real servers; run by CI's `services` job, skipped elsewhere (each reads its server's address from an `RM_IT_*` variable) |
| `tests/fixtures/` | `.rm` sample pages from rmc's test suite, and files the Go server wrote |

A change to what the server does comes with a test. A change to the web ui comes with a step in `tests/e2e/ui/`, in the file of its area.

## Changing the code

1. Branch `fix/<slug>`, `feature/<slug>` or `chore/<slug>` from `main`.
2. Make the change, with its test.
   A change to [`tablet/link.sh`](tablet/link.sh) raises its `dispatcher=` number, with `DISPATCHER_VERSION` and
   `CURRENT_DISPATCHER` in [`src/link/mod.rs`](src/link/mod.rs), and pins the new number with the script's sha256
   (`git hash-object` is not it: `sha256sum tablet/link.sh` on the LF file) in `DISPATCHER_PIN` in
   [`src/link/tests.rs`](src/link/tests.rs). A branch that merges `main` after another took that number takes the
   next one.
   A change to a patch in `tablet/` (`*.qmd`) writes its new sha256 and the files it changes in
   [`tablet/firmware.txt`](tablet/firmware.txt), and a new reMarkable software version follows
   [docs/remarkable/firmware-update.md](docs/remarkable/firmware-update.md).
3. `scripts/check.sh` passes.
4. A change to what a reMarkable sees or loses runs on a device: say in the pull request which model and software.
5. Open a pull request into `main`; CI runs on it. Squash merge when it passes, with the CHANGELOG line in a new file
   in `changelog.d/` ([its format](changelog.d/README.md)) rather than in `CHANGELOG.md` itself. The merge publishes
   the image `edge`.
6. [Dependabot](.github/dependabot.yml) opens pull requests for new versions of crates, web ui packages, Actions
   and base images every week. They pass the same CI; merge them like any other change.

## When Vellum changes its signing key

Mods reads Vellum's package index only when its signature verifies against the key pinned in `src/mods/index.rs`
(`KEY_NAME`, `KEY`, and `KEY_SHA256` in its tests). The index names the key it is signed with
(`.SIGN.RSA.<key name>`). An index signed with another key, or with the same name and another key, is refused. Mods
then shows the daily check as failed and keeps the index it read before, so nothing unverified reaches a tablet.

1. Take the new public key from Vellum's own repository, `keys/` at a named commit, never from the index or a
   download page. Note the commit.
2. Take its sha256 with [`sha256sum`](https://www.gnu.org/software/coreutils/manual/html_node/sha2-utilities.html)
   `keys/<name>.rsa.pub`, from the file as committed, last newline included.
3. In `src/mods/index.rs`, replace `KEY_NAME`, `KEY` and `KEY_SHA256`, and the commit and sum in the module's doc
   comment. The tests in `src/mods/tests.rs` hold the key to its sum.
4. Note the change in a `changelog.d/` fragment under `### Fixed`. A release before the new key leaves Mods' check
   failing until it is updated: say so in the release notes.

## Security fixes

The same flow serves all six repositories of the project (this one, rmapi-rs, rmObsidian, rmPaprika,
rmfakecloud-proxy-rs and xovi-tripletap-rs):

1. A report arrives through **Report a vulnerability**. Answer within 7 days and open a draft security advisory for
   it in the repository it concerns: the server for accounts, tokens, storage and the tablet link; each client for
   its own code.
2. Make the fix in the advisory's private fork, or on a branch whose name, pull request title and commit messages
   say what changes in neutral words ("harden signed storage URLs"), never what could be done before. Tests as for
   any change.
3. Merge and release. The CHANGELOG line names the weakness only in the release that carries its fix, or after it.
4. Publish the advisory with the fixed version, and credit the reporter if they want that.

Never describe an unfixed weakness in a public issue, pull request, commit message, CHANGELOG entry or README.

## Making a release

1. `scripts/changelog.sh gather` moves the files of `changelog.d/` under `## Unreleased` (`--dry-run` shows what
   first); then `CHANGELOG.md` holds the version's entries there. Gather before the section is renamed to the version.
2. Open the checklist as an issue:
   `gh issue create --title "Release x.y.z checklist" --body-file .github/RELEASE_CHECKLIST.md`, and tick it.
3. Set the version in `Cargo.toml` (and run `cargo build` so `Cargo.lock` follows), date the CHANGELOG section as
   `## x.y.z (YYYY-MM-DD)`, commit and push `main`.
4. On approval, tag the commit with the version and a leading `v` (`v1.2.0`) and push the tag. Build and release
   checks the tag against `Cargo.toml`, whose version has no `v`, and publishes `ghcr.io/maymipr/rmfakecloud-rs:vx.y.z`
   for amd64 and arm64, and moves `latest` to it (a pre-release such as `v1.2.0-rc.1` gets its own tag only).
   Every release tag moves `latest`, so a fix to an older line (`v1.1.1` after `v1.2.0`) would move it back: tag the
   newest line last, or point `latest` at the newest release again afterwards.

The image's tags are `vx.y.z` for a release, `latest` for the newest release, and `edge` and `sha-<commit>` for every
change to `main` that passed CI.
The releases `1.0.0` and `1.1.0` were tagged without the `v`; their tags and images stay as they are.

## Repository layout

| Path | Holds |
|---|---|
| `src/` | the server ([docs/RUST-SERVER.md](docs/RUST-SERVER.md#where-the-code-is) maps it) |
| `ui/` | the web ui (React, Vite); built into the server's program |
| `tests/` | the parity and end-to-end checks and their sample files |
| `deploy/` | `compose.example.yml` and `env.example`, what a user copies |
| `docs/` | `INSTALL.md`, `CONFIGURATION.md`, `BUILDING.md`, `TROUBLESHOOTING.md`, `RENDERING.md`, `RUST-SERVER.md`, guides in folders, `branding/`, `screenshots/` |
| `scripts/` | `check.sh`, `make_screenshots.py`, the browser extension script, the device installer helper |
| `cmd/`, `internal/`, `go.mod` | the original Go server, the reference for the parity check |
| `.github/` | the workflows, Dependabot's settings, issue forms, pull request template, release checklist |

## Frozen identity

These never change without a migration the server performs itself, stated in the CHANGELOG: existing installations
and paired reMarkables depend on them.

| Item | Value |
|---|---|
| Image | `ghcr.io/maymipr/rmfakecloud-rs`; the program at `/rmfakecloud-rs`, data at `/data` |
| Settings | every environment variable in [docs/CONFIGURATION.md](docs/CONFIGURATION.md), the Go server's names |
| Data folder | `users/<name>/` with `.userprofile`, `sync/`, `archive/`; `users/.renamed.json`; `rmfakecloud.db` |
| Tokens | the four kinds of the Go server, signed with `JWT_SECRET_KEY` |
| Web ui api | `/ui/api/...` |
| Event subjects | `rmfakecloud.<user>.<kind>` |

## Deviations from the standard

- The repository is a fork with one part, a server, not the server, reMarkable and plugin parts of the standard's
  kind; STANDARDS.md is therefore linked, not copied.
- The Go sources of the original project stay in the tree as the reference of the parity check, until after the
  first release: then a Rust test against recorded answers of the Go server replaces the comparison, the two Go
  tools the documents still use (`history2git15`, `relinkfile15`) are ported to Rust, and the Go code is removed.
- The web ui (`ui/`) is JavaScript (React), because it runs in a browser.
- `tests/livesync/*.ts` is TypeScript, because it runs inside LiveSync's own library to check that the server writes
  what LiveSync reads.
- `tests/e2e/mqtt.cjs` is JavaScript, because it checks the server's broker with the MQTT library for Node.js
  (`mqtt`), pinned in its own package in `tests/e2e`.
- `tests/e2e/ui.py` and `scripts/make_screenshots.py` are Python, because they drive a browser with Playwright.
- `tests/e2e/features.py` and `tests/e2e/fake_paprika.py` are Python for now; they become a Rust test after the first
  release.
- The patches under `tablet/` are qmldiff (`.qmd`) and QML, and the setup scripts there are POSIX shell, because the
  reMarkable's interface is QML and its system runs a shell.
- The CI workflow builds Go and rmapi from source and installs playwright from PyPI, for the parity and end-to-end
  checks.
- There is no `scripts/bump_version.py`, `release_notes.py` or `check_repo.py`; the version lives in `Cargo.toml`
  only.
- The local check reports the dependency check as `deny=ci` when `cargo-deny` is not installed, because the
  maintainer's computer gets no tools installed for the checks; CI builds it at a fixed version and runs it.
- The dependency check passes by two advisories, named in `deny.toml` with their reason and looked at again by
  2027-03-18: the notices that `chrono` and `chrono-tz` are unmaintained, which name no defect, because the calendar,
  PDF and FTP libraries need both and the move to `jiff` comes after the release.
- Until release 1.2.0 is out, a pull request writes its CHANGELOG lines in a file of its own in `changelog.d/`
  (gathered by `scripts/changelog.sh`, checked by `scripts/check.sh` and Lint, reverted as
  [its README](changelog.d/README.md) says), because many pull requests open at once all edited the same lines of
  `CHANGELOG.md` and each merge put the others in conflict.
- Until release 1.2.0 is out, the ruleset on `main` does not require a branch to be up to date before it merges, for
  the same reason: each merge put every other open pull request behind. A branch is updated by merge only on a real
  conflict, and `main`'s CI is watched after each merge.
- CI also runs once a week, for the two dependency jobs and the fuzz job alone, because an advisory can be published
  against a dependency without any change here, and to fuzz each target for ten minutes instead of one.
