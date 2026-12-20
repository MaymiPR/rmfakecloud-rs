# The tablet link

The tablet link lets this server run fixed actions on a reMarkable from the web ui, so a step that needs the tablet
does not need a terminal. It is opt-in, for admins, one tablet at a time, and Unlink takes it away again.

The server makes an SSH key of its own for the tablet and puts it in the tablet's `authorized_keys`, limited to one
program, the link's dispatcher ([`tablet/link.sh`](../../tablet/link.sh)). With that key the tablet runs nothing but
the dispatcher's named actions, whatever the server sends. The dispatcher checks its key's tag first, then every word
of the command in its exact form for that action, before it takes its lock or runs anything. The link needs the tablet's own SSH server (Dropbear), so
SSH must be on: over USB, or on Wi-Fi with developer mode on the Paper Pro family. The tablet says whether it is
locked before its SSH greeting; a locked tablet that refuses SSH is asked to be unlocked first.

## Add a tablet

A tablet is linked before it is paired, so a new tablet needs no setup by hand.

In the web ui, open **Settings**, **Devices and apps** and choose **Add a tablet**. Its dialog has three steps:

1. **Link:** one of the ways under Link a tablet.
2. **Pair:** the server writes its two interface patches (when xovi is there), a pairing code and the cloud proxy,
   then runs the proxy's own install, which changes the system files below, and restarts the tablet's interface.
3. **On the tablet:** **Settings**, **Account**, then pair; the pairing page fills in the code by itself. A tablet
   unpaired only here still holds its device token and shows as connected: the step then says to disconnect first.
   The token never leaves the tablet. Without xovi, the step shows the code to type.

**Check:** the dialog waits on the last step and ends with **The tablet is paired**; the tablet then shows in
**Devices and apps** under its model's name and the link is the device's. Closed earlier, the tablet's page shows **Waiting
for the tablet** while the code works (5 minutes), and **Steps** opens the dialog again; Pair asked again meanwhile
only writes a new code and restarts nothing. A code that runs out first leaves **Not paired yet**, with **Pair** for
a new code and **Remove**.

A tablet linked here before and added again gets a new key; once it pairs, the new link takes the old link's line
out of `authorized_keys` at its next check, through the dispatcher and by the old line's tag. A line goes only when
its last word is that tag; the new key's own line and every line that is not a link key's stay.

## Link a tablet

In the web ui, open **Settings**, **Devices and apps**, choose the tablet, then **Link**. The dialog offers three ways side by side, and a
fourth under **Other ways**:

- **Home network:** the tablet and this server on the same Wi-Fi. Type the tablet's address (under **Settings**,
  **Help**, **About**) and its root password (under **Copyrights and licenses**), and choose **Link**.
