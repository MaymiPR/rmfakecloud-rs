<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/branding/rmfakecloud-banner-dark.svg">
    <img src="docs/branding/rmfakecloud-banner-light.svg" alt="rmfakecloud-rs: your own cloud for your reMarkable" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/MaymiPR/rmfakecloud-rs/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/MaymiPR/rmfakecloud-rs/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/MaymiPR/rmfakecloud-rs/pkgs/container/rmfakecloud-rs"><img alt="Image: ghcr.io/maymipr/rmfakecloud-rs" src="https://img.shields.io/badge/image-ghcr.io%2Fmaymipr%2Frmfakecloud--rs-2447B8"></a>
  <img alt="Tested on: Paper Pro Move, software 3.29" src="https://img.shields.io/badge/tested%20on-Paper%20Pro%20Move%2C%203.29-1d2333">
  <a href="LICENSE"><img alt="License: AGPL v3" src="https://img.shields.io/badge/license-AGPL--3.0-2447B8"></a>
  <a href="https://claude.com/claude-code"><img alt="Built with Claude Code" src="https://img.shields.io/badge/built%20with-Claude%20Code-D97757?logo=claude&logoColor=white"></a>
</p>

# rmfakecloud-rs

Your own cloud for your reMarkable. It syncs your reMarkables like reMarkable's cloud does, on a server you run, and
shows your notebooks and documents in a web app. The web app also sets a tablet up and looks after it, and keeps an
Obsidian vault and a Paprika account in step with it.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-dark.png">
    <img src="docs/screenshots/hero.png" alt="The web app: My files with folders, notebooks and PDFs, and the paired reMarkable in the sidebar" width="100%">
  </picture>
</p>

