<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/branding/rmfakecloud-banner-dark.svg">
    <img src="docs/branding/rmfakecloud-banner-light.svg" alt="rmfakecloud-rs: your own cloud for your reMarkable" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/MaymiPR/rmfakecloud-rs/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/MaymiPR/rmfakecloud-rs?color=2447B8&label=release"></a>
  <a href="https://github.com/MaymiPR/rmfakecloud-rs/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/MaymiPR/rmfakecloud-rs/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/MaymiPR/rmfakecloud-rs/pkgs/container/rmfakecloud-rs"><img alt="Image: ghcr.io/maymipr/rmfakecloud-rs" src="https://img.shields.io/badge/image-ghcr.io%2Fmaymipr%2Frmfakecloud--rs-2447B8"></a>
  <img alt="Supported: Paper Pro Move, reMarkable OS 3.29" src="https://img.shields.io/badge/supported-Paper%20Pro%20Move%2C%20OS%203.29-1d2333">
  <a href="LICENSE"><img alt="License: AGPL v3" src="https://img.shields.io/badge/license-AGPL--3.0-2447B8"></a>
  <a href="https://claude.com/claude-code"><img alt="Built with Claude Code" src="https://img.shields.io/badge/built%20with-Claude%20Code-D97757?logo=claude&logoColor=white"></a>
</p>

# rmfakecloud-rs

A cloud for reMarkable tablets that you run yourself: one Docker image with a server written in Rust that syncs your
reMarkables in place of reMarkable's cloud, shows your notebooks in the browser, and sets up and looks after each
tablet from a web page, with its mods, backups and reMarkable OS. It keeps an Obsidian vault and a Paprika account in
step with the tablet, for several people on one server.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-dark.png">
    <img src="docs/screenshots/hero.png" alt="The web app: Documents with folders, notebooks and PDFs" width="100%">
  </picture>
</p>

