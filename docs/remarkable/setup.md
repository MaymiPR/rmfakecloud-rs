# Pointing a reMarkable at your server

The reMarkable talks to reMarkable's cloud. To make it talk to rmfakecloud, its traffic for reMarkable's cloud
addresses has to reach your server, over HTTPS, with a certificate the reMarkable trusts. There are three ways; the
first is the one [INSTALL.md](../INSTALL.md) uses.

> **Important:** a reMarkable software update replaces the system, and with it every change below. After an update,
> set it up again and pair the reMarkable again.

## A proxy on the reMarkable (recommended)

[rmfakecloud-proxy](https://github.com/ddvk/rmfakecloud-proxy) runs on the reMarkable. It points reMarkable's cloud
addresses at itself in `/etc/hosts`, presents a certificate from its own certificate authority, which it installs on
the reMarkable, and passes everything on to your server's address.

### With the installer

Download the installer for your model from the
[releases](https://github.com/ddvk/rmfakecloud-proxy/releases) and run it on the reMarkable, from the `[computer]`:

```sh
# reMarkable Paper Pro and Paper Pro Move
scp installer-rmpro.sh root@10.11.99.1:
ssh root@10.11.99.1 'chmod +x ./installer-rmpro.sh && ./installer-rmpro.sh install'

# reMarkable 1 and 2
scp installer-rm12.sh root@10.11.99.1:
ssh root@10.11.99.1 'chmod +x ./installer-rm12.sh && ./installer-rm12.sh install'
```

The installer asks for the server's address: give it the same value as `STORAGE_URL`.

### With toltec

On a reMarkable with [toltec](https://toltec-dev.org/):

```sh
opkg install rmfakecloud-proxy
rmfakecloudctl set-upstream https://rmfakecloud.example.com
rmfakecloudctl enable
```

The address is the same as `STORAGE_URL`.

### What the installer does

For reference, or to do it by hand:

1. Makes a certificate authority and a certificate for `*.appspot.com` and the other names below.
2. Copies the authority to `/usr/local/share/ca-certificates` and runs `update-ca-certificates`.
3. Adds these entries to `/etc/hosts`:

   ```text
   127.0.0.1 hwr-production-dot-remarkable-production.appspot.com
   127.0.0.1 service-manager-production-dot-remarkable-production.appspot.com
   127.0.0.1 local.appspot.com
   127.0.0.1 my.remarkable.com
   127.0.0.1 ping.remarkable.com
   127.0.0.1 internal.cloud.remarkable.com
   127.0.0.1 eu.tectonic.remarkable.com
   127.0.0.1 backtrace-proxy.cloud.remarkable.engineering
   127.0.0.1 dev.ping.remarkable.com
   127.0.0.1 dev.tectonic.remarkable.com
   127.0.0.1 dev.internal.cloud.remarkable.com
   127.0.0.1 eu.internal.tctn.cloud.remarkable.com
   ```

4. Runs a small HTTPS proxy as the service `proxy`, which passes everything on to your server's address.
5. Restarts the reMarkable's interface: `systemctl restart xochitl`.

## The reMarkable's hosts file, without a proxy

The reMarkable talks to the server directly, which then has to speak HTTPS itself on port 443:

1. Make the certificate authority and the certificate as above, and install the authority on the reMarkable.
2. Run the server with the certificate: `TLS_CERT`, `TLS_KEY`, `PORT=443` and `STORAGE_URL=https://local.appspot.com`.
3. Add the entries above to the reMarkable's `/etc/hosts`, with the server's address instead of `127.0.0.1`.

The desktop apps can then use the server too, once their machine trusts the authority and has the same entries
([desktop-client.md](desktop-client.md)). The server has to answer on port 443.

## A DNS entry on your router

As the hosts file, but the names point at the server in your router's DNS (Hosts in OpenWRT), so no reMarkable or
computer on the network needs its own entries. Every device that should use the server must still trust the
certificate authority, and no device on that network can reach reMarkable's cloud any more.

## Pairing

1. In the web ui, open **Settings**, **Devices and apps**, **Other ways to connect**, **Pair with a code**. It shows a one-time code of
   eight letters, made when the row opens.
2. On the reMarkable, open **Settings**, then **Account** (on older software: **General**, then **Account**), choose
   to pair or connect, and type the code.

**Check:** **Devices and apps** lists the reMarkable, and the reMarkable's sync status shows no error.

### From a terminal, with "Set up from a computer"

On a reMarkable with SSH and rmfakecloud-proxy installed, **Settings**, **Devices and apps**, **Other ways to connect**, **Set up from a
computer** downloads
`rmfakecloud-rs-setup.sh` from this server ([`tablet/setup.sh`](../../tablet/setup.sh) with the reMarkable patches
added) and shows two commands for a computer: they copy it to `/home/root/` on the reMarkable and run it there with
the pairing code. The second command first checks the copy against the script's sha256, which the page shows, with
[`sha256sum -c`](https://www.gnu.org/software/coreutils/manual/html_node/sha2-utilities.html), and runs it only when
it matches. The script prints each change and makes it only after `y`:

1. the rmfakecloud-rs panel and pairing patches into xovi's `qt-resource-rebuilder` folder, when xovi is there, and,
   when the server has it, rmPaprika's sidebar entry (see [Paprika](../usage/paprika.md#the-sidebar-entry));
2. the cloud proxy's step, `/home/root/rmfakecloud/install.sh install <address>`, which writes the hosts entries, the
   certificate authority and the proxy's service, then, where Vellum is installed, `/home/root/.vellum/bin/mount-restore`,
   which makes the system partition read-only again after the installer; the address is the one it asks for, or
   `--upstream <address>`;
3. the pairing code into `/home/root/.config/homecloud/pair-code`, for the pairing patch.

The proxy passes everything on to that address, so it is never one of the names above, which the proxy answers for
itself: the script refuses them and asks again. It offers the address the web ui was opened at, or else `STORAGE_URL`,
when that is not one of those names; with the web ui opened at one and `STORAGE_URL` at its default
(`https://local.appspot.com`), it offers none, and the server's address on your network or Tailscale is typed in,
for example `http://192.0.2.10:3000`.

It never touches the bootloader, the partitions, the update mechanism or the firmware. The repair command below it runs
step 2 only, `sh /home/root/rmfakecloud-rs-setup.sh --repair`: a software update replaces the hosts file and the
certificate store, and keeps `/home`. On a reMarkable set up before the file had this name, it runs
`/home/root/homecloud-setup.sh`, the same script under its earlier name.

Two options run it without questions, for the cloud only (never rmPaprika's sidebar entry):

- `--plan` prints each change it would make and makes none;
- `--yes` makes the changes under `/home/root` (the patches and the pairing code) without asking, and leaves the
  proxy's step, which writes system files, for a run that asks.

### Without typing the code

[`tablet/pairing-3.29.qmd`](../../tablet/pairing-3.29.qmd) lets the reMarkable's **Pair your device** page, on
software 3.29.1 with xovi, pair with a code from the file `/home/root/.config/homecloud/pair-code` instead of one
typed in. The page reads the file when it opens and the reMarkable is online, empties it, and pairs with the code
as if it had been typed; a code is tried once. The web ui's codes work once and for five minutes, so a code left
in the file after that does nothing. Typing a code works as before.
