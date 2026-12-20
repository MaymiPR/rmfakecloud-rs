# CLAUDE.md: instructions for working in rmfakecloud-rs

rmfakecloud-rs is a self-hosted sync cloud for reMarkable tablets (AGPL-3.0): a server in Rust (`src/`) with a web ui
(`ui/`, React) built into it, published as the image `ghcr.io/maymipr/rmfakecloud-rs`. It is a fork of ddvk/rmfakecloud,
whose Go server stays in `cmd/` and `internal/` as the reference. Read this page first, then
[CONTRIBUTING.md](CONTRIBUTING.md) and [docs/RUST-SERVER.md](docs/RUST-SERVER.md).

## The check

```text
scripts/check.sh                       lint, clippy, unit tests, the web ui build, the image build's files
scripts/check.sh --e2e /path/to/rmapi  also the end-to-end run (rmapi, the web ui in headless Chrome)
tests/parity/run.sh /tmp/rmfakecloud-go  the answers compared with the Go server
```

`scripts/check.sh` prints one `CHECK` line and exits 0 only when no step failed and none is incomplete. Run it
before every commit that is handed over and every push.

## Rules for a change

- `main` is the only long-lived branch besides `master`, which mirrors the original project and is never changed
  here. Work on `feature/<slug>`, `fix/<slug>` or `chore/<slug>`, and merge into `main` once CI passes on it:
  every push to `main` that passes CI publishes the image `edge`; a release tag publishes its version and moves
  `latest`. The program in the image is `/rmfakecloud-rs`.
- A commit has one imperative subject line of at most 72 characters and an optional body with what and why.
- Until release 1.2.0, a change's CHANGELOG lines go in a new file in `changelog.d/`, never in `CHANGELOG.md`
  itself: [changelog.d/README.md](changelog.d/README.md) has the name and format.
- A change to what the server does has a test; a change to the web ui has a step in `tests/e2e/ui/`. A change to
  what a reMarkable sees or loses runs on a device before a release.
- The data folder's layout, the settings' names and the tokens are the Go server's and stay compatible: the parity
  check proves it. The frozen identity in CONTRIBUTING.md never changes without a migration.
- When a reMarkable behaves differently from the model, make the server log what it sees before changing what it
  does.
- Documents follow the reference voice: present tense, no logs or dated notes, no em or en dashes; every command in
  a document is checked against its program's official documentation and linked.

## Never

- Never write a host name, address, device id, account name, e-mail address or token of a real installation into a
  tracked file, a commit message, an issue or a log excerpt. Examples use `example.com`, the addresses of RFC 5737
  and `CHANGE_ME`.
- Never commit anything of reMarkable's: firmware, templates, fonts, icons or a user's documents.
- Never push a tag, publish a release, change the repository's settings or delete an image without the owner's
  approval for that action.