rmfakecloud-rs began as a fork of [rmfakecloud by ddvk](https://github.com/ddvk/rmfakecloud) and its contributors,
who worked out how a reMarkable talks to its cloud and built the original server. Here the server is rewritten in
Rust (hence the `-rs`) and the web app is new. It reads the original server's data folder in as it is, so paired
reMarkables keep working; going back to the original server with that folder is not supported.

> rmfakecloud-rs is an independent project. It is not affiliated with, endorsed by or sponsored by reMarkable AS.
> reMarkable is their name and only says which tablets the project works with. Pointing a reMarkable at your own
> server changes its system, at your own risk.

## What it does

The web app has four places in its rail on the left: **Tablet**, **Documents**, **Connections** and **Settings**. On a
phone they are the bottom bar. **Search** (`Ctrl K`) finds a tablet, a document, a setting, a page or a mod by name.

### Sync and documents

- **Sync for every reMarkable**, as reMarkable's cloud does: both sync protocols, notifications to every paired
  device, sending by email, handwriting conversion, screen sharing, passcode reset.
- **Your notebooks in the browser.** Pages are drawn with their layers, each pen's texture, typed text, lists and page
  template, on a sheet the size of the reMarkable they were written on ([how](docs/RENDERING.md)).
- **Files as on a computer.** Folders, search in names and in the text of notebooks, sorting, rename and move; drag a
  document onto a folder, or drop files from your computer onto one; download as a PDF with your notes or as a
  reMarkable file, one or many at once.
- **Nothing lost by accident.** Deleted documents go to a trash; archived ones leave the reMarkables and stay on the
  server until you restore them; each account's history says what changed.

### Your tablets from the page

**Settings**, **Devices and apps**, **Add a tablet** links a reMarkable over the home network, Tailscale or USB,
installs the cloud proxy ([rmfakecloud-proxy-rs](https://github.com/MaymiPR/rmfakecloud-proxy-rs)) and this server's
patches, and pairs it: nothing is typed on the tablet. The server gets an SSH key of its own that runs only the link's
fixed actions, and pins the tablet's host key ([remarkable/tablet-link.md](docs/remarkable/tablet-link.md)). The
administrator links and looks after every tablet on the server. Each linked tablet then has a page with five tabs:

- **Overview:** what needs you first, with the one fix next to it; **Upgrades**, one plan for the mods and the server
  packages, with the mods that stop working named before you start; the **Log**, each event in plain words; and
  **This tablet** for its name, its link and **Over Tailscale**.
- **Mods:** there once the **Mods** connection is added, which installs
  [Vellum](https://github.com/vellum-dev/vellum) on the tablet. Vellum's mods and this server's **Server packages** in
  one list, with **Discover**, **Installed** and **Upgrades** views, a preview of each mod's README, versions and what
  it needs, and one plan for everything chosen. The list is used only when Vellum's signature checks out.
- **Backups:** **Back up now** keeps the documents and settings on the server, with its progress; **Restore**,
  **Undo restore**, **Download** and **Load a backup**. The Wi-Fi passwords stay on the tablet.
- **reMarkable OS:** **Partition A** and **Partition B**, the one running and the standby one to go back to; a newer
  version from reMarkable with one **Install**, and a **Reboot** that is always its own press.
- **Tools:** a health check at the top, then **Link to this server** (**Sync now**, **Reconnect** after an OS update,
  this server's patches, the cloud proxy), **Server packages**, **On the tablet** (its own settings, its files, the
  sleep screen, screen share, **Keep awake**) and **When something is off** (restart the reMarkable UI, run without
  mods, rebuild the Hashtable).

An action the tablet cannot take now (away, low battery, the reMarkable UI restarted too often) can wait on the server
and run when it can, with **Cancel** on the page. **Glance** is one phone screen to keep on the home screen: how the
tablet is in one line, what needs you, **Back up now** and the last things that happened.

<p align="center">
  <img src="docs/screenshots/tablet.png" alt="A tablet's Overview tab: what needs you, its cards, Upgrades and the Log" width="100%">
</p>

### Server packages

The pieces this server installs on a tablet, updates, repairs and removes. They are listed under **Server packages**
in **Mods** and on **Tools**:

- **rmfakecloud-rs on the tablet:** this server's patches make the reMarkable's cloud settings a page with
  **Sync now**, the server's state and the Obsidian and Paprika syncs, and add **Archive to server**; pairing reads
  its code by itself.
- **rmTripletap** ([rmTripletap](https://github.com/MaymiPR/rmTripletap)): three presses of the power button start the
  mods again after an update or a crash.
- **rmConverter:** makes a notebook of a PDF or a PDF of a notebook on the tablet itself, with no server and no Wi-Fi
  ([usage/convert.md](docs/usage/convert.md)).
- **rmObsidian** (**Send to vault**) and the **rmPaprika** app, for the two connections below.
- **Tailscale:** reaches the tablet at its Tailscale address, at home or away.

Under **On the tablet**, **Keep awake** ([rmKeepAwake](https://github.com/MaymiPR/rmKeepAwake)) keeps the tablet from
sleeping while its switch is on or a Paprika timer runs. Never chosen by default; Paper Pro family only.

### Connections

Added under **Connections**, each on its own page; they show on every reMarkable of the account.

- **Obsidian:** vault notes arrive on the reMarkable as PDFs, notebooks come back as notes with their handwriting, and
  edits go both ways, with the vault synced by Self-hosted LiveSync; **Send to vault** puts a document into the
  vault's inbox ([usage/obsidian.md](docs/usage/obsidian.md)). The Obsidian plug-in is
  [rmObsidian](https://github.com/MaymiPR/rmObsidian).
- **Paprika:** the pantry, grocery lists and recipes of a Paprika account in the
  [rmPaprika](https://github.com/MaymiPR/rmPaprika) app, ticks going both ways, recipe steps with their timers, scaled
  and in US or metric units ([usage/paprika.md](docs/usage/paprika.md)).
- **Files:** import from a NAS (SMB share, read only), and browse, open and save to WebDAV, FTP, Dropbox, Google Drive,
  OneDrive or a folder on the server; send a page to Slack or a webhook; a calendar feed
  ([usage/integrations.md](docs/usage/integrations.md)).
- **Mods:** installs Vellum on a tablet and turns its **Mods** tab on, for the administrator.

### More than one person

Accounts with administrators. Each account has its own library, paired reMarkables and connections. The
administrator links and looks after every tablet on the server, whoever's it is: there is no tablet management per
account. Only administrators share a copy with another account (unless `RM_SHARING=all`) and reach the home network
from a connection (unless `RM_OUTBOUND_ALLOW` names the host).

<p align="center">
  <img src="docs/screenshots/reader.png" alt="A notebook open in the web app: one line written with each of the reMarkable's pens" width="49%">
  <img src="docs/screenshots/devices.png" alt="Devices and apps: a paired Paper Pro Move, and Add a tablet" width="49%">
</p>

## Supported tablets

Supported: the **reMarkable Paper Pro Move with reMarkable OS 3.29**, run on the maintainer's own (3.29.1) before each
release. The other models are built for, not tested. The pieces that change the reMarkable UI (this server's patches,
the server packages, pairing without typing) wait on any other OS version.

| Device | Sync | The tablet page |
|---|---|---|
| reMarkable Paper Pro Move | Supported on 3.29 | Supported on 3.29 |
| reMarkable Paper Pro | Built for, not tested | Built for, not tested |
| reMarkable 1 and 2 | Built for, not tested (the original project synced them up to 3.27.1) | Built for, not tested; no partitions tab and no Keep awake |
| reMarkable Paper Pure | Built for, not tested | Built for, not tested |

Run only against a stand-in, not yet on a real tablet: **Restore**, **Over Tailscale** and the **reMarkable OS** tab's
install and switch. **Install anyway**, for an OS version not tested, is built and stays off. Dropbox, Google Drive,
OneDrive and Slack are tested against stand-ins of their APIs, not yet with a real account; the NAS against an
in-process SMB server. If one does not work, please open an
[issue](https://github.com/MaymiPR/rmfakecloud-rs/issues/new/choose) with what you did and the lines of the server
log around it (**Settings**, **Server**, **Log**, **Copy all**), with tokens and addresses removed.

## Quick start

You need a machine with Docker Compose that is always on (a Raspberry Pi 4 or 5 is enough), an HTTPS address for it, and SSH
on your reMarkable (developer mode on the Paper Pro family). [docs/INSTALL.md](docs/INSTALL.md) has every step with
its check; in short:

1. **Start the server:**

   ```sh
   mkdir -p ~/rmfakecloud/data && cd ~/rmfakecloud
   sudo chown 65532:65532 data
   curl -fsSLo compose.yml https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/compose.example.yml
   curl -fsSLo .env https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/env.example
   chmod 600 .env
   # in .env: JWT_SECRET_KEY (openssl rand -base64 48), STORAGE_URL, RM_HOME_NETWORKS
   # in compose.yml: the release's tag in place of CHANGE_ME, for example v1.2.0
   docker compose up -d
   ```

   The server runs as its own user (65532) with a read-only system and no privileges, so the `data` folder is given
   to it. A release is its tag; the releases up to `1.1.0` have no `v`. `latest` moves only when a release is
   published; `edge` follows `main` and is for testing.

2. **Put HTTPS in front of it**, for example with Caddy: `reverse_proxy localhost:3000` for your host name.
3. **Create your account** at your address with the one-time setup code from the log:
   `docker compose logs rmfakecloud | grep "setup code"`. That account administers the server.
4. **Add the reMarkable:** **Settings**, **Devices and apps**, **Add a tablet**. Over USB or Tailscale no password
   crosses the home network; on the home network, compare the fingerprint under **This tablet**, **Manage** with the
   one `ssh` shows over USB. **Other ways to connect** has a setup script and a pairing code
   ([remarkable/setup.md](docs/remarkable/setup.md)).

The image `ghcr.io/maymipr/rmfakecloud-rs` runs on amd64 and arm64. Docker Compose is the one supported way to run it.
Coming from the original server: change the image, give the `data` folder to 65532 once, and keep your data folder
and `JWT_SECRET_KEY` ([INSTALL.md](docs/INSTALL.md#moving-from-the-original-go-server)). The folder is read in as it
is; going back to the original server with it is not supported.

## Usage

| To | Do |
|---|---|
| Upload | **Upload**, or drop files on the page (into the open folder) or on a folder |
| Move | Drag documents onto a folder or onto a part of the path at the top, or choose them and **Move** |
| Download | Choose one or several and **Download**; PDF or reMarkable file |
| Delete | **Move to trash**; in **Trash**, **Restore** or **Delete forever** |
| Keep a document off the reMarkables | **Archive**; **Archive** under **Documents** restores it |
| Give someone a copy | Choose it, **Share**, and the account |
| Pair a reMarkable or an app | **Settings**, **Devices and apps** shows a one-time code; rename or unpair devices there too |
| Set up a tablet | **Settings**, **Devices and apps**, **Add a tablet** |
| Look after a tablet | **Tablet**: **Overview**, **Mods**, **Backups**, **reMarkable OS**, **Tools** |
| Connect Obsidian, Paprika or storage | **Connections**, **Add a connection** |
| Draw pages with the tablet's own templates and fonts | **Settings**, **Drawing pages** |
| Update the server | **Settings**, **Server** shows a newer release and the two lines that install it; it never updates itself |

Accounts can also be managed from the command line, inside the container:

```sh
docker exec rmfakecloud /rmfakecloud-rs listusers
docker exec rmfakecloud /rmfakecloud-rs setuser -u NAME -p PASSWORD -a
```

## Feature parity with reMarkable's cloud

| Feature | Supported | Notes |
| -------- | --------- | ----- |
| File synchronization (1.0) | Yes |  |
| File synchronization (1.5, 2, 3, 4) | Yes |  |
| [Send document by email](docs/CONFIGURATION.md#sending-documents-by-email) | Yes |  |
| [Handwriting recognition](docs/CONFIGURATION.md#handwriting-recognition) | Yes | With your own MyScript keys |
| Handwriting search | Yes | With your [MyScript keys](docs/CONFIGURATION.md#searching-handwriting): in the web app and in the reMarkable's own search. Typed text in the web app always |
| [Screen sharing](docs/CONFIGURATION.md#screen-sharing) | Yes |  |
| [Storage integrations](docs/usage/integrations.md) | Yes | WebDAV (tested against Nextcloud), FTP (tested against vsftpd), Dropbox, Google Drive, OneDrive, a folder on the server, a NAS |
| Messaging integrations | Yes | [Webhook](docs/usage/integrations.md#messaging-webhook), [Slack](docs/usage/integrations.md#slack), calendar (ICS) |
| Archive document to cloud | Yes | Every file and field the reMarkable syncs is kept as it sent it |
| [Passcode (PIN) reset](docs/usage/passcode-reset.md) | Yes | reMarkable 1 and 2 only |
| [Document rendering in the web app](docs/RENDERING.md) | Yes | PDFs with their notes, and notebooks |
| [Read on reMarkable browser extension](docs/usage/browser-extension.md) | Answered | With a copy of the extension set to your address; not yet tried with the extension itself |

## Configuration

Settings are environment variables, in `.env` beside `compose.yml`. The ones every installation sets:

| Variable | What it does |
|---|---|
| `JWT_SECRET_KEY` | Signs logins and paired devices, at least 32 bytes (`openssl rand -base64 48`). Unset, one is made once and kept in the data folder. Keep it: a new one means pairing every reMarkable again |
| `STORAGE_URL` | Your HTTPS address, as the reMarkable reaches it, without a port |
| `RM_HOME_NETWORKS` | Your home network, for linking a tablet over it (in a container the server cannot see its own network) |
| `RM_HTTPS_COOKIE` | `1` behind an HTTPS reverse proxy |
| `RM_TRUST_PROXY` | `1` behind a reverse proxy, so the log shows real addresses; `RM_TRUSTED_PROXIES` names the proxy when it does not connect from this machine itself (another container's own address, which the log names at the first forwarded request) |

Email, handwriting conversion, screen sharing, sharing between accounts, events for other programs and a live copy of
each account's profile, documents and archive in S3-compatible storage are in
[docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## The family

| Repository | What it is |
|---|---|
| [rmfakecloud-proxy-rs](https://github.com/MaymiPR/rmfakecloud-proxy-rs) | The cloud proxy on the tablet, in Rust: points it at this server and repairs itself after an OS update. The server installs it, and puts it in place of ddvk's Go proxy on a tablet that has that |
| [rmTripletap](https://github.com/MaymiPR/rmTripletap) | In Rust: three presses of the power button start xovi again. The server installs it, in place of the shell triple-tap where there is one |
| [rmKeepAwake](https://github.com/MaymiPR/rmKeepAwake) | Keep awake, the optional piece above, which the server installs |
| [rmapi-rs](https://github.com/MaymiPR/rmapi-rs) | The reMarkable file formats and a command line for a reMarkable cloud; this server uses its library for the sync 1.5 formats and rmConverter |
| [rmObsidian](https://github.com/MaymiPR/rmObsidian) | The Obsidian plug-in for the vault connection |
| [rmPaprika](https://github.com/MaymiPR/rmPaprika) | The reMarkable app for the Paprika connection |

The server downloads each tool from its release at a pinned version and checks it against its sha256 before the
tablet gets it; the tablet checks it again.

## Documentation

| Document | For |
|---|---|
| [INSTALL.md](docs/INSTALL.md) | Every install step with its check, page templates and fonts, updating, backups, moving from the original server |
| [CONFIGURATION.md](docs/CONFIGURATION.md) | Every setting, the command line, the data folder |
| [remarkable/tablet-link.md](docs/remarkable/tablet-link.md) | Linking a tablet and everything its page does |
| [remarkable/setup.md](docs/remarkable/setup.md), [desktop-client.md](docs/remarkable/desktop-client.md) | Pointing a reMarkable or the desktop app at the server by hand |
| [TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) | A reMarkable that does not sync, one link at a time |
| [install/](docs/install) | nginx, Apache, fail2ban, access from outside your network |
| [usage/](docs/usage) | Connections, Obsidian, Paprika, rmConverter, waiting actions, sync 1.5, passcode reset, the browser extension |
| [RENDERING.md](docs/RENDERING.md), [RUST-SERVER.md](docs/RUST-SERVER.md) | How notebooks are drawn; the Rust server and its differences from the original |
| [design/](docs/design) | The web app's design: its words, its components and a clickable prototype |

## How it was built

This fork is made with Claude (Anthropic's AI): the Rust server, the web app, the tests and this documentation. The
original Go server stays in the repository as the reference: every change is checked against it answer by answer
([docs/RUST-SERVER.md](docs/RUST-SERVER.md)), and releases run on the maintainer's own reMarkable first.

To build it yourself: Rust and Node with pnpm, Docker for the image ([docs/BUILDING.md](docs/BUILDING.md)).

## Contributing

Found a bug? Open an [issue](https://github.com/MaymiPR/rmfakecloud-rs/issues/new/choose) with the server's version and
your reMarkable's model and software. To change the code, read [CONTRIBUTING.md](CONTRIBUTING.md) for the tests, the
local check and the release steps. Changes per version are in [CHANGELOG.md](CHANGELOG.md).

## Security

The server holds your documents, the key that signs every login, and the way into each linked tablet.

**What it protects.** Every request for an account's documents needs a login or a token of that account. Passwords
are kept as Argon2id hashes. The first account, the administrator, can be made only with a one-time setup code
from the server's log. The server does not start with a signing key shorter than 32 bytes or the example's
placeholder; without one it makes a key and keeps it in the data folder. Only administrators share documents with
other accounts, unless `RM_SHARING=all`, and an account's connections reach this server's own network only when
it is an administrator's or `RM_OUTBOUND_ALLOW` names the host. Each linked tablet has an SSH key of its own that runs
only the link's fixed actions, and its host key is pinned. What the server puts on a tablet is downloaded at a pinned
version and checked against its sha256. The image runs as its own user with a read-only system, and is built by
GitHub Actions with a provenance attestation ([SECURITY.md](SECURITY.md) has the command that checks it).

**What it does not.** An administrator's login can run every linked tablet's actions as root: that is what the
tablet page is for. A mod installed on a tablet runs as root there and can read what the tablet holds. The logins
of connections (Paprika, the vault's CouchDB, a NAS, WebDAV) are kept in the data folder so the server can use
them: whoever can read the data folder, or a backup of it, has them. A tablet's backup on the server holds that
tablet's cloud token and its developer password, so it is as private as those logins: the server keeps it readable by
itself alone and **Download** asks first, and a downloaded backup is yours to keep private. There is no storage limit
per account: one account can fill the server's disk. The server does not check a reMarkable OS
image itself; the tablet's own updater checks reMarkable's signature before it installs one.

**What you do.** Set a long random `JWT_SECRET_KEY` (`openssl rand -base64 48`) and keep it, or keep the
`jwt.key` the server made with the data folder. Keep the server on your home network or a
tailnet, behind an HTTPS reverse proxy. Keep `.env` and the data folder readable by their owner only, and back the
data folder up. Link a tablet over USB or Tailscale the first time; on the home network, compare the fingerprint under
**This tablet**, **Manage** with the one `ssh` shows over USB.

A way to reach another account's documents or a file outside the data folder is a security bug: please report it
privately, as [SECURITY.md](SECURITY.md) describes, not in a public issue.

## License and credits

rmfakecloud-rs is free software under the [GNU Affero General Public License v3](LICENSE), as the original project is.

- [ddvk](https://github.com/ddvk) and the contributors of
  [ddvk/rmfakecloud](https://github.com/ddvk/rmfakecloud/graphs/contributors) (AGPL-3.0): the original server, whose Go
  code stays here as the reference; and [ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy) (MIT), the
  cloud proxy that rmfakecloud-proxy-rs rewrites in Rust.
- [reManager](https://github.com/rmitchellscott/reManager) by rmitchellscott: the **reMarkable OS** tab offers
  reMarkable's images and switches partitions the way reManager does, and the page uses its names. No code of reManager is in this repository.
  [xovi-tripletap](https://github.com/rmitchellscott/xovi-tripletap) (GPL-3.0), by the same author, is the
  triple-tap that rmTripletap rewrites in Rust.
- [xovi](https://github.com/asivery/xovi), [AppLoad](https://github.com/asivery/rm-appload) and
  [Vellum](https://github.com/vellum-dev/vellum): the mod loader, the app launcher and the mod installer the tablet
  page works with, each installed on the tablet from its own project.
- [rmscene](https://github.com/ricklupton/rmscene) and [rmc](https://github.com/ricklupton/rmc) (MIT): the notebook
  format work the drawing follows; rmc's sample pages are in the tests.

[`.provenance`](.provenance) names every file with an origin outside this repository, with its licence.
