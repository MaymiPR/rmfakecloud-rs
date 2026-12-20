# Troubleshooting

When the reMarkable does not sync, go along the connection one link at a time: the server, the address, the proxy on
the reMarkable, the reMarkable's own log. The machines are named as in [INSTALL.md](INSTALL.md).

## The server

1. `[server]` `docker compose logs --tail 50 rmfakecloud` shows the server's last lines. `level=error` lines name
   what failed. The same log is in the web ui under **Settings**, **Users and server**, **Server log**.
2. `[server]` `curl -s http://localhost:3000/health` prints `Working, N clients`. N is the number of reMarkables and
   apps connected right now. When it adds `kept files could not be read`, see the next section.
3. `[computer]` Your HTTPS address opens the sign-in page. If not, the reverse proxy or the certificate is the
   problem, not the server.

For more detail, set `LOGLEVEL=debug` in `.env` and run `docker compose up -d`: every request is then logged.

### A file of the server's own could not be read

The server keeps its queue, each tablet link, the Mods settings and the Obsidian and Paprika settings and state in
JSON files in the data folder. When one of them is there but its words do not parse (a write cut short on a full
disk, for example), the server moves it aside as `<name>.broken-<time>` beside it, logs a `level=error` line, starts
that part again empty and lists the file under **Needs you** for an administrator. The copy aside holds every byte:
mend it or take it from a backup, stop the server, and put it back under its own name. The log line and the list say
what kind of fault it is and where (line and column), never the value found there, since a settings or link file can
hold a password or a token. A tablet's `link.json` moved aside means the tablet is no longer linked: link it again.

When such a file cannot be read at all (a disk error, no permission), or a newer version of the server wrote it, the
server leaves it where it is and does not use it: the queue and the Mods settings then stop the start, and the
Paprika connection of that account does not run. Fix the file's owner or permissions, or start the newer version
again.

### A background task stopped on an error

A background task of the server (the queue, search, the update checks, the S3 mirror, Paprika, Obsidian) that stops
on an error of its own code logs `panic at <file>:<line>`, is listed under **Needs you** and goes on by itself. The
error's own words are not logged, since they can quote a value found in a file. To see them, with the backtrace, on
the server's stderr, set `RUST_BACKTRACE=1` in `.env` and run `docker compose up -d`
([std::backtrace](https://doc.rust-lang.org/std/backtrace/index.html#environment-variables)).

## The reMarkable reaches the server

On the `[reMarkable]`:

```sh
ping -c 1 my.remarkable.com
ping -c 1 local.appspot.com
wget -qO- https://local.appspot.com/health
```

- The first two answer from `127.0.0.1`: the proxy's entries in `/etc/hosts` are in place.
- `wget` prints `Working, N clients`: the proxy passes the traffic on to your server.
- If both the server and the reMarkable are on Wi-Fi, the access point must not isolate its clients from each other.

## The proxy on the reMarkable

```sh
systemctl status proxy
journalctl -u proxy --no-pager | tail -20
echo Q | openssl s_client -connect localhost:443 -verify_hostname local.appspot.com -CAfile /etc/ssl/certs/ca-certificates.crt 2>&1 | grep Verify
```

- The proxy runs: `active (running)`. If the program is missing, the installer was downloaded but not run with
  `install`.
- The last command prints `Verify return code: 0 (ok)`: the reMarkable trusts the proxy's certificate. When
  `update-ca-certificates` ran during the install it said `1 added`.

## The reMarkable's own log

```sh
systemctl stop xochitl
QT_LOGGING_RULES=rm.network.*=true xochitl | grep -A3 QUrl
```

This runs the reMarkable's interface by hand with its network log on. `SSL Handshake failed` means the certificate is
the problem. `journalctl -u rm-sync` shows the sync on older software. Start the interface again with
`systemctl start xochitl`.

## After a reMarkable software update

An update replaces the reMarkable's system, and with it the proxy and the `/etc/hosts` entries. The reMarkable then
asks reMarkable's cloud, gets refused, and disconnects. Install the proxy again (step 5 of [INSTALL.md](INSTALL.md))
and pair the reMarkable again.

## Things to know

- **Files deleted on the server are deleted on the reMarkable.** A file removed from `data/users/<name>/` by hand
  disappears from the reMarkable at its next sync. Delete documents in the web ui or on the reMarkable instead; both go
  to the trash first.
- **A lost user folder:** if a user's folder is deleted by mistake, unpair the reMarkable and pair it again, so it
  uploads everything again.
- **A new `JWT_SECRET_KEY`** signs everybody out and every reMarkable has to be paired again. Keep the key from `.env`
  with your backups, or `jwt.key` in the data folder when the key is not set.
- **The server does not start and names `JWT_SECRET_KEY`:** it is still `CHANGE_ME` or shorter than 32 bytes. Make
  one with `openssl rand -base64 48`.

## Upgrading very old data folders

These apply only to data folders from the original server's early versions:

- Data folders from before version 0.0.3 kept files directly in `/data`. Move them into the user's folder,
  `/data/users/<name>/`.
- Accounts from before version 0.0.5 used sync 1.0. Switch one to sync 1.5 with
  `docker exec rmfakecloud /rmfakecloud-rs setuser -u <name> -s`; the reMarkable then uploads everything again,
  and the old files stay where they were. [usage/diff-sync.md](usage/diff-sync.md) describes the two.
- From software 3.15 on, `STORAGE_URL` takes an `https://` address without a port.
