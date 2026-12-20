# Configuration

rmfakecloud is configured with environment variables: in Docker, the `.env` file beside `compose.yml`
([`deploy/env.example`](../deploy/env.example)). `rmfakecloud --help` prints the same list. A setting that takes yes
or no is on with `1` or `true`.

## General

| Variable | Default | What it does |
|---|---|---|
| `JWT_SECRET_KEY` | a key made once and kept in `DATADIR/jwt.key` | Signs every login and every paired device. At least 32 bytes: the server does not start with a shorter one or with `CHANGE_ME`. Make one with `openssl rand -base64 48`. Unset, the server makes a random key at its first start and keeps it in `jwt.key` in the data folder (mode 0600), so keep that file with the data folder. A new key signs everybody out and every reMarkable has to be paired again |
| `STORAGE_URL` | `https://local.appspot.com` | The address the reMarkable reaches the server at, as the reMarkable sees it: your HTTPS address. Software 3.15 and later accept only `https://` without a port |
| `PORT` | `3000` | The port the server listens on |
| `LISTEN_ADDRESS` | `0.0.0.0` | The address the server listens on: every IPv4 interface by default, `127.0.0.1` for this machine only, `::` for every IPv6 interface. MQTT listens there too when `TLS_CERT` and `TLS_KEY` are set ([Screen sharing](#screen-sharing)) |
| `DATADIR` | `data` in the working folder; `/data` in the image | Where accounts, documents and history are kept. One server per data folder: the running server holds `rmfakecloud.lock` in it locked, and a second server on the same folder does not start |
| `LOGLEVEL` | `info` | `debug` logs every request, `warn` and `error` log less. What the Obsidian integration changes, and for which request, is logged with `warn` too ([the log](usage/obsidian.md#the-log)); `error` leaves it out |
| `LOGFORMAT` | text | `json` writes one JSON object per line |
| `RM_LOGFILE` | | Also writes the log to this file |
| `RM_MAX_CONNECTIONS` | `1024` | Connections open at once; one more is closed at once. This machine (loopback) keeps 8 of them for itself, so the image's health check and a browser here always get in. A request's headers have 30 seconds to arrive over HTTP/1; an HTTP/2 connection is pinged every 60 seconds and closed when no answer comes within 20, and takes 32 requests at once with at most 64 KB of headers each; more wait at the client. A connection with no request open for 5 minutes is closed, also when it answers pings; a websocket counts as an open request. A request body that sends nothing for 60 seconds is ended, and a connection whose client takes nothing of its answer for 60 seconds is closed; data that keeps moving, however slowly, has no time limit; a reverse proxy in front can set one, as nginx does with [`client_body_timeout`](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_body_timeout) |
| `RM_MAX_CONNECTIONS_PER_ADDRESS` | `64` | Connections open at once from one address, and requests open at once on all of them together (one more is answered 429), except this machine and a trusted proxy (`RM_TRUSTED_PROXIES`). An IPv6 address counts by its /64. MQTT has the same cap on its own connections. Behind a trusted proxy, the requests open at once from one client, by its forwarded address; one more is answered 429 |
| `RM_HTTPS_COOKIE` | off | Sends the sign-in cookie over HTTPS only. Turn it on behind an HTTPS reverse proxy; the server warns at start while it is off |
| `RM_TRUST_PROXY` | off | Takes the client's address from `X-Forwarded-For` (or `X-Real-IP`) when the connection comes from a trusted proxy: the rightmost address that is not itself a trusted proxy. Turn it on only behind a reverse proxy |
| `RM_HOME_NETWORKS` | not set | The home networks a tablet may be linked on with its root password, separated by commas: `192.168.1.0/24`. Private networks only. When set, the password goes only to a tablet address in one of them; when not set, to one on a network the server reaches directly. A server in a container sees only the container's networks, so without this setting it cannot tell the home network and takes any private address; `deploy/env.example` sets it, as `192.168.1.0/24`, to change to yours ([tablet-link.md](remarkable/tablet-link.md#with-the-root-password)) |
| `RM_TRUSTED_PROXIES` | this machine (`127.0.0.1`, `::1`) | The proxies' addresses or networks, separated by commas: `192.0.2.7, 198.51.100.0/24`. A proxy in another container on the same network comes from that container's own address, and a proxy on the host from the network's gateway; the log names the address at the first sign-in through the proxy, and [`docker network inspect`](https://docs.docker.com/reference/cli/docker/network/inspect/) shows both. A connection from anywhere else is taken at its own address, whatever it sends |
| `TLS_CERT`, `TLS_KEY` | | A certificate and its key: the server then speaks HTTPS itself. Set both or neither |
| `HASH_SCHEMA_VERSION` | `3` | The hash tree format of sync 1.5: `3` or `4` |
| `RM_SHARING` | administrators | Who may **Share a copy** with another account: administrators only, or every account with `all` |
| `RM_OUTBOUND_ALLOW` | | Names or addresses, comma separated, that every account's integrations (WebDAV, FTP, a NAS, a webhook, a calendar) may reach inside this server's own network. Without it, only an administrator's integrations reach loopback, private, link-local and tailnet (100.64.0.0/10) addresses |
| `RM_MAX_UPLOAD_MB` | `4096` | The largest upload, in MB: a document from the web ui (all the files of one upload together) or a file from a reMarkable. A larger one is refused |
| `RM_DISK_FLOOR_MB` | `1024` | The free space, in MB, uploads leave on the data disk: an upload is refused, or stopped, when less is free |
| `OPEN_REGISTRATION` | off | Accepts new accounts at `/ui/api/register`, from the server's own machine only (the connection, and behind a proxy the forwarded client too). The web ui has no page for it; administrators add accounts under **Settings**, **Users and server** |

## Notebooks in the web ui

| Variable | Default | What it does |
|---|---|---|
| `RM_PAGE_SIZE` | `1404x1872` | The paper assumed for notebook pages that do not say their size, in the tablet's units: `954x1696` for a Paper Pro Move, `1620x2160` for a Paper Pro. Current software writes the size into each page, so this is rarely needed |
| `RM_TEMPLATES_DIR` | `templates` in `DATADIR` | The folder of the reMarkable's `.template` files that pages are drawn over. Administrators add them under **Settings**, **Users and server**, **Fonts and templates** ([INSTALL.md](INSTALL.md#page-templates)) |

[RENDERING.md](RENDERING.md) describes how pages are drawn.

## Sending documents by email

Fill these to let the reMarkable send documents by email. Without `RM_SMTP_SERVER` the reMarkable does not offer it
unless the account has an Obsidian vault linked, and a reMarkable that sends one anyway is told that email is not set
up: it stops trying, and the attempt is listed under **Sent emails** with that reason.

| Variable | What it does |
|---|---|
| `RM_SMTP_SERVER` | The SMTP server as `host:port`. TLS from the first byte, as on port 465, unless one of the next two says otherwise |
| `RM_SMTP_STARTTLS` | Starts TLS with the STARTTLS command, as on port 587 |
| `RM_SMTP_NOTLS` | No TLS at all; for a server on the same machine |
| `RM_SMTP_INSECURE_TLS` | Accepts any certificate. Not recommended |
| `RM_SMTP_USERNAME`, `RM_SMTP_PASSWORD` | The login; an application password works |
| `RM_SMTP_FROM` | The `From:` of every email, for example `rmfakecloud <rmfakecloud@example.com>`. The sender's own address then goes into `Reply-To` |
| `RM_SMTP_HELO` | The name the server gives in `HELO`, if your provider needs one |

Every email sent, and every one refused, is listed under **Activity**, **Sent emails**.

### Sending to the Obsidian vault

An email to the vault address is not mailed: its attachments, the PDF or the pages the reMarkable drew itself, are
written into the account's linked Obsidian vault under `Inbox/reMarkable/`. A file already there is never written
over; the new one gets a number. Other recipients
of the same email are mailed through SMTP as usual.

| Variable | What it does |
|---|---|
| `RM_VAULT_EMAIL` | The vault address; default `obsidian@vault.invalid`. The domain `.invalid` is reserved ([RFC 2606](https://www.rfc-editor.org/rfc/rfc2606)), so the default is never a real mailbox |

## Handwriting recognition

Converting handwriting to text goes to [MyScript](https://developer.myscript.com/). An account there gives an
application key and its HMAC key.

| Variable | What it does |
|---|---|
| `RMAPI_HWR_APPLICATIONKEY` | The application key |
| `RMAPI_HWR_HMAC` | The HMAC key |
| `RMAPI_HWR_LANG_OVERRIDE` | Recognises every request in this language instead of the one the reMarkable asks for, for example `zh_CN` |
| `RMAPI_HWR_HOST` | Another MyScript host; default `https://cloud.myscript.com` |

## Searching handwriting

Search in the web app looks at the names of documents and at the typed text in notebooks. When the server has the
MyScript keys of [Handwriting recognition](#handwriting-recognition), it looks at handwriting too, with nothing more
to set: after a reMarkable syncs, the pages that changed are sent to MyScript and the text it reads is kept in
`rmfakecloud.db`. Each page is read once per change.

MyScript counts every page as one recognition against the account, and its free tier is 2,000 a month, which the
reMarkable's own **Convert to text** uses as well. So search reads at most 1,000 pages a month (counted in the
database, across restarts) and at most 100 an hour; a large library is read over days, and what is left waits for the
next month.

| Variable | Default | What it does |
|---|---|---|
| `RM_HANDWRITING_SEARCH_PAGES` | `1000` | Pages search may send to MyScript per month. `0` turns handwriting search off |

Pages are read in `RMAPI_HWR_LANG_OVERRIDE`'s language, or English.

The reMarkable's own search uses the same text: with the keys set, its **Handwriting** filter finds handwritten
words and typed text inside notebooks and opens the page (tested on a Paper Pro Move with software 3.29.1). A page
written on the reMarkable is in its search about half a minute after it syncs. The reMarkable fetches the text from the
server and keeps it, so it searches offline too. It turns the filter on with a new sign-in from the server: a
reMarkable signed in before the keys were set is asked to sign in again, once, by itself. A page the reMarkable can not take is logged as `the reMarkable
could not take a page of the search index`. The protocol was worked out in
[ddvk/rmfakecloud issue 518](https://github.com/ddvk/rmfakecloud/issues/518).

## Dropbox, Google Drive and OneDrive

Each provider needs an app registered by the administrator; [usage/integrations.md](usage/integrations.md#dropbox-google-drive-and-onedrive)
has the steps. Without these, the web app says which are missing.

| Variable | What it does |
|---|---|
| `RM_DROPBOX_APP_KEY`, `RM_DROPBOX_APP_SECRET` | The Dropbox app |
| `RM_GOOGLE_CLIENT_ID`, `RM_GOOGLE_CLIENT_SECRET` | The Google OAuth client |
| `RM_ONEDRIVE_CLIENT_ID`, `RM_ONEDRIVE_CLIENT_SECRET` | The Microsoft app registration |
| `RM_ONEDRIVE_TENANT` | Which Microsoft accounts sign in: `common` (default), `consumers` for an app limited to personal accounts, `organizations`, or a tenant id |

## Screen sharing

The reMarkable shows its screen in the web ui's **Screen share** page, over WebRTC.

| Variable | Default | What it does |
|---|---|---|
| `ICE_SERVERS` | Google's public STUN server | WebRTC servers as JSON: `[{"urls":["stun:stun.l.google.com:19302"]}]`, or with TURN, `[{"urls":["turn:turn.example.com:3478"],"username":"CHANGE_ME","credential":"CHANGE_ME"}]`. A TURN server is needed when the reMarkable and the browser are on different networks |
| `MQTT_PORT` | `8883` | The MQTT port, for software before 3.27. It takes 256 connections at once, `RM_MAX_CONNECTIONS_PER_ADDRESS` from one address and 16 for one account; a TLS handshake has 15 seconds |
| `MQTT_LISTEN_ADDRESS` | `LISTEN_ADDRESS` with `TLS_CERT` and `TLS_KEY`, else `127.0.0.1` | The address MQTT listens on. Without TLS, MQTT carries the tablet's token readable, so by default it is reachable from this machine only: a proxy here that ends TLS for it. A proxy in another container needs `0.0.0.0` here, and the port must stay off the host's network |

- **Software 3.27 and later** start a session over the normal HTTPS connection. Nothing to set up.
- **Software before 3.27** uses MQTT, with `vernemq-prod.cloud.remarkable.engineering` pointed at the server. The
  connection has to be TLS, since it carries the tablet's token: either set `TLS_CERT` and `TLS_KEY`, and MQTT then
  listens on `LISTEN_ADDRESS` with them, or let a proxy end TLS and pass plain MQTT to the server's `MQTT_PORT`. The
  Compose example publishes no MQTT port; with `TLS_CERT` and `TLS_KEY` set, add `- "8883:8883"` under `ports` for
  it, never without them. A reverse proxy has to pass it as TCP, not HTTP; this one passes the tablet's TLS through
  to a server that has `TLS_CERT` and `TLS_KEY`:

  ```nginx
  stream {
      server {
          listen 443;
          proxy_pass rmfakecloud:8883;
      }
  }
  ```

- **Firefox over USB:** Firefox hides the reMarkable's USB network from WebRTC until the site may use the
  microphone. The **Screen share** page shows **Enable Firefox USB access**, which asks for that permission and
  stops the microphone at once; nothing is recorded or sent.

## Events for other programs

| Variable | What it does |
|---|---|
| `RM_NATS_URL` | Also sends every event of every account to a NATS server, as `rmfakecloud.<user>.<kind>`: `nats://host:4222`, with `user:password@` or `token@` before the host when it needs a login |

The web ui gets the same events without any setting; this is for other programs that should act when something
changes, without asking the server again and again. The kinds are `doc.uploaded`, `doc.changed`, `doc.deleted`,
`doc.archived`, `doc.restored`, `doc.archive_deleted`, `doc.shared`, `doc.received`, `folder.created`, `email.sent`,
`email.failed`, `device.paired`, `device.unpaired` and `sync` (a reMarkable synced).

## Backup to S3-compatible storage

With these set, the server keeps a copy of its data folder in a bucket. The local folder stays the one the server
works from, so a slow or missing bucket never stops a sync, and a document a reMarkable asks for that is missing
locally is fetched from the bucket.

| Variable | What it does |
|---|---|
| `RM_S3_ENDPOINT` | The storage's address, for example `https://s3.example.com`, or `http://rustfs:9000` for [RustFS](https://docs.rustfs.com/) or [Garage](https://garagehq.deuxfleurs.fr/) on your own machine |
| `RM_S3_BUCKET` | The bucket |
| `RM_S3_ACCESS_KEY`, `RM_S3_SECRET_KEY` | The login |
| `RM_S3_REGION` | The region; default `us-east-1` |
| `RM_S3_PREFIX` | A folder inside the bucket |
| `RM_S3_PASSPHRASE` | A passphrase of at least 12 characters: with it the bucket holds the whole data folder, encrypted |
| `RM_S3_PASSPHRASE_FILE` | A file that holds the passphrase, in place of `RM_S3_PASSPHRASE` (for a Docker secret) |

### What the bucket holds

**With a passphrase**, the bucket holds everything a restore needs to give a working server:

- the documents;
- the accounts and their profiles, and the database (devices, shares, the archive);
- the signing key, so web sessions and paired reMarkables stay valid;
- the linked tablets' keys, links, backups and timelines;
- the queue, the mods' settings, and the Obsidian and Paprika state.

The documents (each account's `sync` and `archive` folders) are copied as they are. Everything else is encrypted first
with [age](https://github.com/C2SP/C2SP/blob/main/age.md), in the
[age crate](https://docs.rs/age/latest/age/)'s post-quantum hybrid form. The key it is encrypted to is made the
first time and kept in the bucket as `.rmfakecloud/key.age`, itself encrypted with the passphrase. The server never
writes the passphrase to the data folder or the log.

The bucket can only be restored with the passphrase: keep it somewhere other than the server. A lost passphrase
loses everything but the documents. A wrong passphrase is reported in the log and the server copies only the
documents, and never replaces the key in the bucket.

**Without a passphrase**, the bucket holds only the documents and each account's profile. The profile keeps the
passwords and sign-in tokens of the account's connected storage (WebDAV, FTP, a NAS, Dropbox, Google Drive, OneDrive)
in clear. Tablet links and backups, the database, the signing key and the
Obsidian and Paprika state are not copied, and a restore gives the documents and the accounts back but not the
tablets' links or the integrations.

Left out either way: files the server is writing, downloads and transfers to a tablet, caches it makes again, and
the lock that marks the folder as in use (`rmfakecloud.lock`).

### When files are copied

- **On write:** documents and profiles, as each is written.
- **Every 10 minutes, and at `s3push`:** everything else that changed since the last pass.
- **The database:** a snapshot made by SQLite while the server runs.
- **Large files:** a file larger than 16 MiB, such as a tablet backup, goes up in parts, and only once.

Each pass ends with a manifest of every file's size and checksum, and it goes up again a few seconds after the server
copies a document or a profile. A restore of an encrypted bucket writes only what the last manifest lists, checked
against it:

- **Libraries:** each library comes back at the root the manifest holds.
- **Profiles and other encrypted files** written after the manifest come back in their newer form.
- **Not written:** anything the manifest does not list, apart from sync files that are newer than it, which are left
  out.

A file removed on the server stays in the bucket but leaves the manifest, so a restore does not bring it back.

The server takes the plain profiles from before the passphrase out of the bucket once their encrypted copies are
there, so the bucket's login needs the right to delete. Once a bucket has a key, the server never puts a plain profile
there again: without the passphrase, or with a wrong one, it copies only the documents.

### What the bucket's owner can see and do

- **Names:** object names show the account names and the tablets' device ids, even when the files are encrypted.
- **Older copies:** whoever can write to the bucket can put an older, valid backup back in place of the newest one. A
  restore ends with the time of the manifest it checked against: compare it with when the server last ran.
- **Versioned buckets:** a bucket that keeps old versions still holds the plain profiles the server took out. Delete
  those versions, or change the passwords of the connected storage.
- **Replays:** a copy of an encrypted file that the server sent after the last manifest, put back later, cannot be told
  from the newest one.

### Commands

- `rmfakecloud s3push` copies whatever changed. Run it after turning the backup on, or after adding the passphrase,
  for a server that already has data.
- `rmfakecloud s3pull` restores an empty data folder from the bucket, with the same `RM_S3_*` settings and the
  passphrase:
  - Every file is checked before it is written, and files already in the folder are kept.
  - A wrong passphrase stops it before anything is written.
  - It ends with how many files it restored and how many failed the check or are missing, and exits with an error
    when any did.

In Docker: `docker exec rmfakecloud /rmfakecloud-rs s3push`
([`docker exec`](https://docs.docker.com/reference/cli/docker/container/exec/)). To restore, run `s3pull` in a new
container of the same service while the server is stopped
([`docker compose run`](https://docs.docker.com/reference/cli/docker/compose/run/) passes `s3pull` to the image's
program), then start it:

```sh
docker compose run --rm rmfakecloud s3pull
docker compose up -d
```

## Accounts from the command line

The server's program also manages accounts. In Docker, run it inside the container:
`docker exec rmfakecloud /rmfakecloud-rs <command>`.

| Command | What it does |
|---|---|
| `listusers` | Lists the accounts, administrators marked |
| `setuser -u NAME -p PASSWORD -a` | Creates the account as an administrator, or sets its password. Without `-p`, a new account gets a random password, printed once, and an existing one keeps its own |
| `setuser -u NAME -s=false` | Switches the account to the old sync (1.0); `-s` switches it back. New accounts use sync 1.5 |
| `root history USER` | Lists the account's library roots (sync 1.5), oldest first: generation, time, hash and how many documents, the current one marked, and a root held back (below) with what it would leave |
| `root rollback USER GENERATION` | Makes that generation's root the account's root again, as a new generation, so every device syncs back to it |
| `backups` | Lists the tablet backups no account owns, which no page shows: those kept before backups had owners, on a server with more than one account |
| `backups assign DEVICE USER` | Gives each of the device's backups that no account owns to the account, and prints which |
| `root allow USER` | Takes the held root: the one a device sent that would have removed nearly every document |

A root a device sends is not taken when it removes every document of five or more, or nine in ten of fifty or more:
it waits in `.root.held`, the log says so, and the device is answered 409. `root allow` takes it when the removal
was meant; `root rollback` goes back further. See [usage/diff-sync.md](usage/diff-sync.md#getting-lost-documents-back).

`setuser` sets the administrator role every time it runs, as the Go server's did: without `-a` the account is not an
administrator afterwards.

The same is in the web ui under **Settings**, **Users and server**, and each person changes their own password under **Settings**, **Your account**.

## The data folder

| Path in `DATADIR` | Holds |
|---|---|
| `users/<name>/.userprofile` | The account: password hash, email, administrator, integrations ([usage/userprofile.md](usage/userprofile.md)) |
| `users/<name>/sync/` | The documents, as the reMarkable syncs them (sync 1.5) |
| `users/<name>/archive/` | Documents archived from the web ui |
| `users/<name>/obsidian/` | The Obsidian integration: `config.json` (the vault's address and keys, the hash of the tablet switch's token) and `state.json` (what was synced of notebooks and handwriting; a `state-before-records.json` or `state-before-notebook-records.json` beside it is the file as it was before its notes moved to the note records). Only this server reads it |
| `users/<name>/notes/` | The note records, `records.json`: one record for each note kept in step with the reMarkable, and one for each notebook made on the reMarkable that has notes in the vault, with the text both sides last agreed on, the form it has on the reMarkable (PDF or notebook) and its document there. The Obsidian integration's sent notes are its records. A folder named as a record's key holds the form of the note that a switch took off the reMarkable (`notebook.rmdoc`, `pdf.rmdoc`), from where the next switch brings it back. |
| `users/<name>/paprika/` | The Paprika integration: `config.json` (the Paprika login, the hash of the app's token), `state.json` (changes not sent yet, the pace Paprika asked for) and `session` (Paprika's session token) ([usage/paprika.md](usage/paprika.md)). Only this server reads it |
| `users/.renamed.json` | Former account names, so tablets paired before a rename keep working |
| `rmfakecloud.db` | History, sent emails, shares, device names, the archive list, the text of pages for search. Deleting it loses those lists (the text is read again), never a document |
| `templates/` | The reMarkable's page templates, copied from it. Only this server reads them |
| `tablets/<device>/` | The tablet link of a reMarkable: this server's SSH key for it (0600), the pinned host key and the address ([remarkable/tablet-link.md](remarkable/tablet-link.md)) |
| `fonts/` | The owner's copies of the reMarkable's fonts, added under **Settings**, **Users and server**, **Fonts and templates**. Only this server reads them |

The folder layout is the original Go server's, so either server can run on the same folder.
