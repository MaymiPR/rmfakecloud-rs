# Installing rmfakecloud

Every step to a working installation: the server, HTTPS in front of it, the first account, and a reMarkable that
syncs with it. Each step names the machine it runs on and ends with a check. Updating, backups and moving from the
original Go server are at the end.

## What you need

| | Needed | Where it is described |
|---|---|---|
| A server machine | Any machine that is always on, with Docker and its Compose plugin. A Raspberry Pi 4 or 5 is enough | [Docker Engine](https://docs.docker.com/engine/install/) |
| An HTTPS address | A host name the reMarkable can reach, with a certificate, in front of the server's port 3000 | your reverse proxy, for example [Caddy](https://caddyserver.com/docs/quick-starts/reverse-proxy) |
| SSH access to the reMarkable | To install the proxy that sends its cloud traffic to your server. A Paper Pro and a Paper Pro Move need developer mode for it, and turning it on resets the tablet: sync first. A reMarkable 1 and 2 need no developer mode | [Developer mode](https://developer.remarkable.com/documentation/developer-mode) |

The machines are named `[server]` (the machine that runs Docker), `[computer]` (where you sit, with a browser) and
`[reMarkable]` (a shell on the reMarkable, over SSH).

## Step 1 `[server]` The folder and its settings

```sh
mkdir -p ~/rmfakecloud/data && cd ~/rmfakecloud
sudo chown 65532:65532 data
curl -fsSLo compose.yml https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/compose.example.yml
curl -fsSLo .env https://raw.githubusercontent.com/MaymiPR/rmfakecloud-rs/main/deploy/env.example
chmod 600 .env
openssl rand -base64 48
```

- The server runs as its own user, 65532, with a read-only system and no privileges; [`chown`](https://www.gnu.org/software/coreutils/chown)
  gives it the `data` folder, where it keeps everything.
- The two downloads are [`deploy/compose.example.yml`](../deploy/compose.example.yml) and
  [`deploy/env.example`](../deploy/env.example): the service and its settings.
- [`chmod 600`](https://www.gnu.org/software/coreutils/chmod) makes `.env`
  readable by you only: it holds the key that signs every login.
- [`openssl rand`](https://docs.openssl.org/3.5/man1/openssl-rand/) prints a random key.

Open `.env` and set:

- `JWT_SECRET_KEY` to the key `openssl rand` printed. The server does not start while it says `CHANGE_ME` or has
  fewer than 32 characters. Keep it: a new key signs everybody out and every reMarkable has to be paired again.
- `STORAGE_URL` to your HTTPS address, without a port, for example `https://rmfakecloud.example.com`.
- `RM_HOME_NETWORKS` to your home network as your router shows it, in place of `192.168.1.0/24`. In a container the
  server cannot see its own network, so without it any private address is taken as home when a tablet is linked.

Open `compose.yml` and set the image's version in place of `CHANGE_ME`: the newest on the
[releases page](https://github.com/MaymiPR/rmfakecloud-rs/releases), written as its tag, for example `v1.2.0`
(the releases up to `1.1.0` have no `v`). Keep the port on this
machine (`127.0.0.1`) or your private network, with the HTTPS proxy of Step 3 in front of it.

An installation made before the image ran as its own user has a `data` folder that belongs to root: the server then
stops at start and says so. Give it the folder once, in the folder that holds `compose.yml`:

```sh
docker compose down
sudo chown -R 65532:65532 data
docker compose up -d
```

[`docker compose down`](https://docs.docker.com/reference/cli/docker/compose/down/) stops the server first.

**Check:** `grep -c CHANGE_ME .env compose.yml` prints `0` for both files.

## Step 2 `[server]` Start the server

```sh
docker compose up -d
```

[`docker compose up -d`](https://docs.docker.com/reference/cli/docker/compose/up/) downloads the image
`ghcr.io/maymipr/rmfakecloud-rs` (amd64 and arm64) and starts it in the background. It restarts with the machine.

**Check:** `curl -s http://localhost:3000/health` prints `Working, 0 clients`.

## Step 3 `[server]` HTTPS in front of it

The reMarkable talks to the server over HTTPS only, and the sign-in cookie is set to HTTPS only. With
[Caddy](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy), which gets the certificate by itself, the
whole site is:

```caddyfile
rmfakecloud.example.com {
    reverse_proxy localhost:3000
}
```

Caddy passes the live connections the server uses (WebSocket and server-sent events) as they are. Examples for
[nginx](install/reverse-proxy/nginx.md) and [Apache](install/reverse-proxy/apache.md) are in this folder, and
[external-access.md](install/external-access.md) shows a way to reach the server from outside your home network;
[fail2ban.md](install/fail2ban.md) blocks an address after repeated failed sign-ins.

**Check:** `https://rmfakecloud.example.com` opens the sign-in page in a browser on the `[computer]`.

## Step 4 `[computer]` The first account

A server with no account opens on **Create your account**: the setup code, the user name you want, your email address
(the sender of what the tablet emails; optional) and the password, twice. The setup code is in the server's log from
its start, so only someone who can read the log makes the first account:

```sh
docker compose logs rmfakecloud | grep "setup code"
```

[`docker compose logs`](https://docs.docker.com/reference/cli/docker/compose/logs/) prints the service's log. The
code works once: after the first account, the page signs in.
That account administers the server. Every other account is added under **Settings**, **Users and server**.

**Check:** **Settings** shows **Users and server**.

## Step 5 `[reMarkable]` Send the cloud traffic to your server

The reMarkable talks to reMarkable's cloud by default. [rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy)
runs on the reMarkable and sends that traffic to your server instead. Download the installer for your model from its
[releases](https://github.com/ddvk/rmfakecloud-proxy/releases), then from the `[computer]`:

```sh
scp installer-rmpro.sh root@10.11.99.1:
ssh root@10.11.99.1
chmod +x ./installer-rmpro.sh
./installer-rmpro.sh install
```

- Use `installer-rmpro.sh` on a Paper Pro and a Paper Pro Move, `installer-rm12.sh` on a reMarkable 1 and 2.
- `10.11.99.1` is the reMarkable's address over USB.
- The installer asks for the server's address: give it the same address as `STORAGE_URL`.
- Downloading the installer is not enough: it has to run with `install` on the reMarkable.

[remarkable/setup.md](remarkable/setup.md) describes the other ways (toltec, a DNS entry instead of a proxy) and what
the installer changes.

**Check:** `systemctl status proxy` on the `[reMarkable]` shows `active (running)`.

## Step 6 `[reMarkable]` Pair the reMarkable

1. In the web ui on the `[computer]`, open **Settings**, **Devices and apps**. It shows a one-time code of eight letters.
2. On the reMarkable, open **Settings**, then **Account** (on older software: **General**, then **Account**), choose
   to pair or connect, and type the code.

**Check:** **Devices and apps** lists the reMarkable with a green dot before its name; its page says **Connected now**.

## Page templates

Notebook pages are drawn over the template they use. Lines, grids, dots, margins, checklists and hexagons are drawn
without help; for every other template (planners, music paper, perspective grids and the rest) the server needs the
reMarkable's own template files, which the reMarkable does not sync. Copy them once, with the reMarkable connected by
USB and developer mode on (Step 5):

```sh
mkdir rm-templates && cd rm-templates
scp 'root@10.11.99.1:/usr/share/remarkable/templates/*.template' .
```

[`scp`](https://man.openbsd.org/scp) copies the files over SSH; `10.11.99.1` is the reMarkable's address over USB.
With the [tablet link](remarkable/tablet-link.md), **Settings**, **Users and server**, **Fonts and templates**, **From a tablet** does the same from the web ui.
Then, in the web ui, open **Settings**, **Users and server**, **Fonts and templates**, choose **Add templates** and pick every file it
copied. The tab shows the templates and the fonts as two folders, each opening to its whole list sorted by name. They
are kept in the `templates` folder of the data folder, and they are reMarkable's: keep them to yourself.

## Fonts

Typed text in PDFs is set in free fonts that come with the server. The server's owner may add their own copies of the
reMarkable's fonts as `.ttf`, `.otf` or `.ttc` files in the web ui, under **Settings**, **Users and server**, **Fonts and templates**: typed text
is then set in them, and so are the PDFs of notes sent from an Obsidian vault. The tab says which face each file sets,
refuses a font that is none of the faces typed text uses, and removes a file; the change holds from the next PDF on.
With the [tablet link](remarkable/tablet-link.md), **From a tablet** in the same tab fetches them from the tablet
instead.
The files are kept in the `fonts` folder of the data folder, beside `templates`, where they may also be placed by
hand; the server reads that folder when it starts, and its log names the folder and how many faces it found
(`Fonts: /data/fonts (6 faces)`). A face the folder lacks stays in the free fonts; the tablet has no SemiBold, so
that one always does.

The fonts belong to reMarkable. Copies you make are for your own use on your own installation: do not share them,
publish them, or commit them to a repository. To get them from your own tablet (checked on software 3.29):

1. Turn on SSH access. On the Paper Pro family this means developer mode, as reMarkable's support pages describe;
   the tablet then shows its SSH password in its settings. Only read from the tablet; change nothing on it.
2. Copy the interface program, `/usr/bin/xochitl`, to your computer with [`scp`](https://man.openbsd.org/scp). The
   two families are not separate files on the tablet: they are built into this program as Qt resources.
3. Extract the Qt resources from your copy with a general-purpose Qt resource (rcc) extractor that handles
   zstd-compressed entries, or decompress each entry with a zstd tool. The fonts are together in one small tree.
4. Add these files under **Fonts**, or put them in the `fonts` folder: `reMarkableSans-Regular.ttf`, `-RegularItalic`, `-Medium`, `-Bold`,
   `-BoldItalic`, and `reMarkableSerifSmall-Regular.ttf`, `-RegularItalic`, `-Bold`. The other weights are not used.
5. Check that a font viewer opens each file and shows the family "reMarkable Sans" or "reMarkable Serif Small". A file
   that does not open was decompressed wrongly. **Fonts** in the web ui then lists the face each file sets.

After a software update you may repeat this for the newest versions.

**Check:** **Page templates** lists the templates, and a notebook written on a planner template shows the planner in
the web ui. **Fonts** lists the fonts with the face each one sets.

## Updating

```sh
cd ~/rmfakecloud
docker compose pull && docker compose up -d
```

[`docker compose pull`](https://docs.docker.com/reference/cli/docker/compose/pull/) fetches the newest image; `up -d`
restarts the server with it. The image in `compose.yml` names what it fetches: a release's tag (`v1.2.0`) stays on
that release, and `latest` is always the newest release. `edge` is the newest build of `main` that passed every test,
for development: its tablet scripts may not have run on a reMarkable yet.

The server says when there is something to update: **Settings**, **Users and server**, **Updates** shows the version that runs, a
newer one when there is one with these two commands and **Copy**, and **Check for updates**; the server's dot at
the foot of the rail is blue until it is installed. Every image, an `edge` image included, looks for a newer release
only. With **Check automatically** on (the default) it checks about once a day. It reads one public page of this
repository (where its latest release redirects to), sends nothing about the server, its accounts or its devices,
keeps the answer in `update-check.json` in the data folder, and never downloads or installs anything itself.

## Backups

Everything the server keeps is in `~/rmfakecloud/data`. Copy that folder and `.env` while the server is stopped
(`docker compose stop`), or let the server keep a copy in an S3-compatible bucket as it runs:
[CONFIGURATION.md](CONFIGURATION.md#backup-to-s3-compatible-storage). The bucket holds the whole folder, encrypted,
only with `RM_S3_PASSPHRASE` set; without it, it holds the documents and the accounts but not the tablets' links and
backups or the integrations, and the accounts' profiles keep the passwords of their connected storage in clear. Keep the
passphrase somewhere other than the server: without it the bucket gives back only the documents. A restore brings back
only what the bucket's last manifest lists. Whoever can write to
the bucket can put an older backup back, and a versioned bucket keeps the old plain profiles: what to look for is in
[CONFIGURATION.md](CONFIGURATION.md#what-the-buckets-owner-can-see-and-do).

## Moving from the original Go server

The data folder, the settings and the tokens are the same, so paired reMarkables keep working:

1. Stop the old server.
2. In its compose file, replace the image `ddvk/rmfakecloud` with `ghcr.io/maymipr/rmfakecloud-rs` and a release's
   tag, for example `ghcr.io/maymipr/rmfakecloud-rs:v1.2.0`. Keep the volume and the same `JWT_SECRET_KEY`.
3. `docker compose up -d`.
4. In your own scripts and notes, replace `/rmfakecloud-docker` with `/rmfakecloud-rs`: commands such as
   `docker exec rmfakecloud /rmfakecloud-rs listusers` use the program's new name.

**Check:** the documents are in the web ui, and the reMarkable syncs without pairing again.

## When a check fails

[TROUBLESHOOTING.md](TROUBLESHOOTING.md) goes through the connection from the reMarkable to the server one link at a
time.