- **Tailscale:** both on your tailnet, with [Tailscale SSH](https://tailscale.com/kb/1193/tailscale-ssh) on the
  tablet. Type the tablet's Tailscale name or address and choose **Link**. No password is used.
- **USB:** the tablet cabled to this server's machine. The address is `10.11.99.1`; then the root password, as on
  the home network.

**Check:** the tablet's page says **Linked** in green, with its software version. **Manage** shows the pinned key's
SHA256 fingerprint, the one `ssh` shows on a computer the first time it connects to the tablet.

### With the root password

The server uses the password for one connection, writes the dispatcher and its key, then checks the link with the key
alone. The password is never kept or logged, and only an admin can send it. Before it is sent:

1. The address the connection reached must be private: RFC 1918 or link-local IPv4, or a unique local IPv6 address
   (`fc00::/7`); never a public address, loopback, a Tailscale address or one of this server's own. Only port 22 is
   tried.
2. This server's own end of the connection must be in the USB network (10.11.99.0/29), or the tablet's address must be
   on the home network: one of `RM_HOME_NETWORKS` when it is set ([CONFIGURATION.md](../CONFIGURATION.md)), else one
   of the networks this server reaches directly, read from its route table (`/proc/net/route` and
   `/proc/net/ipv6_route`). A server in a container (the image under Docker, which marks it with `/.dockerenv`) sees
   only the container's own network, not the home network: without `RM_HOME_NETWORKS` it cannot tell the home
   network and takes any private address. Set it to the home network (as `192.168.1.0/24`) where the image runs to
   keep the password to that network.
3. **Link** judges the address by the rule above first. Off the home network it connects to nothing and the form says
   to link over Tailscale or USB. On it, the server reads the SSH identification and the host key (nothing secret)
   and pins that key: the password is sent only when the answer starts with `SSH-2.0-dropbear`, as the tablet's SSH
   server does, and only to that key.
4. The form then shows the key in one line, **Tablet key** and its SHA256 fingerprint, with **Check it (optional)**
   folded under it. Checking is the owner's choice: a device in the tablet's place on the Wi-Fi shows its own
   fingerprint, so compare it where the Wi-Fi cannot reach. Cable the tablet to your own computer with USB, run
   [`ssh-keyscan`](https://man.openbsd.org/ssh-keyscan) `10.11.99.1 > tablet-keys.txt`, then
   [`ssh-keygen`](https://man.openbsd.org/ssh-keygen) `-lf tablet-keys.txt`; one line must show the same `SHA256:`,
   as Dropbear answers with the same host key on every network.
5. The password goes after asking root's login methods with SSH's `none` method (nothing secret) and finding a
   password login among them. This turns away a computer, a printer or a phone typed by mistake. A wrong password
   says **Wrong password. Try again.** and the form stays, with the key it read; a second try does not read it again.
6. An account, a tablet address as typed and the address a name is looked up to get five tries a minute each,
   whatever came of them.

A failed lookup, a closed port, silence, another SSH server and a device that is not Dropbear all get one message,
and every first read of the key, a tablet found included, answers after the same wait (10 seconds), so the form does
not map the network by its words or its time. A typed public, Tailscale or loopback address is refused at once, before anything is
sent. At **Link** the network rule comes first; then a device that does not offer root a password login, or whose SSH
fails, gets that same message, and nothing it said is passed on. The tries make guessing a password slow.

A tablet not linked yet keeps the host key its first read saw for 10 minutes: a new read that meets another key keeps
nothing and says so, with both fingerprints. If the tablet was reset meanwhile, link again once the 10 minutes are
over.

**What remains:** at the one first link, a device already on the home network can answer in the tablet's place at its
address. The owner accepts that risk on the home network: that device gets the root password unless the fingerprint
was checked first. Over USB, over Tailscale, or once the fingerprint is checked over USB, this does not apply.

After the first link the host key is pinned. Every later connection uses the server's key alone and refuses a changed
host key: the tablet's page says **Host key changed** and offers **Forget this tablet**, which forgets the link here
after a confirmation, even when the tablet does not answer; link it again only once you know it was reset or
replaced. Linking again at another address for a linked tablet changes only its address when the same host key
answers, and refuses another.

### With Tailscale SSH

The server logs in to Tailscale SSH as root with no credentials (SSH's `none` method), which Tailscale SSH accepts
when the tailnet's SSH rules let this server's node in. It writes the dispatcher and its key as linking does and
starts the link's own SSH port on the tailnet (see Over Tailscale below), then pins the host key that port answers
with, over the tailnet, and uses only its key from then on. Before it writes anything, it reads three things over
that login, without changing any: the model in `/proc/device-tree/model` starts with `reMarkable`, `/usr/bin/xochitl`
is there and `/home/root` is a folder. Another node, such as a computer or this server's own machine typed by
mistake, gets nothing written. A node made to answer like a reMarkable passes; the tailnet's SSH rules decide which
nodes may be reached at all. The link's own port needs xovi and developer mode on the tablet.

When the rules ask for a [check](https://tailscale.com/kb/1193/tailscale-ssh#configure-tailscale-ssh-with-check-mode),
Tailscale holds the login and gives a link to approve it once. That is a step, not a failure:
`POST /ui/api/tablets/<device>/tailscale` answers at once with `202` and `{"waiting": true, "approve": "<link>"}`, and
the login goes on waiting, for at most 10 minutes. `GET` on the same address says how it goes: still waiting, the
link once it is made, or why not. Under the Tailscale name a box says **Approve it in Tailscale, once**, with the link,
which opens in a new tab, and **Copy**; the page asks every 2 seconds and goes on by itself once it is approved. The
link is the one Tailscale's own answer gives, and the page shows it as a link only when it starts with
`https://login.tailscale.com/`, else as plain text. The server never follows it and never writes it into its log.
Once the login is let in, before it reads or writes anything, the server looks again that the account is still an
administrator and the tablet still its own: an unpair in the meantime writes nothing. The audit line that names the
account is written when the link ends, whether or not the page is still open.

A name must resolve on this server to a `100.64.0.0/10` address (the node's address in `fd7a:115c:a1e0::/48` beside it
is set aside). `100.64.0.0/10` is also the shared address space carriers use, so that address is taken only when this
server is on a tailnet itself (it reaches the node from a `100.64.0.0/10` address of its own, on a machine with a
Tailscale interface), when the name typed is the full [MagicDNS](https://tailscale.com/kb/1081/magicdns) name ending
in `.ts.net`, or when Tailscale's own resolver, `100.100.100.100`, names the address with such a name (a PTR lookup,
which a carrier's network does not answer that way). A short name works in a container on a host on the tailnet, as
that resolver names the address; a typed address is taken the same way. Otherwise the dialog says **Type the tablet's Tailscale name instead.** A name that does not resolve
on this server says so, apart from a node that does not answer.

### Link again

**Link again**, for a tablet linked before, needs no password: the server reaches it with the link's own key and the
pinned host key and sends its newer dispatcher over that key (from dispatcher 45). A dispatcher older than 45 cannot
take one, so the link dialog opens to link it with the password. A key the tablet no longer takes, or a host key
that changed, links from the start.

### Forget this tablet

**Forget this tablet** is for a linked tablet that does not answer: lost, sold or wiped. **Manage** shows it while
the last read did not reach the tablet. `POST /ui/api/tablets/<device>/forget`, with `{"unpair": true}` when the
dialog's **Unpair it too** is ticked (it starts ticked each time the dialog opens), takes it off this server without
sending it anything:

- **Who:** only the administrator whose tablet it is (the account the link belongs to); for another account the
  tablet is not found.
- **Refused while it answers:** the server holds the tablet, so no action starts meanwhile, then tries its address
  and its Tailscale address for at most 10 seconds. When the tablet answers with its pinned host key, Forget is
  refused (409) and **Unlink** and **Unpair** apply, as they reach it. Nothing is signed in to and nothing is sent: the
  connection ends after the key exchange. Another host key at its address is another device, so it is forgotten.
- **What goes here:** the link (its key, its address and pinned host key, its token for the rmfakecloud-rs panel), the
  actions waiting in the queue for it, and the last read. With **Unpair it too**, the
  pairing goes as **Unpair** takes it: its device token and every user token made from it are revoked, and what it has
  open is closed.
- **What stays here:** its backups, and its timeline, with the forget in it, as the tablet's record.
- **What stays on the tablet:** this server's key in its `authorized_keys`, the dispatcher, the cloud patches and,
  without **Unpair it too**, its device token, which still works: whoever has the tablet can still read and change the
  account's documents here until it is unpaired. The dialog says so next to the tick. To take them off, link it again
  (**Add a tablet**) and remove the old key under **Other link keys**, or reset it to its factory settings.

## Actions

A linked tablet's page (**Tablet**) has a header line (its name, model and software, and the link's state) and five
tabs, each with its own address: **Overview** (what needs you; six cards, each pressed as a whole: **Sync**,
**Backup**, **reMarkable OS**, **Mods** once mods are set up, **Upgrades**, which opens **Update everything**, and
**This tablet**, which opens **Manage**: name, details, **Over Tailscale**, **Other link keys**, **Link again**, **Unlink**, **Forget this tablet**
while it does not answer, **Unpair**; then the **Log**), **Mods** (the mods of Vellum and this server's own pieces, see
[integrations.md](../usage/integrations.md#mods)), **Backups**, **reMarkable OS** (**Partition A** and **Partition B**, one **Running**, one **Standby**, a
newer version with **Install**, **Other versions** in a fold, and **Updates from reMarkable**) and **Tools**. **Tools**
has four groups: **Link to this server** (**Syncing** with **Sync now**, **Reconnect**, the **rmfakecloud-rs patches** and
the **Cloud proxy**), **Server packages** (each package with its own button, and **Update all**), **On
the tablet** (**Keep awake** when rmKeepAwake is installed, **Sleep screen**, **Default** or **Custom**, with **Reset** and **Choose**, **Configuration**,
**File Browser**, **Screen share**) and **When something is off** (**reMarkable UI** with **Restart**, **Mods** with
**Stop**, **Hashtable** with **Rebuild**, **System partition mods** with **Re-enable**, **Check OS** with **Check**,
**xovi-extensions** with **Debug**, and **Vellum** with **Uninstall**). Every row is its name, its action, and one
state word in one column at the right, so the states line up; a line under the name only says what needs you. Each state is a word with its
colour, the same on every page: green when it is there and right, yellow for an update or something to do, red
when it is missing or broken, a grey ring when it is not known or the tablet does not answer. Rows show only what
the tablet has, and a row that is done keeps at most a quiet button to do it again.

The page reads the tablet as it opens and every 15 seconds while it is in view, with no button to press; the small
button beside **Linked** reads it at once. The server reaches the tablet for these reads at most every 20 seconds,
leaves one that does not answer alone for longer each time (up to 5 minutes, shown as **Not reachable**), never
while an action holds it, and logs a read only when the link's state changes. **Link again** shows when the tablet
no longer takes the server's key. Every action refreshes the page when it ends; the **Devices and apps** list and the
**On the tablet** rows of the integrations stay current the same way, from what the server last read.

These reads only read: the dispatcher's `system` action reads `/etc/os-release`, `rootdev --active` and
`--next-boot`, `/sys/devices/platform/lpgpr/swu_status`, the `AutoUpdate` line of `xochitl.conf` (the tablet's own
switch writes it, and stops or starts `update-engine`), whether `update-engine` is active and enabled, whether xovi
is loaded into the running interface, which of xovi, qt-resource-rebuilder, AppLoad, the hash table and Vellum are
there, their versions from Vellum's package list, the software Vellum was last set up on, the first 128 bytes
of the hash table, and from dispatcher 78 whether `xochitl.conf` names a sleep screen of its own (`SleepScreenPath`,
`sleepscreen=custom` or `default`), and from dispatcher 79 Tailscale's state (`tailscale=up` while
[`tailscale status`](https://tailscale.com/kb/1080/cli#status) says it runs, which it does only signed in, `down`
where a `tailscale` program is there but not up, `none` without one). It runs none of the updater's scripts and
changes nothing.

The hash table (`/home/root/xovi/exthome/qt-resource-rebuilder/hashtab`) is a run of entries, each an 8-byte key, a
4-byte length and its bytes; one key holds the software the table was built for. **Hashtable** says **Matches**
when that is the tablet's software, **Rebuild** when it is another (after a software update the patches find
nothing until it is rebuilt on the tablet), and **Missing** when there is none.

Each action first says what it reads and writes, and runs only once that is confirmed; each checks that the link on the tablet is this server's.

| Action | What it does |
|---|---|
| **Pair** | For a tablet added with **Add a tablet**: the patches and their `config.qml`, a pairing code into `/home/root/.config/homecloud/pair-code`, the cloud proxy's pinned build, then the proxy's own install (below) |
| **Reconnect** | Runs the cloud proxy's own repair after a software update took its system files, else its install again with this server's address (below) |
| **Sync now** (Cloud) | Not a link action: the server sends the tablet the push it sends after any change made elsewhere, over the tablet's open notification socket, and the tablet syncs. An asleep tablet has no socket open, so it is told so and syncs as it wakes. Nothing is asked first, since nothing on the tablet changes |
| **Restart** (Interface, the reMarkable UI or the mods) | Starts the interface again through xovi's start when the tablet has xovi, so the mods load, else through systemd. Refused while the interface fails by itself. Each start counts against the tablet's own limit, so it is asked first |
| **Check software** (Tools) | Not a link action: from what Vellum had at its last read and Vellum's package list, says for each installed package whether its version works on a software version typed in, another version does, or none does. Nothing on the tablet is read or changed |
| **Stop** (Interface, the mods) | Starts the interface through xovi's stock start, without the mods, until its next restart; without xovi's stock start, through systemd. Under the guard, asked first, and refused while the interface fails by itself |
| **Rebuild** (Interface, the hash table) | Runs qt-resource-rebuilder's `rebuild_hashtable` with the interface stopped and no input; the tablet asks for its passcode on its own screen. Its last 50 lines show in a dialog, then the interface starts with the mods |
| **Choose** and **Reset** (Interface, the sleep screen) | Sends a PNG of at most 8 MiB with its sha256 to `/home/root/.homecloud/sleep-screen.png` and sets `SleepScreenPath` under `[General]` of xochitl.conf, a copy of the file kept first (named and pruned to the five newest as the other copies are) and the line changed while the interface is stopped; **Reset** takes the line and the picture away. Only that one line may differ, or nothing changes, and the picture before stays |
| **Re-enable** (Tools, the system partition mods) | Runs `vellum reenable` under the guard after an OS update, then says `vellum reenable status` |
| **Debug** (Tools, xovi-extensions) | Runs xovi's `debug` start for 30 seconds with the interface stopped, shows its last 200 lines, then starts the interface with the mods |
| **Uninstall** (Tools, Vellum) | Runs `vellum self uninstall -y`, or with **Remove the mods too** `vellum self uninstall --all -y`. Runs only on the owner's confirmed press, whose button names what goes |
| **Install patches** | Writes this server's two interface patches (the rmfakecloud-rs panel with **Archive to server**, and pairing) into `/home/root/xovi/exthome/qt-resource-rebuilder/` and their own settings into `/home/root/.config/homecloud/config.qml` (0600): this server's address and a new token for the tablet, then asks whether to restart the interface, which loads them. The token is good for the rmfakecloud-rs panel and **Archive to server** only; the server keeps only its sha256, the one before stops working, it stops working when the tablet is removed from the account, and **Unlink** deletes the file |
| **Fetch fonts** (**Settings**, **Users and server**, **Fonts and templates**, **From a tablet**) | Reads the tablet's interface (`/usr/bin/xochitl`, about 25 MB) into memory, takes the fonts out of its Qt resources and keeps each one typed text uses in this server's fonts folder, as **Users and server**, **Fonts and templates** does; the program itself is never written or logged. A program whose resources are laid out otherwise is refused. Nothing on the tablet changes |
| **Fetch templates** (the same place) | Reads the tablet's page templates (`/usr/share/remarkable/templates/*.template`) and keeps each valid one in this server's templates folder, as **Users and server**, **Fonts and templates** does. Nothing on the tablet changes |
| **Install triple-tap** (Interface, **Extras**) | Installs [rmTripletap](https://github.com/MaymiPR/rmTripletap) 1.0.0: pressing the power button three times starts xovi again, so the mods come back. Its pinned build (below) is sent to the tablet, and its own `install` copies itself to `/home/root/xovi-tripletap/xovi-tripletap`, writes `/etc/systemd/system/xovi-tripletap.service` and the link that enables it, and starts the service; on a tablet with the shell [xovi-tripletap](https://github.com/rmitchellscott/xovi-tripletap) its service takes the shell one's place. After a software update took its service, **Update** runs its own `repair` instead. It never stops the interface, so nothing restarts. The tablet's page shows its version once installed |
| **Remove triple-tap** (Interface, **Extras**) | Runs rmTripletap's own `uninstall`, which stops and removes its service and its folder. Nothing restarts |
| **Install updates by itself** (Software, **Turn off** or **Turn on**) | Keeps a copy of `/home/root/.config/remarkable/xochitl.conf` in `/home/root/.homecloud/backup/` (the five newest stay), then stops the interface under the guard, writes the file with only its `AutoUpdate=` line under `[General]` changed (beside it, then renamed over it, after what the interface wrote on its way out; refused before anything stops when the file has no `[General]`), stops or starts `update-engine.service`, reads both back, and starts the interface again through xovi's start. The interface keeps its settings in memory, so it shows the new value only once it starts again; a change the file did not keep puts the copy back. Refused while the interface fails by itself. Nothing is disabled or enabled, so `/etc` is not written: the line lasts, and the service runs again after the tablet restarts, as with the tablet's own switch. It runs only on the owner's press, once confirmed, and its progress shows in place of the button; a failure says why and offers **Try again** |
| **Unpair** (Manage) | Not only a link action: the server revokes the device's token and every user token made from it, so the tablet's next request is refused and no sync brings the device back; only pairing again does. For a tablet linked here it then keeps a copy of `/home/root/.config/remarkable/xochitl.conf` (the five newest stay) and, when the file holds a `devicetoken` or `usertoken` line, stops the interface under the guard, takes those two lines away without reading their values and starts the interface again, so the tablet shows itself as not paired. A tablet that is not linked, or not reached, shows as disconnected at its next sync. The link and the tablet's backups stay |
| **Unlink** | Takes the key off the tablet (see below) |
| **Forget this tablet** (Manage, while it does not answer) | Forgets the link here, and its pairing when asked, without sending the tablet anything (see [Forget this tablet](#forget-this-tablet)) |
| **Other link keys** (Manage, **Remove**) | Shown when the tablet holds link keys (`rmfakecloud-link-<id>` lines) that no link of this server has: an old link's that was forgotten here, or another server's. **Remove**, once confirmed, takes off those the tablet names at that moment; another server still linked to the tablet with one loses its link and must link again. This server's own key and every key that is not a link key's stay. Keys of links replaced before this change carry no record, so they show here once |

The cloud proxy is [rmfakecloud-proxy-rs](https://github.com/MaymiPR/rmfakecloud-proxy-rs) 1.0.0 and triple-tap
is [rmTripletap](https://github.com/MaymiPR/rmTripletap) 1.0.0: each is one program that is its own
installer (`install`, `repair`, `status`, `uninstall`), with lines for scripts that its repository's
`docs/INTERFACE.md` keeps stable. The server downloads the build for the tablet (`aarch64` for the Paper Pro family,
`armv7` for reMarkable 1 and 2) from the tool's release, `https://github.com/MaymiPR/<tool>/releases/download/v1.0.0/<program>-1.0.0-<arch>`,
through its outbound guard, checks it against the sha256 pinned in [`src/link/rstools.rs`](../../src/link/rstools.rs),
and the dispatcher checks the same sums again before it keeps it in `/home/root/.homecloud/rs/` (`rs-file`). The
tool's own `install` copies itself into its place from there, and the kept copy is removed. Neither this repository
nor the image carries them. A tablet that already has the pinned version, or a newer one, gets nothing sent: the one
in place runs.

Pair and **Reconnect** run `rmfakecloud-proxy install <address>`, with the address the web ui is opened at and
`--allow-http` for an `http` address; the dispatcher refuses an address the proxy answers for itself. It writes
`/home/root/rmfakecloud/proxy.yml`, `/etc/hosts`, `/etc/systemd/system/rmfakecloud-proxy.service` and the link that
enables it, `/usr/local/share/ca-certificates/ca.crt` and the trust store in `/etc/ssl/certs/`, and restarts the
interface once, only when the names it resolves or the authorities it trusts changed; Pair and Reconnect then start
it again when it did not, as the patches load at a start. On a tablet with the Go proxy it takes its place.
**Reconnect** runs `rmfakecloud-proxy repair` instead when the proxy's status line says a software update took its
system files. When an install fails midway, the dispatcher puts the address it passed on to before back by the same
install, and the page says so. The proxy's own `uninstall` is never run through the link.

The first switch from the Go proxy can be taken back. Before it, the dispatcher copies the Go proxy's whole folder
`/home/root/rmfakecloud/` (its program, certificates, key and installer) to `/home/root/.homecloud/rs/go-proxy/`, mode
700; every install that ends with the Rust proxy answering removes that copy, also one an earlier run left. The
switch counts as done only once, within 10 seconds, the Rust proxy's `status` line says `system=yes certs=ok
active=yes repair=no` and, where the tablet has [`openssl s_client`](https://docs.openssl.org/master/man1/openssl-s_client/),
it answers on `127.0.0.1:443` for `my.remarkable.com` with a certificate the trust store accepts; the copy is then
removed. When the install fails, or the proxy does not answer, the dispatcher stops it, puts the folder
back and runs the Go installer in it with this server's address, as **Reconnect** did before: that writes the Go
proxy's service, `/etc/hosts` and its authority in the trust store again and restarts the interface, and the page
says the Go proxy was put back. When the Go installer fails too, the folder stays in
`/home/root/.homecloud/rs/go-proxy/` and the page says so: the tablet does not sync with this server until
**Reconnect** works, and the documents on it stay. When the Rust proxy's install changed the trusted authorities, it
first marked every document as not synced, as the Go installer does, so the change deletes nothing.

The interface restarts only when its question is answered. Where xovi is installed it starts through xovi's own
`/home/root/xovi/start`, so the mods load again, also after the cloud proxy's install; the result says when the mods
did not load. The interface's service reboots the tablet after more than four
starts in 10 minutes, so the dispatcher runs
[`systemctl reset-failed xochitl.service`](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html#reset-failed%20PATTERN%E2%80%A6),
which also resets the start rate counter, before each start it causes: before the proxy's install, before xovi's start
and before a restart. An interface that fails by itself (its unit failed, or systemd restarted it after a crash)
is left alone, its counter too: the server checks first, and the dispatcher again just before, and the action asks
to restart the tablet.

The interface sometimes crashes on its way out, and its unit's `OnFailure=` then starts `remarkable-fail.service`
and `emergency.target`, which reboot the tablet. A drop-in cannot empty `OnFailure=`, as it lists dependencies, so
before each stop it causes the dispatcher masks those units in memory with
[`systemctl mask --runtime`](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html#mask%20UNIT%E2%80%A6),
which writes links to `/dev/null` in `/run/systemd/system/`, and unmasks them with `systemctl unmask --runtime`
once the interface runs again with the mods, on every way the dispatcher ends; a reboot empties `/run` all the same.
The run that masks them notes its process id, the boot (`/proc/sys/kernel/random/boot_id`) and its start time in
`/run/homecloud-link.guard`, so a process id used again is not taken for it. A run ended by a signal (HUP, INT, TERM,
or PIPE when the link drops) starts the interface again when it stopped it, then lifts the masks. A run killed where
no trap runs (by SIGKILL) leaves them masked, so every call of the dispatcher first unmasks masks whose run is gone,
before its action; a read of the tablet notes in the log when it did.
A runtime mask does not reach a unit whose own file is in `/etc/systemd/system`, which outranks `/run` in
[systemd's unit search path](https://www.freedesktop.org/software/systemd/man/latest/systemd.unit.html#Unit%20File%20Load%20Path).
On the Paper Pro `emergency.target` is such a unit, and it requires `rm-emergency.service`, whose file is in
`/usr/lib`. From dispatcher 69 the dispatcher masks `rm-emergency.service` too, so the target's start fails and
nothing reboots. Before it masks, it reads each unit of its list that has a file in `/etc/systemd/system`: such a unit
must require at least one unit, each of them in the list and without a file there. When that does not hold, the
masks would not hold either, so nothing is stopped and the action says so.
It stops the interface itself first: when it crashed on its way out, its unit is failed, `reset-failed` clears it,
it is started as usual, and the action says so rather than failing. When the units cannot be masked, nothing
restarts.

One action runs on a tablet at a time: another one asked meanwhile is refused, and the refusal names what holds the
tablet ("a backup runs on this tablet now"); the page's link buttons wait while one runs. A read of the tablet (Check
link, the slots) holds it only briefly: a press made during one waits up to 30 seconds for it to end instead of being
refused, the slots are read beside whatever holds the tablet, and the page's own reads answer what is known, with what
holds the tablet, instead of a refusal. A read that does not end lets go of the tablet after 30 seconds (Check link
after 60), and the log says which read it was. The tablet holds to this too, whichever server asks (dispatcher 33): every action that writes or
stops the interface first takes `/run/homecloud-link.lock`, noted like the guard, and a second one exits 5 with nothing
changed. A lock whose run is gone is taken over by renaming a fresh lock onto it and reading it back (dispatcher
41), so of two runs that take it over at once only one goes on. Reads run beside it. When the tablet restarts in the middle of an action, the action says so, and the server checks
the link again every 20 seconds for five minutes until the tablet is back.

The Obsidian and Paprika pages install their clients on a linked tablet the same way, each from a row under **On
the tablet**; a page whose user has no linked tablet says to link one in **Settings**, **Devices and apps**.

| Action | What it does |
|---|---|
| **rmObsidian patches** (Obsidian, its status block) | Writes [rmObsidian](https://github.com/MaymiPR/rmObsidian)'s menu entry at its pinned commit into `/home/root/xovi/exthome/qt-resource-rebuilder/rmobsidian-3.29.qmd`, and its `config.qml` (this server's address and a new token) into `/home/root/.config/rmobsidian/`, removes the two icons its older version used there, then restarts the interface through xovi's start. It needs this server's rmfakecloud-rs patch, whose **Archive to server** it leaves to it: without it the action asks for **Install patches** first |
| **rmPaprika app** (Paprika, **The app on the reMarkable**) | Writes [rmPaprika](https://github.com/MaymiPR/rmPaprika)'s sidebar entry when its release has one, its app from its pinned release into `/home/root/xovi/exthome/appload/rmpaprika/` where AppLoad is installed, and its `config.qml` with a new token into `/home/root/.config/rmpaprika/`, then restarts the interface through xovi's start. From software 3.29.1 on, where the sidebar entry opens the app, the AppLoad copy is not written, and one already there is moved into `/home/root/.homecloud/backup/appload-rmpaprika/` (dispatcher 58), so the tablet shows the app once |

Their files are downloaded when they are installed, from the owner's own repositories at the pins in
[`src/link/clients.rs`](../../src/link/clients.rs), and checked against their sha256; the dispatcher keeps each one
only at its one place under `/home/root/`. The new token works once the tablet has its `config.qml`, and the one
before stops working then.

Every read also checks each client's `config.qml` (the rmfakecloud-rs panel's, the **rmObsidian patches**' and the **rmPaprika
app**'s): the tablet says the address in it and the sha256 of its token, never the token, and the server compares them
with the token it keeps. The row then says **Connected** in green, or **Token refused** (or **Old address**) in red
with **Repair**. **Repair** writes that `config.qml` again with a new token, restarts the interface so the client
reads it (a client holds its token in memory until then), and reads the file back. The row also says **Token
refused** when the client's requests were refused three times in ten minutes. A new token made on the Obsidian or
Paprika page refuses the tablet's file at once, so its row asks for **Repair**; **Disconnect** keeps the token's
sha256, so connecting again does not. An installed client keeps a quiet **Reinstall**.

Each piece the link installs (the patches, the cloud proxy, triple-tap, the **rmObsidian patches**, the **rmPaprika app** and
the link's software itself) has one row, which every read and every action bring up to date. The server compares
the sha256 of the piece's main file on the tablet (triple-tap's version, the dispatcher's number) with its own pin:

| Row says | Button | When |
|---|---|---|
| **Not installed** (red) | **Install** | the tablet has none |
| **Installed** (green), *version* | none | the tablet has the pinned one |
| **Update** (yellow), *installed* to *pinned* | **Update** | the tablet has a version this server pinned before |
| **Changed** (yellow) | **Reinstall** | the file matches no pin this server ever had: it was changed by hand. Reinstall asks first; the server refuses to replace it otherwise |

The dispatcher knows the Rust tools by their own files (the proxy's `/home/root/rmfakecloud/proxy.yml` beside its
program, which the Go installer never writes; triple-tap's program `/home/root/xovi-tripletap/xovi-tripletap`, which
the shell version does not have) and reads each one's version from its `status` line. The Go proxy and the shell
triple-tap show as **Update** to 1.0.0, and so does an older Rust tool and one whose status line says
`repair=needed` (its row says a software update took its system files, and **Update** or **Reconnect** runs its own
`repair`). A newer one shows as **Installed** and is never taken back. Only a build this server pins is run; another
build in place is refused untouched, and the page says to run its `uninstall` on the tablet and try again. A tablet
whose link is older than dispatcher 80 keeps the Rust tools it has and never gets the Go proxy or the shell triple-tap
over them; the link software updates itself at the next action.

While an update waits, a small dot marks the tablet's row in **Devices and apps** and the integration's entry under
**Connections**.

The link goes by the tablet's software version, not its model. The **reMarkable OS** card says **Tested** on the versions
the interface patches were built and checked on (3.29 today) and **Not tested** on any other. Only the pieces that
change the interface depend on it: **Install patches**, **Pair**, the rmObsidian patches, the rmPaprika app and
**Convert**. On software they were not tested on, they wait with no button, and the server refuses them. The cloud
proxy, templates, fonts, triple-tap, the system read and the updates switch run on any version.

**Install anyway** is built but off: it is offered (the link's `anyway` says so) only once its put-back is proven on
a tablet. Then, on software they were not tested on, the button says **Install anyway** (or **Pair anyway**) and asks
once, saying that the entry may not appear or the interface may not start, and that the files before are then put
back.

**Install anyway** runs as a trial (dispatcher 24). `trial begin` opens it in `/home/root/.homecloud/trial/`; while it
is open, each patch or client file the action replaces is first copied there, and a file that was not there is
noted. `trial restart` then starts the interface through xovi's start under the guard, and checks that it runs with
the mods and is not restarted for 15 seconds. When it does not, the kept files go back, the new ones are removed,
the interface starts again under the guard, and the row says **Did not work on *version*: put back**. Either way the
trial folder is removed and the guard lifts its masks. A patch can also make the interface power the tablet off,
which ends the trial with it: the trial notes the boot it was opened in, and the first action in a later boot that
takes the lock puts its files back before it runs (dispatcher 41; a read does not). A trial left open in the same boot is put back when the next one
begins. **Pair anyway** checks the interface the proxy's install
started with `trial verify` in the same way. The server remembers the result per piece with the software it was
tried on, and the row says **Worked on this tablet on *version*** or **Did not work on *version*: put back**. The
server refuses the trial unless the request names the action in `?anyway=`, as the page does once it is confirmed.

The **Templates** and **Fonts** rows say **On the server** with how many the server holds, whether they were fetched
from a tablet or added in the web ui. Fetched from a tablet, they remember the software they came from, and say
**Outdated** when the tablet runs another one.

A link made by an older version of this server keeps its reads and **Fetch templates**; its **Link software** row
says **Update**, and **Update** links the tablet again, which updates its dispatcher.

## Server packages

**Server packages** (on **Tools**) lists the pieces this server puts on the tablet itself, by the names the
Connections pages give them: **Triple-tap**, the **rmObsidian patches**, the **rmPaprika app** and **Convert**. Each
row has its state and its own button: **Install** when it is not there (grey, no fault), **Update** when this server
pins a newer one, **Reinstall** when it was changed on the tablet, **Repair** when its token is refused (the
rmObsidian patches and the rmPaprika app; it writes the token again and restarts the interface) and **Remove** where the link can take
it off (Convert). Each asks first, as each restarts the interface. A piece that needs a Vellum package the tablet does
not have (xovi, qt-resource-rebuilder, AppLoad) is refused with the reason; the package manager installs Vellum's
packages and lists nothing of this server's.

**Update all** shows only while at least one installed piece has an update. It asks once, naming each piece with its
installed and new version, then runs one action per piece with `?later=true`, which writes the piece without
restarting the interface, and the last one without it, which restarts it once. A piece that is not installed is never
installed by it. Triple-tap never restarts the interface, so it goes first.

The patches stay under **Link to this server**: **Reinstall patches** reapplies the rmfakecloud-rs patches only, the rmfakecloud-rs panel and
pairing, with the page's `config.qml` and a new token. It never installs, repairs or updates an optional piece; the
cloud proxy (hosts, service, certificate) is its own **Reconnect**.

When a read finds the tablet on another software version than the last read did, and it has the patches or the cloud
proxy, **Link to this server** shows one line: **Software changed to** the new version, from the one before, with one **Reconnect**
button. Nothing runs by itself. Its press, once confirmed, reinstalls the patches, then re-applies the cloud proxy
by its own repair or install, and the interface restarts once and so loads them; without the proxy, the interface
restarts on its own step.
The line stays until both are set up again, by it or by their own buttons, and goes when the tablet is back on the
version it came from.

A restart into the other slot is the same on the same software: that slot's system has none of the cloud connection.
Check link reads the running slot (`os-state`), and **Reboot** on the **reMarkable OS** tab notes the slot it restarts into at once.
**Link to this server** then shows **Restarted into slot A** (or B), and **reMarkable OS** a notice that it started from the standby partition, each
with one **Reconnect** button: it reinstalls the patches, then
re-enables the system partition mods when the tablet has Vellum (Tailscale is one of them), then re-applies the cloud
proxy. **Restart** alone brings the mods back, not the hosts entries, the proxy and its certificate. The line goes
once they are set up again, or when the tablet runs from the slot it came from.

## Convert

**Convert** (on **Tools**, **Server packages**) installs [rmConverter](../usage/convert.md), the converter that runs on the
tablet itself, from this server's image. The image builds [rmConverter](https://github.com/MaymiPR/rmConverter) at the
commit [`tablet/rmconverter.pin`](../../tablet/rmconverter.pin) names, and its build fails unless each file has the
sha256 the pin gives; the server checks each file against the pin again before it sends it, and downloads nothing.
The pinned bytes are an amd64 build machine's, since Cargo names some crates after the machine that builds them, so
the arm64 image takes the amd64 job's build of the same commit and checks it against the same pin.
Its program goes into `/home/root/rm-convert/rm-convert`, xovi's start hook into
`/home/root/xovi/scripts/post-start/rm-convert.sh`, which runs it as a unit that is gone at the next boot, and the
Convert entry into the qt-resource-rebuilder folder. The interface then restarts through xovi's start, which starts it.
**Remove** deletes the three files, stops the unit and restarts the interface; the forms it kept stay. It needs the
tablet's USB web interface on, and **Extras** says so when it is off.

## Keep awake

Keep awake is [rmKeepAwake](https://github.com/MaymiPR/rmKeepAwake), an optional mod that runs on the tablet itself: a
service that keeps the tablet from going to sleep while its switch is on or an app holds it, as a running Paprika timer
does. The package manager offers it and never installs it by default. Its commands, its status line and its files are
the ones of its [interface](https://github.com/MaymiPR/rmKeepAwake/blob/main/docs/INTERFACE.md).

- **Install** (`install-keepawake`, from dispatcher 77) downloads the pinned release's program for aarch64 from
  github.com, checks it against the sha256 this server pins, sends it to the tablet, which checks the sum again
  (`keepawake-file`), and runs the program's own `install` (`keepawake-setup install`). That writes its folder
  `/home/root/rmkeepawake`, the switch in the tablet's own settings (loaded at the interface's next start), its
  service `rmkeepawake.service` and the link that enables it, in the root partition's own `/etc` as well, so it
  lasts. An update is the same install of a newer pin.
- **Repair** (`repair-keepawake`) runs its own `repair`, after an OS update took its service: its status line says
  `repair=needed` until then.
- **Remove** (`remove-keepawake`) runs its own `uninstall`: the service stops, and its folder, its patch, its service
  and its link go.
- None of them restarts the interface; each answers with the status line after it.

Its piece in `pieces` is the version its status line says (`keepawake=0.1.0`, with `+repair` while it needs its
repair), `none` without it, and `nobuild` on a tablet that is not aarch64 (reMarkable 1 and 2), for which it is
unavailable. It is unavailable too while this server pins no release.

`GET /ui/api/tablets/<device>/keep-awake` asks the tablet (`keepawake status`) and answers what its status line says,
never a flag the server keeps:

```json
{"installed": true, "version": "0.1.0", "repair": false, "switch": "on", "holding": true, "reasons": ["switch", "paprika"], "until": 1766150000}
```

`PUT` with `{"on": true}` or `{"on": false}` runs `keepawake on` or `off`, which writes only its switch file, and
answers the line the program says once its service took the change. Both run beside whatever holds the tablet. A
tablet without the mod answers `installed: false` to the `GET`, and its `PUT` is refused; a dispatcher before 77 is
told to update.

## Tailscale

Tailscale is a Server package of the link's own: Tailscale's official
[static programs](https://pkgs.tailscale.com/stable/#static) of the release this server pins (1.104.5), run on the
state Vellum's Tailscale package uses, `/home/root/.local/var/lib/tailscale`, so a tablet that was signed in stays
signed in. Nothing of it lives in Vellum's folder, so removing Vellum takes none of it. It starts at each boot by
itself, from a unit file of its own, whether or not xovi starts.

- **Install** (`install-tailscale`, from dispatcher 79) downloads the archive for the tablet's board (aarch64 for the
  Paper Pro family, armv7 for reMarkable 1 and 2) from pkgs.tailscale.com, checks it against the sha256 Tailscale
  publishes beside it, which this server pins, and sends it (`tailscale-file`). The dispatcher pins the same two
  sums and takes only its own board's. It keeps `tailscaled` and `tailscale` only once each answers `--version` on the
  tablet; otherwise nothing changes and the Tailscale that runs keeps running.
- Then `tailscale-setup install` notes the port and tun mode the running daemon has (from its command line, else
  Vellum's `/home/root/.vellum/etc/default/tailscaled`, else port 41641 and userspace networking) in
  `/home/root/.homecloud/tailscale/flags`, and writes the hook `/home/root/xovi/scripts/post-start/homecloud-tailscale.sh`,
  which xovi's start runs at each boot, and the boot unit's file beside the programs. In a unit of its own
  ([systemd-run](https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html)), it stops the daemon that
  runs, `tailscaled.service`, once, moves the programs into `/home/root/.homecloud/tailscale/bin` and runs the hook,
  which starts `tailscaled` with `--state`, `--socket`, `--port` and the tun mode
  ([tailscaled's flags](https://tailscale.com/kb/1278/tailscaled)) as the unit `homecloud-tailscaled`. An update is
  the same install of a newer pin, and an install again writes the hook again.
- Once the daemon holds (below), the unit writes its boot unit, `/etc/systemd/system/homecloud-tailscaled.service`:
  Tailscale's own unit with this folder's paths, after and requiring `home.mount` as Vellum's was, enabled with its
  link in `multi-user.target.wants`, where Vellum's `tailscaled.service` link is taken away. It is the one file of
  Tailscale outside `/home/root`. To write it, the system partition is made writable and, on a Paper Pro, `/etc`'s
  overlay is taken off, as Vellum's `mount-rw` does; then both are put back as they were, as its `mount-restore`
  does, the overlay with the options `/proc/mounts` gave it. Each is checked in `/proc/mounts` afterwards; what was not
  put back (`left=etc`, `left=root`) is said in `tailscale-setup state`, and the server says it in words with the
  way back: a restart of the tablet mounts both as at every boot. Nothing restarts: the daemon that holds runs on, and the file starts it from the next boot. Where the file
  cannot be written, the daemon runs on, the hook starts it at xovi's start, and the result is `unbooted`, which the
  server says.
- The new daemon counts as running only once it holds: where Tailscale was up before, it has to be up again
  ([`tailscale status`](https://tailscale.com/kb/1080/cli#status)) within a minute; then the unit has to stay active
  for 5 seconds with the same main process and no restart (`MainPID` and `NRestarts`, from
  [`systemctl show`](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html)). Otherwise the unit puts
  back what ran before: on an update, the link's earlier programs, kept aside until then; over Vellum's, it takes the
  hook, the programs and the flags away and starts `tailscaled.service` again. Where Vellum's program is gone while
  its daemon still runs from the deleted file, the install first keeps a copy of that running program (from
  `/proc/<pid>/exe`) in `/home/root/.homecloud/tailscale/was`, and the way back starts that copy, with the port and
  tun mode it ran with, as `homecloud-tailscaled` until the next boot. An install judges whether Tailscale was up
  with the new `tailscale` program against the running daemon. It notes `restored`, and the server says
  the tablet runs Tailscale as it was; Vellum's packages stay.
- Once the link's own runs, Vellum's own `tailscale` and `tailscale-tun` packages, where Vellum lists them, go
  through Vellum's own removal (`vellum-del`), which keeps what Vellum had for a take back. Their unit is stopped
  already, so nothing restarts again; the tun mode they ran with is the one the link's own keeps. The package
  manager never offers either: they are not in its list, Update all leaves them, and an install or update of them by
  name is refused.
- A link over Tailscale drops while the daemon restarts; the unit goes on and notes how it went, and the server reads
  `tailscale-setup state` again over a new connection, every 5 seconds for 4 minutes.
- **Remove** (`remove-tailscale`) deletes the hook, stops `homecloud-tailscaled` and deletes the boot unit, the
  programs and the flags. The state stays, so a later install signs in as before. It cuts the way in over the
  tailnet, as Unlink does, so it runs only on a press, never from the queue.
- None of them restarts the interface or the tablet.
- An OS update replaces the system partition and with it the boot unit; everything in `/home/root` stays. Until the
  unit is written again, the hook starts the daemon at xovi's start. The piece then says `+repair`, and **Install** of
  the version already there writes the hook and the boot unit again (`tailscale-setup repair`), with no download and
  no restart of a daemon that runs; where that does not leave it running, the whole install follows. The one case
  left: after an OS update, on a tablet whose xovi does not start, the daemon does not start until that Install runs,
  which needs the link over the home network or USB.

Its piece in `pieces` is the version it has (`tailscale=1.104.5`, with `+repair` while its hook or its boot unit is
gone), `vellum`
while Vellum's `tailscaled.service` runs a program in Vellum's folder, `none` without either, and `nobuild` on a board
without a pinned archive. Vellum's is shown as changed: an install puts the link's own in its place on the same state.

## Safe to do now

`GET /ui/api/tablets/<device>/readiness` says whether now is a good time for changes on one of the caller's tablets,
in one plain sentence (`reason`), with what it is made of:

- `busy`: a backup, a restore, a software install or another action that holds the tablet now, from the server's
  own state. A read of the tablet is not counted: it ends within seconds.
- `reachable`: one quiet read over the link, kept for 20 seconds, beside whatever holds the tablet and within 30
  seconds. It runs `status` and, from dispatcher 75, `facts`: one line with the tablet's own battery and whether it
  charges, its clock, the room under `/home/root` and the interface's starts in the last 10 minutes of this boot. It
  reads only, takes no lock and writes nothing.
- `restarts`: those starts and when fewer than 2 are left (`nextOkAt`). A restart begins the count again, as systemd's
  own limit does, so right after a restart the boot's own start counts as one. `count` is null where the tablet does
  not say it.
- `battery`: `{percent, charging}` from `facts`, null from an older dispatcher.
- `lastSeen`: the tablet's last contact with the cloud. A tablet that is not reached and has no notification socket
  open is said to be asleep or off the network.

## Settings

**Settings** (in **Tools**, dispatcher 25) shows the tablet's own settings, `xochitl.conf`, and changes one at a
time:

- `conf-read` lists each setting whose section and name are plain words. A setting whose name says it holds a secret
  (a token, a password, a passphrase, a key or an e-mail address) is listed without its value, and the link never
  changes it. From dispatcher 34 the same holds for every key of `[wifinetworks]` and every value Qt stores typed
  (`@Variant(...)`, `@ByteArray(...)`), where a Wi-Fi passphrase can be; a new value cannot start with `@`.
- `conf-set SECTION KEY` sets one setting that is there already to the one line it is given (at most 300 plain
  characters). `conf-restore NAME` puts the whole file back from a copy.
- Each keeps a copy of the file first in `/home/root/.homecloud/backup/` (the five newest stay), stops the
  interface under the guard, makes the change in what the interface wrote on its way out, checks that nothing else
  changed, and starts it again. They do not run while the interface fails by itself, nor on software they were not
  tested on. When the interface does not run steadily with the change (dispatcher 36), the file comes back as it
  was and the interface starts again. Steadily means active and not restarted for 15 seconds; from dispatcher 41
  the mods are left out of it, so a mod that does not load does not undo a setting.
- **Earlier settings** is a row that opens to the copies kept, newest first, each with its time and its own **Put
  back**, which asks first.
- `conf-restore` keeps the credentials of now: tokens, passwords, keys, e-mail addresses and Wi-Fi networks stay as
  they are, so an older copy does not undo a pairing.

## Backups

**Backups** (its own tab, dispatcher 26) keeps a tablet's documents and settings on this server:

- **Back up now** runs `backup-size`, then `backup`, which flushes what the interface wrote and sends
  `.local/share/remarkable/xochitl` and `.config/remarkable/xochitl.conf` as one tar. The interface keeps running.
  The server writes it as it comes to `tablets/<device>/backups/<time>Z.tar`, at most a quarter more than the
  `used` that `backup-size` said plus 64 MiB, never more than the tablet's storage (`used` and `free` together) plus
  64 MiB, nor 64 GB; a tablet that says neither gets no backup. It starts only with room on the server's disk for
  what the tablet said and `RM_DISK_FLOOR_MB` left free, and stops once the disk is down to that floor. It is kept
  only once it reads back whole, a check that writes no second copy. A restore starts only with room for the stream
  it sends and the floor. From dispatcher 40 the tablet sends its settings without their `[wifinetworks]` section, as
  `.homecloud/send/xochitl.conf`, so the Wi-Fi passwords stay on the tablet. The rest of `[General]` comes with it,
  so a backup holds the tablet's cloud token (`devicetoken` and `usertoken`) and its developer password
  (`DeveloperPassword`, the root password for SSH). Keep a backup private, as that password: the server keeps it in
  `tablets/<device>/backups/` in its data folder, readable by the server alone (each file 0600, the folders 0700),
  like the link's key. **Download** gives a copy once confirmed: the confirmation says it holds the tablet's cloud
  token and its developer password, and the server sends it only with `?confirmed=token`.
- A backup is the account's that made or loaded it: the server writes the account's key and the host key of the
  tablet linked then beside it, in `<time>Z.tar.owner`, and lists, downloads, restores and deletes it only for that
  account, whatever tablet is linked under the id. The key is the account's own, kept in the server's database: a
  renamed account keeps it, and a new account under a name used before gets another. A backup or restore running
  on the tablet, its state and its error, are shown to that account alone, which alone cancels it. A backup whose
  host key is not the one pinned now (the tablet was reset or replaced) is listed with a note, downloads as usual,
  and **Restore** waits for a tick that names it.
- Backups no account owns are on disk and no page shows them. When the server starts, a record that holds an
  account's name gets that account's key only when the account of that name today (after any rename) was made
  before the record; a record whose account is gone, or was made again since, waits. On a server with one account
  a backup with no record becomes its own. On a server with more, the log names each one, and the server's administrator gives a device's to an
  account on the host, saying which: `docker exec rmfakecloud /rmfakecloud-rs backups` lists them, and
  `docker exec rmfakecloud /rmfakecloud-rs backups assign DEVICE ACCOUNT` assigns them.
- **Load a backup** takes a file up to 64 GB, a file sent to the tablet is at most 512 MB, and an OS image at most
  2 GB. Each route holds its own limit as the body arrives, and refuses at once a body whose stated length is over
  it (413); each stops when the server's disk falls below `RM_DISK_FLOOR_MB` free (507). A transfer file goes however
  its request ends, a closed page or a reset stream included, and the server removes at start the work files a stop
  left: `.transfer-*` in a tablet's folder, and `.part`, `.check` and `.restore` beside its backups.
- **Restore** asks first, saying that documents changed since the backup go back to that day. It runs
  `restore SIZE SHA256` (dispatcher 31) with a tar the server makes from the backup: only its folders and files
  under the documents folder, and its settings as a copy for **Settings**
  (`.homecloud/backup/xochitl.conf.<time>Z.0`), never over the tablet's own. A backup with an entry of any other
  kind (a link, a long name) is refused whole.
  - The tablet checks room for the backup twice over, then receives the whole tar into
    `.homecloud/restore/` and checks its size and sha256. A tar cut short or changed on its way changes nothing.
  - It unpacks the tar into a folder beside the documents while the interface runs.
  - Then it stops the interface under the guard and swaps in each document of the backup. A document is all the
    entries of its uuid (`uuid.metadata`, `uuid.content`, `uuid/` and the rest). All of the ones it has now move
    aside into `.homecloud/replaced/<time>.<run>/` first, then all of the backup's move in. When a move aside fails,
    what moved goes back and that document stays as it was. A document made since stays.
  - A journal, `.homecloud/swap.journal`, notes each step before it is taken (dispatcher 37). From dispatcher 42 a
    swap cut off is finished before the interface starts again: a run that is killed finishes it on its way out,
    and after a battery gone flat the first action that takes the lock finishes it before it runs. `replaced-list`
    says `swap pending` meanwhile, and **Backups** says **Restore did not finish** with **Finish restore**, which runs
    `swap-finish`.
  - It starts the interface again.

  It does not run while the interface fails by itself, nor on software the link was not tested on, nor through an
  older dispatcher.

  Each restore keeps what it replaced in a folder of its own for 30 days. **Backups** lists these folders under
  **Before restore** (`replaced-list`), beside its own backups under **Tablet backup**, and **Undo restore** swaps
  one in the same way (`replaced-restore NAME`). It keeps the documents it replaces in a new folder, so an undo can
  be undone too.
- **Delete** removes a backup from this server, which can not be undone, so it waits for a tick.

The page says **Restore** for all of it. The code keeps its older names, as stored data and the api carry them: the
timeline's event kind `putBack`, the job kind `restore`, the routes `/backups/NAME/restore` and `/replaced`, and the
dispatcher's `restore`, `replaced-restore` and `swap-finish`.

A backup or a restore runs on its own, holding the tablet until it ends, and the row shows how far it is.

**Restore** has not yet run on a real tablet, only on a stand-in.

## Over Tailscale

**Over Tailscale** (in **Manage**, dispatcher 29) runs `tailnet-ssh on`. Where Tailscale runs on the tablet, it
writes a hook into xovi's start (`/home/root/xovi/scripts/post-start/homecloud-ssh.sh`) and runs it. The hook starts
a dropbear of the link's own as the unit `homecloud-ssh`, which is gone at the next boot until xovi's start runs
it again: on the tablet's tailnet address alone, port 2222, with keys only (`-s`, no password logins), only in
developer mode, and with the tablet's own host key. So the server's key and its forced command hold there as on port
22. Nothing is written outside `/home/root`.

The server reaches the tablet there with its key and the pinned host key before it keeps the address, and from then
on tries it whenever the tablet's own address does not answer. A Tailscale address is taken on port 2222 only.
Until Tailscale is up, as on a slot whose Vellum packages wait for Re-enable, the unit waits for it without failing
(dispatcher 74). `tailnet-ssh off` removes the hook and stops the unit, and the server forgets the address.

Over Tailscale has not yet run on a real tablet, only on a stand-in.

## Slots

On a Paper Pro on 3.22 or later, the **reMarkable OS** tab (dispatcher 28) reads the tablet's two system slots and
changes them only on the owner's own confirmed press. They are two cards, **Partition A** (the lower slot) and
**Partition B**, each with **Running** or **Standby**, its **Version** and its **Compatibility**: **Not tested**, how
many of the installed mods work on it, or **Compatible**. A press on the **Standby** card checks that partition and
sets it to start next, after its dialog. **Newer version** offers reMarkable's newest version for the tablet with one **Install** press, and
**Other versions** (a fold) every version it offers and an image from a file. Once a new slot waits, **Reboot**
restarts the tablet as a press of its own, and a press on the **Running** card sets it to start next again. Nothing
else restarts it. Install, the switch and Reboot each have their own dialog, which says what the tablet will do; when
the tablet can not take one now (away, another action holds it, a low battery), the dialog says why, and nothing is
kept to run later.

- `os-state` reads the software, the running slot, the slot the next restart boots, whether an installed update
  waits (`swu_status`), an install's state, and the tablet's battery and whether it charges (dispatcher 74), which
  the reMarkable OS tab shows next to Install.
- `os-check N` checks the slot that is not running: `e2fsck -fn` and a read-only mount (`ro,noload`, so no journal
  is replayed) under `/run` that reads the version it holds. A slot that is mounted, or that `fuser` finds held,
  is neither installed into nor switched to, and without `fuser` neither happens.
- `os-switch N` sets the slot the next restart boots. It refuses while an install writes or an installed update
  waits. It switches only on the reMarkable Paper Pro Move (`chiappa` in `/etc/hwrevision`), whose boot partitions
  were read; on another model the page says it is not supported. To the other slot it switches only when all of
  these hold (dispatcher 38):
  - the slot passes that check and holds 3.22 or later;
  - its boot partition starts with an i.MX 9 container header (version 0, tag 0x87), read with `dd` and BusyBox's
    `hexdump`;
  - the server saw the slot running, or the last install into it ended well. The server remembers this per tablet
    (`slots` in `link.json`): "booted" or "done" with the version the slot held and the sha256 of its boot
    partition's first MiB, or "installing" or "failed". `os-state`, `os-check` and `os-done` say both values;
  - the slot still holds that version and that boot partition: `os-switch N VERSION/SHA256` compares them on the
    tablet before it switches.

  It resets the slot's error count, runs `mmc bootpart enable`, and reads the next boot back.
- `os-install SIZE SHA256` takes a reMarkable image (`remarkable-production-image-<version>-<model>-public.swu`, for
  the tablet's model, 3.22 or later) on the input. It checks first: no update waits, the other slot is free, the
  tablet's own battery (the supply of type `Battery`, not the pen's) is at 50% or more, or at 20% or more while a
  charger is online, and its level is read, the updater's arguments (`/usr/lib/swupdate/conf.d/09-swupdate-args`) name the key that
  checks an image's signature with `-k` (dispatcher 64), and there is room in `/home`. Once the image is whole it runs the tablet's own updater,
  which checks reMarkable's signature, as a unit of its own (`homecloud-swupdate`), so a dropped link does not stop
  it, and there is no cancel. Once installed, the image boots at the next restart, whatever causes it, and that
  cannot be undone from the page. `os-done` reads how it went once it ends, and removes the image.
- **Newer version** and **Other versions** list the images reMarkable offers for the tablet's model, newer than 3.22 as reManager offers
  them, newest first, from its public storage (`remarkable-software.s3.us-east-2.amazonaws.com`). Only this host
  and `dlqathbgqp3nv.cloudfront.net`, where the images are, are reached, over https, with their addresses checked as
  public, no redirect followed and no system proxy. The list is read up to 16 MB. The list gives each image's
  checksum, its [ETag](https://docs.aws.amazon.com/AmazonS3/latest/userguide/checking-object-integrity.html): an image
  without one is not offered.
- **Install** is one press, as in reManager: the server downloads the
  image (up to the size the list gives and 2 GiB), checks it against the checksum, sends it to the tablet, which
  checks it whole, and the tablet's own updater writes the slot that is not running. A download whose checksum
  differs is removed and nothing is sent. Unlike reManager, which checks no checksum on this path, the server checks
  it before anything reaches the tablet. One install runs at a time on a tablet. It starts only with room for the
  image and 64 MB more on the server, after removing any download a restart cut off. One bar shows it: the download
  is its first half and the send its second, in place of the button.
- **Cancel** stops it while it downloads or sends, and removes what arrived; the tablet removes what it had of the
  image when the link drops. Unlike reManager, whose cancel stops the updater mid-write, nothing stops it once the
  tablet has the whole image.
- An image older than the running software, or any image while the running version is not known, says so in its
  dialog, whose button is **Install the older version**; the page sends the version, the model and the host back,
  and the server checks them word for word.
- An install switches nothing and restarts nothing. Once it has ended, **Reboot into** the new version offers
  **Reboot**, a confirmed press of its own: `os-reboot N VERSION/SHA256` (dispatcher 72) restarts the tablet with
  `systemctl reboot` only into a slot `os-switch` would boot. The slot must be the one that is not running, and a
  new slot must wait (`swu_status` is 1, or the next boot is not the running slot). Its last install must not have
  failed, and its filesystem must pass the check. It must hold 3.22 or later, and still hold the version and boot
  partition the server saw working. Its boot partition must hold a bootloader, and the tablet's own battery must be at 50% or
  more, or at 20% or more while it charges. It runs only on the Paper Pro Move, whose boot partitions were read. It holds the crash guard (see
  [Actions](#actions)) through the shutdown, as its masks in `/run` go with the restart.
- What brings the tablet back from a slot that does not start, as read on a Paper Pro Move from its own units and
  scripts (read only):
  - Verified: `systemctl reboot` reaches `reboot.target`, which runs `rm-apply-ota.service` ("Switch partitions if
    OTA update has been installed and device reboots gracefully"). When `swu_status` is 1 it switches the boot
    partition to the new slot if that is not done yet, and sets `swu_applied` to 1.
  - Verified: on the first boot after that, `rm-emergency.service`, which `emergency.target` starts (as the
    interface's `OnFailure=` does when it fails), runs `rm-emergency.sh`: with `swu_applied` at 1 it enables the
    old slot's boot partition again (`mmc bootpart enable`) and restarts, so the tablet returns to the slot it came
    from. Without `swu_applied` it only restarts.
  - Verified: `rm-reset-boot-count.service` sets the running slot's `root{a,b}_errcnt` to 0 when it stops at a
    shutdown, unless the emergency service ran. Inferred, not read: the bootloader counts failed boots in these and
    falls back to the other slot at some count. The bootloader itself is not read here.
  - So after an install, a new slot whose interface fails is left by the tablet itself. After a switch by hand, which
    sets no `swu_applied`, only the bootloader's count could bring it back, and that is not verified. A slot whose
    kernel does not start reaches none of these scripts.
  - When none of this brings it back, reMarkable's support restores the tablet
    ([support.remarkable.com](https://support.remarkable.com)).
- The checks before a restart stand between a slot that is not sound and the restart, as the boot switch's health
  check does in reManager.
- While a restart waits, the versions and the switch to the other slot are hidden; after a switch, choosing the
  running slot undoes it, which reManager does not offer. The server refuses a switch and a restart while it
  downloads or sends an image, which it knows only until it restarts; while the tablet's updater writes, the tablet
  refuses them itself.
- Before it sends an image, the server reads the image's
  [sw-description](https://sbabic.github.io/swupdate/sw-description.html), the first member of its cpio archive,
  and requires `sw-description.sig` as the second, so an unsigned image is not sent. The description's `version`
  must be the one the file name gives. `os-state` reads the board and its revision from `/etc/hwrevision` ("chiappa
  1.0"). The board's own section of the description (`chiappa = { ... }`) must hold a `hardware-compatibility`
  list with that revision, as itself or by a `#RE:` pattern; a list in another board's section does not count. An
  image that fails a check is deleted on the server and never sent.
- An image older than the software the tablet runs, by the link's last read and again by `os-state` as it is sent,
  is refused unless the page sends `downgrade=yes`, which it does only after a second confirmation that names both
  versions: an older interface may not open what a newer one wrote. **Boot slot next** names it too when the other
  slot holds an older version. The install's confirmation says that after the restart the tablet is linked again
  and the cloud proxy, the mods and triple-tap are re-applied, as they live in the system partition it replaces.
- `os-install` takes the image's size and no more (dispatcher 39), and a run cut off before the updater has the
  image removes it.

These are built and tested against a stand-in tablet only, and have not yet run on a real one.

## Files

**Files** (in **Tools**, dispatcher 27) browses the tablet. The path goes on the first line of the input (two for a
rename), absolute, in plain characters, without `.` or `..` parts:

- `files-list` and `files-get` list any folder and send a file (at most 512 MB) as it is. From dispatcher 30 a file
  is judged by where it really is: keys (`*.key`, `*_key`, `id_*`, `/etc/dropbear`, `/etc/ssh`), the link's own
  files (`.ssh`, `.homecloud`), passwords (`/etc/shadow`), Wi-Fi settings and Tailscale's state are kept back and
  never sent, and from dispatcher 34 also `*.pem`, `/proc/kcore`, a process's `pagemap` and `/sys/firmware`. From
  dispatcher 41 a process's open and mapped files (`/proc/*/fd/*`, `fdinfo` and `map_files`, its threads' too) are
  kept back by the path asked for, as what they lead to may be gone and leave nothing to judge.
  From dispatcher 40 `xochitl.conf` is kept back too, as it holds the Wi-Fi passwords; Settings shows and changes
  it. The clients' `config.qml`, which hold a cloud token, are sent only with `confirmed` on the next line of the
  input, after a confirmation that names the risk. The listing marks each such
  file, and the server sends no file through an older dispatcher. Every list and download is in the audit log, with
  its path.
- `files-put`, `files-mkdir`, `files-rename` and `files-delete` change only what is under `/home/root`, checked on
  the real folder it is in, so a link does not lead out of it. The link's own files (`.ssh`, `.homecloud`), the
  folders the documents live in, and `.config/remarkable` with its `xochitl.conf` (changed through Settings) are out
  of reach. A delete takes a file, a link or an empty folder, and asks first.
- `files-put SIZE [replace]` (dispatcher 36) takes the file's size: it needs room for it and 16 MiB to spare, and
  the file must arrive at exactly that size. It is written beside its name and renamed over it. A file of that name
  is replaced only with `replace`, after the page asks. A part an upload cut off leaves behind goes with the next
  upload to that folder.

Only the account the tablet is paired to (or that linked it, before pairing) uses its Files. The server keeps nothing
of a transfer once it is done.

## Vellum

The link runs [Vellum](https://github.com/vellum-dev/vellum), the tablet's package manager, for **Mods**
of the web ui:

- `vellum-state` reads what Vellum has installed from its own files and never runs `vellum`: the packages, its world
  file, and each file a package owns with the sha1 it has on the tablet now, so a file changed by hand shows. Its
  head line says `stale=yes` when Vellum was set up on another OS than the one that runs. It also gives each source
  in Vellum's `repositories` file, in order, each key in its keys folder by the sha256 of the key's body alone (the
  bytes of a private key never leave the tablet), the state of the last action's snapshot, and the starts line below.
- `vellum-add NAME [VERSION]`, `vellum-del NAMES` and `vellum-upgrade NAME [VERSION]` (or `all`) run `vellum update`
  first where it applies, then the one Vellum command. From dispatcher 66 `vellum-del` takes up to 16 names joined
  by commas (`vellum-del a,b,c`) as one action: one snapshot, one `vellum del a b c`, and one take back for all of
  them; its last line names them joined the same way. Their words are checked before the lock. They run one at a
  time, not while the interface fails by itself, and write only what the package's own recipe writes.
- From dispatcher 63 the whole action runs in its own transient unit,
  [`systemd-run --unit=homecloud-vellum --collect --wait`](https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html):
  the dispatcher itself, started again by systemd with `--vellum-unit` in place of the key's tag. The unit takes the
  tablet's lock over from the run that started it, and holds the lock and the guard to its end, so every other action
  that writes waits, and a dropped link stops none of it: Vellum's runs, the check, the take back and the last start
  of the interface. The run that started it waits for it and passes its output on. The unit ends after 70 minutes
  ([`RuntimeMaxSec=`](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html#RuntimeMaxSec=)).
- Each run of Vellum has a unit of its own, `homecloud-vellum-run`, which ends it after 10 minutes or at 256 MiB of
  memory ([`MemoryMax=`](https://www.freedesktop.org/software/systemd/man/latest/systemd.resource-control.html#MemoryMax=bytes)).
  A run ended there counts as failed. The output of every run goes to
  `/home/root/.homecloud/vellum/homecloud-vellum.log`; `vellum-log` gives its last 200 lines, whether the action still
  runs and its exit code. The log, the exit code and what is kept for a take back live in that folder of the link's
  own from dispatcher 78, because Vellum's own uninstall deletes `/home/root/.vellum` whole; a dispatcher before 78
  kept them in `/home/root/.vellum/state`, and the first Vellum action of 78 moves them.
- `vellum-install SHA256` (from dispatcher 78) puts Vellum on a tablet that has no `/home/root/.vellum`. The server
  downloads vellum-cli's installer,
  [`bootstrap.sh`](https://github.com/vellum-dev/vellum-cli#installation) of release v0.3.3, by that release's own
  address, checks it against the sha256 its README gives, and sends it; the dispatcher takes only that pinned
  release, checks it again as it arrives, and runs it with `bash` in the Vellum unit, under the same limits as a run
  of Vellum, then deletes it. The installer downloads apk, Vellum and Vellum's package key, each checked against a
  sha256 it pins, into `/home/root/.vellum`, installs mount-utils, adds Vellum to `/home/root/.bashrc` and starts
  nothing. A new release of vellum-cli changes nothing here until this server pins it. A successful install also
  removes what an earlier Vellum action kept for a take back, as it describes a Vellum that is gone. Nothing
  restarts the tablet or its interface.
- What Vellum has (its world file and each package's version) is kept first, and noted as kept until the action
  ends. The next action that finds it still kept (a power cut, a unit ended at its limit) takes that earlier action
  back first, from what it kept, before it keeps anything new (`back=earlier`).
- An add, a del or an upgrade is taken back when Vellum fails, when the installed version is not the `VERSION` the
  server planned, or when the interface does not keep running for 15 seconds after (`code=7`): the world file and
  every package's version are put back, checked against what was kept, and the interface starts without the mods
  (`ui=restored`, or `ui=down` when it does not settle either). A take back that fails says `back=failed`, and every
  next Vellum action tries it again first and runs nothing else while it fails.
- An interface that ran without the mods before the action (a stock interface, or the first install of xovi's
  extensions) and was not started again is judged alone: it only has to keep running, as what Vellum added loads at
  its next start (dispatcher 73).
- The unit does not reset the interface's start counter while it runs. It counts the starts of the last 10 minutes
  as the larger of two counts: those it notes in `/run/homecloud-link.starts` (its own, systemd's restarts while
  Vellum runs, a recipe's hook's, and the one start the link's other actions make after they reset the counter), and
  the interface unit's "Started" messages in the journal
  ([`journalctl MESSAGE_ID=... UNIT=xochitl.service --since=-600s`](https://www.freedesktop.org/software/systemd/man/latest/journalctl.html)).
  The count is read again before each start. An action is refused while it is 2 or more, and the unit makes no
  start that would be the 4th, so one stays for a crash restart: the interface then stays stopped (`ui=held`) and
  the answer says to start it from the tablet's page later. When the action is over and the interface runs, the unit resets the
  counter once, under the guard, so a later crash finds it as the link's other actions leave it.
- From dispatcher 66 a refusal by that count, and `vellum-state`, also say on stdout
  `homecloud-link starts count=N clear-in=SECONDS`: the seconds until fewer than 2 starts are in the last 10
  minutes, when the second newest start leaves them, by the notes and by the journal (read with
  [`-o short-unix`](https://www.freedesktop.org/software/systemd/man/latest/journalctl.html)), the later of the two.
  It is 0 when an action is let through now.
- Each Vellum run's own unit is stopped when the action's unit ends, at its limit too, before the guard and the lock
  are let go, and no other writing action runs while a Vellum run goes.

Vellum's output comes back as it is, and its last line says the action's exit code, the interface after it and
whether it was taken back.

## Timeline

`GET /ui/api/tablets/<device>/events?before=<time>&limit=50` lists what happened to one of the caller's tablets,
newest first, each event with its kind, a title, its cause in plain words, a mood (`ok`, `warn` or `bad`) and, for a
mod or a software version, what it is about. The server records an event as it does or sees it:

- each action of the link that reaches the tablet, and how it ended: what it did and why, or why it did not work. A
  refusal before the tablet is reached, or while another action holds it, is no event.
- each Vellum install, removal or update of a mod, by name; one held back by the start guard is no event until it
  runs.
- a backup or a restore, once it ends; a restart into the other slot; Link, Unlink and Forget this tablet.
- a read that finds another software version than the last read did.
- a sync by the account the link belongs to (the one that paired the tablet through it): the documents the tablet's
  new root has that the root before did not, counted into one event while the syncs are less than 30 minutes apart.
  A device id is the tablet's own word at pairing, so another account's device of the same id notes nothing.

The account a link belongs to is the one that paired the tablet through it, or the one whose **Connect** or Tailscale
link made it, until it is confirmed; a **Connect** to a linked tablet changes only its address, and the link stays its
account's. For a link kept from before, it is the account its patches were installed for, else the one that pressed
**Add**.

It keeps 90 days, and at most the newest 1000 events, per tablet. `limit` is at most 200, and `before` an RFC 3339
time. A title or a cause keeps at most 300 characters. No address, key or token is written into it. **Unlink**
keeps the timeline, with the unlink in it, as the tablet's record; forgetting the link here takes it away.

## Health check

`POST /ui/api/tablets/<device>/health` makes one pass over one of the caller's tablets with the read **Check link**
makes, and answers what it found wrong. That read changes things on the tablet, as every Check link does: the
masks a killed run left behind are cleared, and the guard's marker in `/run` is removed. Once after a link replaced
another, it also takes the replaced links' key lines out of `authorized_keys`; that step takes the tablet's lock, so
it first finishes a trial or a restore a cut off run left open, as any action under the lock does. On the server it keeps the
link record as Check link does (the version, the pieces, whether the software changed). It answers each problem
with an id, a title, its cause in plain words and the one existing action that fixes it (`fix: { action, label }`, with `args` for
`repair-config`), or `fix: null` where the owner fixes it elsewhere. An empty list means all is well. It never runs
a fix. It looks at:

- the link software, against this server's;
- the patches (changed on the tablet, an update, software they were not tested on), the cloud proxy (changed, an
  update, or the system files a software update took, which **Reconnect** repairs), and the software changed since
  they were set up;
- each client's settings: a token this server refuses, or another address;
- each extra the link installs (triple-tap, rmObsidian, rmPaprika, rm-convert): changed, with an update, or (for
  triple-tap) its system files taken by a software update, which **Update** repairs;
- the interface and the mods: stopped, running without the mods, or a hash table missing or built for other software.

A tablet that does not answer, or needs **Link again**, is one problem.

## What is kept, and where

| On the tablet | What it is |
|---|---|
| `/home/root/.homecloud/link.sh` | The dispatcher |
| `/home/root/.ssh/authorized_keys` | One line: this server's key with `command="/home/root/.homecloud/link.sh rmfakecloud-link-<device>"` and no forwarding or terminal |

| On the server, in the data folder | What it is |
|---|---|
| `tablets/<device>/id_ed25519` | The server's private key for this tablet, readable by the server alone (0600, in a 0700 folder) |
| `tablets/<device>/id_ed25519.pub` | Its public half |
| `tablets/<device>/link.json` | The address, the pinned host key, when it was linked and the tablet's software version |
| `tablets/<device>/backups/` | The tablet's backups, readable by the server alone |
| `tablets/<device>/backups/<time>Z.tar.owner` | Whose the backup is: the account that made or loaded it and the host key of the tablet it came from |
| `tablets/.timeline/<device>.jsonl` | The tablet's timeline (see [Timeline](#timeline)); it stays after **Unlink**, with the unlink in it, and goes when the link is forgotten |
| `tablets/new-<id>/` | A tablet added and not paired yet, with who added it and the pairing code it waits for; it becomes `tablets/<device>/` when the tablet pairs with that code |

The password is never written or logged. The log has one audit line for each action: who, which device, which action
and how it ended, without addresses, keys or passwords.

The dispatcher is the forced command of the server's key, so it reads the command as words and runs none of them.
From dispatcher 46 it refuses, before it takes its lock or runs anything, a word that is not plain (letters, digits
and `._/:+-`, not starting with `-`, at most 256 bytes), an action it does not have, and a count of words its
action does not take. A test runs every action with hostile words and checks that nothing ran and nothing changed.

## Limits

- **Linked at home:** the tablet's address must be on a private network and not a Tailscale address
  (100.64.0.0/10) on port 22. There Tailscale SSH answers instead of Dropbear and does not read `authorized_keys`, so
  the link's limits would not hold. Once linked, **Over Tailscale** reaches it at its Tailscale address too, at home or away (see above). Your own
  SSH to the tablet's Tailscale address, through Tailscale SSH, is not changed by any of this. The web
  ui itself may be opened over Tailscale to link a tablet that is at home.
- **Host key:** the key seen at first contact is pinned. A tablet that answers with another key is refused: unlink
  and link again, after making sure it is the same tablet.
- **Whole files:** a file written through the link is kept only when its sha256 is the one this server sent; one
  that did not arrive whole leaves the file before in place, and the action stops before any restart.
- **Writes:** an action writes only under `/home/root/`, the cloud proxy's install only its files above,
  triple-tap's and rmKeepAwake's installs only their services and the links that enable them, and a restart only the two runtime masks
  in `/run/systemd/system/` while it lasts. Apart from the **Slots** actions above, which change the slot the next
  restart boots and install into the other slot through the tablet's own tools, nothing is written under the paths of
  the bootloader, the partitions, the A/B slots, the update mechanism or the firmware. A plan with
  any other write fails before it starts.
- **Restarts:** nothing restarts the interface on its own; a restart is asked for, and refused while the interface
  fails by itself.
- **Software:** an install that changes the interface does not run on a version it was not tested on (3.29 today).
  **Install anyway**, a trial that puts the files back when the interface does not run with them, is off until its
  put-back is proven on a tablet.
- **Unlink** removes the key from the tablet, and the dispatcher when no other server's key uses it, then forgets the
  link. When the tablet is not reachable the link is forgotten here and the key stays on the tablet until it is
  linked again. **Forget this tablet** sends the tablet nothing, and is refused while it answers.
