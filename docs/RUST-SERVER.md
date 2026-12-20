# The Rust server

This repository's server is a rewrite in Rust of the original Go server of
[ddvk/rmfakecloud](https://github.com/ddvk/rmfakecloud). This page states what it keeps from the Go server, where it
differs on purpose, how it is checked, and where its code is. The Go sources stay in the tree (`cmd/`, `internal/`)
as the reference the parity check runs against.

## What stays the same

The environment variables, the data folder's layout, the format of every token and the command line are the Go
server's. An existing data folder and the reMarkables paired with it keep working with the same `JWT_SECRET_KEY`, and
the parity check proves that each server reads the folder the other one wrote.

## How it is checked

| Check | What it covers | Command |
|---|---|---|
| Unit tests | Storage, hash tree, tokens, files the Go server wrote (a token, a profile, a cache file), PDF export and `.rm` reading, calendar feeds, email, MQTT, the command line | `cargo test` |
| Parity | One scripted session of a reMarkable and the web ui, played against the Go server and the Rust server, every answer compared; then each server on the other's data folder | `tests/parity/run.sh <go binary>` |
| End to end | [rmapi](https://github.com/ddvk/rmapi) pairing, uploading, renaming, downloading and deleting, both ways with the web ui; the added features as two users; the MQTT signaling of screen share; the web ui in headless Chrome, light and dark and on a phone-sized screen | `tests/e2e/run.sh <rmapi binary>` |
| Lint | `cargo clippy --all-targets -- -D warnings` | |

The CI workflow runs all four on every push to `main`. [BUILDING.md](BUILDING.md) has the commands with their tools.

Run on a device: a reMarkable Paper Pro Move with software 3.29.1 pairs, syncs notebooks both ways, takes uploads,
deletes, unpairs and pairs again, converts handwriting, follows renames, moves, archiving and restoring done in the
web ui, and its pages render in the web ui.

Run against real servers on every change (CI's `services` job, tests named `real_` in
`src/real_services.rs`): Nextcloud over WebDAV, vsftpd over FTP and FTP with TLS, Mailpit over SMTP with TLS and with
STARTTLS and a login, NATS with a token, and RustFS for the S3 backup.

Not yet run against the real thing: AWS S3 itself (the request signing passes AWS's documented example), and the
reMarkable desktop and mobile apps.

## Intended differences from the Go server

Fixes; the parity check lists each one as a known difference:

- A fractional `textScale` in a document's settings no longer breaks PDF export (upstream #499). Every JSON file from a
  reMarkable is read leniently.
- A rename from the web ui keeps the document's fields the server does not know (tags and others) and writes the
  right file size into the index.
- Documents uploaded in the web ui report their type (`pdf`, `epub`), not their file name.
- Unpairing revokes the device's token and the user tokens made from it; device tokens carry the time they were issued
  (upstream #517, issue #502). A sync records when a device was active and never adds one: only pairing does.
- A new account gets a real empty root on its first sync 1.5 request (upstream #512).
- The browser extension's preflight requests are answered without a token (issue #384).

Other changes:

- After a rename, move, delete or new folder in the web ui, the reMarkables are told to sync. Go told them only after
  an upload.
- PDF export (rmapi's) gives the pages of a PDF in the order the reMarkable shows them, with pages added on the
  reMarkable as sheets with their template and deleted ones left out, puts ink on the page it was written on (upstream
  #484, issues #228 and #236), turns ink on landscape pages (upstream #483, issue #286), draws `.rm` 6 pages
  ([RENDERING.md](RENDERING.md)), and skips a page it cannot draw instead of failing.
- Files are written to a temporary file and renamed, so a crash cannot leave half a file.
- Security: the password hash is no longer part of any answer; adding an account cannot overwrite one; a local folder
  integration cannot leave its folder (`..`) or be pointed elsewhere from the web ui; screen share sessions and
  passcode resets belong to the account that started them; JSON requests are limited to 4 MiB; the MQTT access rules
  are checked when a message is delivered as well as when a client subscribes.
- WebDAV always lists with `Depth: 1` (issue #496) and uploads with a plain `PUT` with a length (issue #461).
- A document size of 0 in the index falls back to the sum of its files (issue #349).
- Half a TLS setting (only one of `TLS_CERT` and `TLS_KEY`) stops the server at start (upstream #511).
- Emails: the HTML body is encoded quoted-printable and headers outside ASCII are encoded (RFC 2047).
- `/health` answers `Working, N clients`, without the Go runtime's numbers.
- Files beside the web ui's `index.html` (`/robots.txt`) are served; Go answered with the index page.
- Accounts can be renamed; former names stay reserved and keep working for tokens issued under them.
- Deleting in the web ui moves a document to the trash, as the reMarkable does.
- `/sync/v3/check-files` reports the listed files this server does not have, and its reply carries the
  `x-goog-hash: crc32c=` header the reMarkable verifies; Go reports nothing missing and sends no checksum.
- `GET` and `PUT /sync/v3/root` answer with the same `x-goog-hash: crc32c=` header as `GET /sync/v4/root`.
- An uploaded blob is checked against the `crc32c` of its `x-goog-hash` header and refused with `400` when it
  differs, as the cloud's storage does; Go stored it unchecked. Each blob's crc is kept in the user's `.crc32c` file
  (beside `.tree`, a cache the Go server does not read), so a download reads the blob once.
- A change the server makes to a library (the web ui's new folders, uploads, renames, moves and deletes, Archive, Share, Obsidian and a new account's empty root) is committed with the rmapi
  library: the root keeps the schema it has, and `HASH_SCHEMA_VERSION` sets the schema of a new account's first root;
  every document in it gets the sum of its files as its size, a row a tablet wrote with another size included. Go
  writes every root in `HASH_SCHEMA_VERSION` and keeps the other documents' sizes as they were.

Kept as the Go server has them: account names lose `-` and other characters outside the Go sanitiser's set
(changing it would orphan existing accounts), and the Dropbox integration is the same placeholder that does
nothing.

## Known gaps

- The MQTT broker is its own: QoS 2 is delivered as QoS 1, and there are no retained messages, sessions or wills.
  Screen share signaling uses none of them.
- After an account is renamed, screen share over MQTT can need the reMarkable's next token refresh (at most three
  hours, or a restart of the reMarkable).
- Not ported yet: the Go repository's `history2git15` and `relinkfile15` tools (planned after the first release).
- `LOGFORMAT=json` writes `level`, `msg` and `time` only.
- Calendar feeds: repeating events are expanded by the `rrule` crate; an unusual feed can differ from the Go library.

## Where the code is

| Path | Holds |
|---|---|
| `src/main.rs`, `cli.rs`, `logging.rs`, `config.rs` | Start, the command line (`setuser`, `listusers`, `s3push`, `s3pull`, `root`, `blobs`, `backups`), the log, the settings |
| `src/sync.rs`, `supervise.rs` | The locks every part takes (a panic while one is held does not stop later requests), and the background loops' passes, each of which may panic without ending its loop |
| `src/auth.rs`, `user.rs` | The four kinds of token (device, user, web, storage address); accounts, passwords (argon2), revoked devices |
| `src/storage/` | Everything on disk: accounts, sync 1.0 documents (`mod.rs`), sync 1.5 blobs and the root (`blob.rs`), the hash tree, a read-only mirror of the library and its Go-compatible cache (`tree.rs`), changes made from the web ui (`docs15.rs`), one account's blobs as the store of the [rmapi library](https://github.com/MaymiPR/rmapi-rs) through which the server commits its changes (`remote.rs`) |
| `src/pages.rs` | Pages and PDFs drawn with the [rmapi library](https://github.com/MaymiPR/rmapi-rs) (`rmapi::lines` reads `.rm` pages, `rmapi::export` draws them): the templates folder, the fonts folder, `RM_PAGE_SIZE`, the export's options |
| `src/db.rs`, `events.rs`, `s3.rs`, `s3_backup.rs` | The SQLite database of history, emails, shares, devices and the archive; the events behind the live web ui and NATS; the S3 client, and the backup of the data folder to it (what goes, the encryption, the restore) |
| `src/hub.rs`, `mqtt.rs`, `state.rs` | Notifications to the reMarkables; the MQTT broker for screen share; pairing codes, passcode resets and screen share sessions, in memory |
| `src/integrations/`, `email.rs`, `hwr.rs` | WebDAV, FTP, local folder, webhook and calendar integrations; sending email; the MyScript proxy |
| `src/smb/` | The NAS source for Import files: a folder of an SMB 2 or 3 share read with the [smb2](https://crates.io/crates/smb2) crate, its time limits and plain reasons, Test connection (`mod.rs`); the in-process NAS of its tests (`fake.rs`) |
| `src/obsidian/` | The Obsidian integration, a port of rmObsidian: the LiveSync vault (`livesync.rs`, `vault.rs`), the reMarkable side (`account.rs`), the passes (`engine.rs`, `notebooks.rs`, `notes.rs`), page text read and written (`rmtext.rs`, `mdline.rs`), merges (`merge.rs`, `difflib.rs`), notes as PDF (`mdpdf.rs`), pages as SVG (`svg.rs`), settings and state (`state.rs`), the runner and its api (`mod.rs`) |
| `src/paprika/` | The Paprika integration, a port of the rmPaprika Server: Paprika's cloud sync (`client.rs`), the lists and the rules of every change (`model.rs`), the aisles of common groceries (`common_items.rs`), the runner, the api of the rmPaprika app on the reMarkable and the web ui's api (`mod.rs`) |
| `src/link/` | The tablet link: the SSH client ([russh](https://github.com/Eugeny/russh) with ring), the keys and the pinned host key of each linked tablet, the places an action may write, and its admin routes (`api.rs`); `tablet/link.sh` is the dispatcher on the tablet |
| `src/api/` | The router and its sign-in checks (`mod.rs`), what the reMarkable calls (`device.rs`), the web ui's api (`ui.rs`, `features.rs`) |
| `ui/src/pages/` | The web ui's pages; `documents/` holds the reader and the dialogs of My files |
| `ui/src/ui/` | The web ui's own components: the shell (the rail on the left, and a bottom bar on a phone), dialogs, menus, icons, toasts, the live event stream |
| `tests/` | The parity check, the end-to-end check, and sample files: `.rm` pages from rmc and files the Go server wrote |

The web ui is built into the server's program when it is compiled, so the image and a release binary are one file.

## Upstream pull requests and issues

The pull requests of the original repository that change what the server does are in this server, as follows.

| Pull request | What | Here |
|---|---|---|
| #434, #455, #505, #506, #507, #509, #520, #521, #522 | MyScript host, ICE server addresses, notifications per device, 412 on a stale root, three days of calendar events, sync 1.5 users from the command line, screen share and MDM answers, local folder provider name | as merged upstream |
| #525, #526 | Calendar locations with line breaks and `GMT-0700` time zones, the MDM poll answered 404 | ported |
| #483, #484, #499, #511, #512, #517 | Ink on landscape pages, every page kept on export, fractional `textScale`, half a TLS setting, an empty root for new accounts, unpairing revokes the token | ported |
| #486 | Firefox USB access for screen share | in the web ui |
| #500, #501, #490, #491, #492, #469, #493, #479, #477, #480, #495 | Rename, move, upload by drag and drop, user administration, device list, pairing code refresh, gzip, log view, sorting | written for this web ui and server |
| #465, #471, #473, #478, #488, #392, #403, #441, #464 | Preview and `.rm` 6 rendering | written for this server ([RENDERING.md](RENDERING.md)) |

Not in this server: OIDC (#386, #454), passkeys (#475, #489), OPDS (#417), the templates browser
(#466; the server draws the reMarkable's templates instead, [RENDERING.md](RENDERING.md)), the EPUB viewer (#467) and switching to another user as an admin (#470).