rmfakecloud-rs is a fork of [rmfakecloud by ddvk](https://github.com/ddvk/rmfakecloud) and its contributors, who
worked out how a reMarkable talks to its cloud and built the original server. Here the server is rewritten in Rust
(hence the `-rs`) and the web app is new; data folders and paired reMarkables of the original server keep working.

> rmfakecloud-rs is an independent project. It is not affiliated with, endorsed by or sponsored by reMarkable AS.
> reMarkable is their name and only says which tablets the project works with. Pointing a reMarkable at your own
> server changes its system, at your own risk.

## How it was built

This fork is made with Claude (Anthropic's AI): the Rust server, the web app, the tests and this documentation. The
original Go server stays in the repository as the reference: every change is checked against it answer by answer
([docs/RUST-SERVER.md](docs/RUST-SERVER.md)), and releases run on the maintainer's own reMarkable first.

## Features

- **Sync for every reMarkable.** Both sync protocols, notifications to every paired device, sending by email,
  handwriting conversion, screen sharing, storage and messaging integrations, passcode reset.
- **Your notebooks in the browser.** Pages are drawn with their layers, each pen's texture, typed text, lists and page
  template, on a sheet the size of the reMarkable they were written on ([how](docs/RENDERING.md)).
- **Files as on a computer.** Folders, search in names and in the text of notebooks, sorting, rename and move; hold a
  document to drag it onto a folder, or drop files from your computer onto one; download as PDF with your notes or as a reMarkable file, one or many at once.
- **Nothing lost by accident.** Deleted documents go to a trash; archived ones leave the reMarkables but stay on the
  server until you restore them.
- **More than one person.** Accounts with administrators, a copy of a document shared with someone else's reMarkable,
  each person's history and sent emails.
- **Live.** The page follows every sync as it happens.
- **Your tablet from the browser.** **Settings**, **Devices and apps**, **Add a tablet** links a reMarkable over SSH with a key that runs only
  fixed actions, writes the interface patches, the cloud proxy and a pairing code, and pairs it. The tablet's own page
  then shows its sync, link, software, mods and automatic updates as they are, in folders, and installs or updates
  each piece it offers (the patches, the cloud proxy, triple-tap, the rmObsidian patches, the rmPaprika app, the converter)
  with one button. It checks each client's token on the tablet and repairs a refused one with **Repair**, and says
  whether the tablet's software is **Tested** or **Not tested**. **Tools** has the tablet's own **Settings**,
  **Backups** kept on the server, and **Files**, which keeps keys, passwords and the link's own files back; a Paper
  Pro's **reMarkable OS** tab checks the standby partition, picks the slot the next restart boots and installs a reMarkable
  OS image; **Over Tailscale** reaches the tablet at its Tailscale address, at home or away
  ([remarkable/tablet-link.md](docs/remarkable/tablet-link.md)). Not yet run on a real tablet: the OS slot controls,
  putting a backup back and Over Tailscale. **Install anyway**, for software not tested, is built and stays off.
- **Convert on the reMarkable.** [rmConverter](https://github.com/MaymiPR/rmConverter) runs on the tablet itself and makes a notebook of a PDF or a PDF of a
  notebook, with no server and no Wi-Fi ([usage/convert.md](docs/usage/convert.md)).
- **Mods.** Vellum's mods for a linked tablet, in Discover, Installed and Upgrades, with what an install,
  upgrade or removal brings or takes with it shown first; the package list is used only when Vellum's signature checks
  out ([remarkable/tablet-link.md](docs/remarkable/tablet-link.md#vellum)).
- **rmfakecloud-rs on the reMarkable.** The reMarkable's cloud settings become an rmfakecloud-rs panel with **Sync now**, the
  server's state and the Obsidian and Paprika syncs; **Archive to server** sits in the More menu.
- **Obsidian.** Notes of an Obsidian vault arrive on the reMarkable as PDFs, notebooks come back as notes with their
  handwriting, and edits go both ways, with the vault synced by Self-hosted LiveSync. On the reMarkable, any PDF or
  notebook switches form, **Send to vault** and **Send by email** put a document into the vault's inbox, and the
  vault shows under **Import files** ([usage/obsidian.md](docs/usage/obsidian.md)).
- **Paprika.** The pantry and grocery lists of a Paprika account in the rmPaprika app on the reMarkable, ticks going
  both ways, and the account's recipes: steps with their durations and timers kept on the server, scaled and in US or
  metric units, a recipe's lines onto a grocery list minus what the pantry has, and small edits saved back to Paprika
  ([usage/paprika.md](docs/usage/paprika.md)).
- **Updates.** **Settings**, **Server** says when a newer release is out and gives the two commands that
  install it; the server never updates itself.

<p align="center">
  <img src="docs/screenshots/reader.png" alt="A notebook open in the web app: one line written with each of the reMarkable's pens" width="49%">
  <img src="docs/screenshots/upload-to-folder.png" alt="A file dragged from the computer onto the Reading folder, with a note saying it will be uploaded there" width="49%">
</p>

## Quick start

You need a machine with Docker that is always on, an HTTPS address for it, and SSH access to your reMarkable.
[docs/INSTALL.md](docs/INSTALL.md) has every step with its check; in short:

1. **Start the server** on the machine:

   ```sh
   mkdir -p ~/rmfakecloud && cd ~/rmfakecloud
   curl -fsSLo compose.yml https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/compose.example.yml
   curl -fsSLo .env https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/env.example
   chmod 600 .env
   # set JWT_SECRET_KEY (openssl rand -base64 48) and STORAGE_URL in .env, then:
   docker compose up -d
   ```

2. **Put HTTPS in front of it**, for example with Caddy: `reverse_proxy localhost:3000` for your host name.
3. **Create your account** at your address. A server with no account asks for one, its administrator, with the
   one-time setup code from its log: `docker compose logs rmfakecloud | grep "setup code"`.
4. **Set up the reMarkable** from **Settings**, **Devices and apps**, **Add a tablet**: the server links the tablet, installs the cloud proxy
   ([rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy)) and its patches, and pairs it
   ([remarkable/tablet-link.md](docs/remarkable/tablet-link.md)). **Other ways to connect** has a setup script to run
   from a computer instead, and a pairing code ([remarkable/setup.md](docs/remarkable/setup.md)).

The image `ghcr.io/maymipr/rmfakecloud-rs` runs on amd64 and arm64, a Raspberry Pi included. A release is its tag,
for example `v1.2.0`, and `latest` is the newest release; `edge` follows every change to the project, for development.
Coming from the original server: change the image name and keep your data folder and `JWT_SECRET_KEY`.

## Usage

Everything is in the web app. Its rail on the left has four places: **Tablet** (each tablet's Overview, Mods, Backups,
Software and Tools), **Documents** (your files, the archive, the trash and the history), **Connections** and
**Settings** (your account, your devices and, for administrators, the accounts and the server).

| To | Do |
|---|---|
| Upload | **Upload**, or drop files on the page (into the open folder) or on a folder |
| Move | Drag documents onto a folder or onto a part of the path at the top, or **Move** in a document's menu |
| Download | **Download** in a document's menu, or tick several and **Download**; choose PDF or reMarkable file |
| Delete | **Move to trash**; **Trash** puts it back or deletes it for good |
| Keep a document off the reMarkables | **Archive**; **Archive** under **Documents** restores it |
| Give someone a copy | **Share a copy** and choose the account (administrators; every account with `RM_SHARING=all`) |
| Pair a reMarkable or an app | **Settings**, **Devices and apps** shows a one-time code; rename or unpair devices there too |
| Set up and look after a tablet | **Settings**, **Devices and apps**, **Add a tablet**; then the tablet's page installs, updates and repairs |
| Back up a tablet, or change its settings or files | The tablet's **Backups** tab; its **Tools** tab has **Settings** and **Files** |
| Add or update the tablet's mods | **Connections**, **Add a connection**, **Mods** (administrators); then the tablet's **Mods** tab |
| Connect Obsidian or Paprika | **Connections**, **Add a connection**; its page has the settings and the reMarkable's part |
| Update the server | **Settings**, **Server** shows a newer release and the commands for it |

<p align="center">
  <img src="docs/screenshots/download.png" alt="Two documents ticked and the download dialog asking for PDF or reMarkable file" width="49%">
  <img src="docs/screenshots/devices.png" alt="Devices and apps: a paired Paper Pro Move, and Add a tablet" width="49%">
</p>

Accounts can also be managed from the command line, inside the container:

```sh
docker exec rmfakecloud /rmfakecloud-rs listusers
docker exec rmfakecloud /rmfakecloud-rs setuser -u NAME -p PASSWORD -a
```

## Supported Devices

| Device               | Is Supported |
| -------------------- | ------------ |
| reMarkable 1         | ✅           |
| reMarkable 2         | ✅           |
| reMarkable Paper Pro | ✅           |
| reMarkable Paper Pro Move | ✅           |
| reMarkable Paper Pure| ✅           |

This fork has run on a **reMarkable Paper Pro Move with software 3.29.1**. The other models are supported as in the
original project, which tested sync up to software 3.27.1; this version has not been run on them yet.

[docs/remarkable/setup.md](docs/remarkable/setup.md) describes how to set up a reMarkable to use rmfakecloud.

## Feature Parity With Official Cloud

| Features | Supported | Notes |
| -------- | --------- | ----- |
| File synchronization (1.0) | ✅ |  |
| File synchronization (1.5, 2, 3, 4) | ✅ |  |
| [Send document by email](docs/CONFIGURATION.md#sending-documents-by-email) | ✅ |  |
| [Handwriting recognition](docs/CONFIGURATION.md#handwriting-recognition) | ✅ |  |
| Handwriting search | ✅ | With your [MyScript keys](docs/CONFIGURATION.md#searching-handwriting): handwriting and typed text, in the web app and in the reMarkable's own search. Typed text in the web app always |
| [Screen sharing](docs/CONFIGURATION.md#screen-sharing) | ✅ |  |
| [Storage integrations](docs/usage/integrations.md) | ✅ |  |
| [Integration with Dropbox](docs/usage/integrations.md#dropbox-google-drive-and-onedrive) | ✅ | With a Dropbox app of your own. Not yet confirmed on a real account (see below) |
| [Integration with Google Drive](docs/usage/integrations.md#dropbox-google-drive-and-onedrive) | ✅ | With a Google OAuth client of your own; Google Docs as PDF. Not yet confirmed on a real account (see below) |
| [Integration with OneDrive](docs/usage/integrations.md#dropbox-google-drive-and-onedrive) | ✅ | With a Microsoft app registration of your own. Not yet confirmed on a real account (see below) |
| Integration with WebDAV | ✅ | Nextcloud, ownCloud, ... Tested against Nextcloud |
| Integration with FTP | ✅ | With or without TLS. Tested against vsftpd |
| [Integration with a NAS (SMB share)](docs/usage/integrations.md#nas-smb-share) | ✅ | Import files from a share over SMB 2 or 3, read only, nothing mounted; SMB1 refused. Tested against an in-process server, not yet against a real NAS |
| Messaging integrations | ✅ |  |
| [Messaging integration through webhook](docs/usage/integrations.md#messaging-webhook) | ✅ |  |
| Calendar integration | ✅ | ICS feeds |
| [Messaging integration to Slack](docs/usage/integrations.md#slack) | ✅ | Posts the page with a Slack app of your own; no transcription. Not yet confirmed on a real account (see below) |
| Archive document to cloud | ✅ | Archiving on the reMarkable keeps the document here; every file and field the reMarkable syncs is kept as it sent it, and a field this server does not know is logged. The web app's **Archive** keeps documents on the server too |
| [Passcode (PIN) reset](docs/usage/passcode-reset.md) | ✅ | reMarkable 1 and 2 only |
| [Document rendering in web interface](docs/RENDERING.md) | ✅ | PDFs with their notes, and notebooks |

Dropbox, Google Drive, OneDrive and Slack follow each provider's documented API and are tested against stand-ins of
those APIs, but not yet with a real account. They should work once set up; if one does not, please open an
[issue](https://github.com/MaymiPR/rmfakecloud-rs/issues/new/choose) with the provider, what you did, and the lines of
the server log around it (**Settings**, **Server**, **Log**, **Copy all**), with tokens and addresses removed.

## Configuration

Settings are environment variables, in `.env` beside `compose.yml`. The ones every installation sets:

| Variable | What it does |
|---|---|
| `JWT_SECRET_KEY` | Signs logins and paired devices, at least 32 bytes (`openssl rand -base64 48`). Unset, one is made once and kept in the data folder. Keep it: a new one means pairing every reMarkable again |
| `STORAGE_URL` | Your HTTPS address, as the reMarkable reaches it, without a port |
| `RM_HTTPS_COOKIE` | `1` behind an HTTPS reverse proxy |
| `RM_TRUST_PROXY` | `1` behind a reverse proxy, so the log shows real addresses; `RM_TRUSTED_PROXIES` names the proxy when it does not connect from this machine itself (another container's own address, or the network's gateway for a proxy on the host) |

Email, handwriting conversion, screen sharing, events for other programs and a live backup to S3-compatible storage
are in [docs/CONFIGURATION.md](docs/CONFIGURATION.md). The backup holds the whole data folder, encrypted, when a
passphrase is set; without one it holds only the documents and the accounts, whose profiles keep the passwords of
their connected storage in clear.

## Documentation

| Document | For |
|---|---|
| [INSTALL.md](docs/INSTALL.md) | Every install step with its check, updating, backups, moving from the original server |
| [CONFIGURATION.md](docs/CONFIGURATION.md) | Every setting, the command line, the data folder |
| [remarkable/setup.md](docs/remarkable/setup.md), [desktop-client.md](docs/remarkable/desktop-client.md), [tablet-link.md](docs/remarkable/tablet-link.md) | Pointing a reMarkable or the desktop app at the server; the tablet link |
| [remarkable/firmware-update.md](docs/remarkable/firmware-update.md) | What to do when reMarkable ships a new software version |
| [TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) | A reMarkable that does not sync, one link at a time |
| [install/](docs/install) | nginx, Apache, fail2ban, access from outside your network |
| [usage/](docs/usage) | Accounts and their files, integrations, Obsidian, sync 1.5, passcode reset, the browser extension |
| [RENDERING.md](docs/RENDERING.md), [RUST-SERVER.md](docs/RUST-SERVER.md) | How notebooks are drawn; the Rust server and its differences from the original |

## Building from source

Rust and Node with pnpm; Docker for the image. The commands, the development server and the checks are in
[docs/BUILDING.md](docs/BUILDING.md).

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
other accounts, unless `RM_SHARING=all`, and an account's integrations reach this server's own network only when
it is an administrator's or `RM_OUTBOUND_ALLOW` names the host. Each linked tablet has an SSH key of its own that runs only the link's fixed actions.
What the server puts on a tablet (the cloud proxy, triple-tap, the rmObsidian patches, the rmPaprika app) is downloaded at a
pinned version and checked against its sha256. The image is built by GitHub Actions with a provenance attestation
([SECURITY.md](SECURITY.md) has the command that checks it).

**What it does not.** An administrator's login can run every linked tablet's actions as root: that is what the
tablet page is for. A mod installed on a tablet runs as root there and can read what the tablet holds. The logins
of integrations (Paprika, the vault's CouchDB, a NAS, WebDAV) are kept in the data folder so the server can use
them: whoever can read the data folder, or a backup of it, has them. The server does not check a reMarkable OS
image itself; the tablet's own updater checks reMarkable's signature before it installs one.

**What you do.** Set a long random `JWT_SECRET_KEY` (`openssl rand -base64 48`) and keep it, or keep the
`jwt.key` the server made with the data folder. Keep the server on your home network or a
tailnet, behind an HTTPS reverse proxy. Keep `.env` and the data folder readable by their owner only, and back the
data folder up. Link a tablet over USB or Tailscale the first time; on the home network, compare the fingerprint under
**Manage** with the one `ssh` shows over USB.

A way to reach another account's documents or a file outside the data folder is a security bug: please report it
privately, as [SECURITY.md](SECURITY.md) describes, not in a public issue.

## License

rmfakecloud-rs is free software under the [GNU Affero General Public License v3](LICENSE), as the original project is.
It builds on the work of [ddvk](https://github.com/ddvk) and the contributors of
[ddvk/rmfakecloud](https://github.com/ddvk/rmfakecloud/graphs/contributors), and the reMarkable proxy of
[ddvk/rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy). Notebook rendering follows the format work of
[rmscene](https://github.com/ricklupton/rmscene) and [rmc](https://github.com/ricklupton/rmc) (MIT), whose sample
pages are in the tests. [`.provenance`](.provenance) names every file with an origin outside this repository.
