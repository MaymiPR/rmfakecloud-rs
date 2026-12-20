# When reMarkable ships a new software version

The server, its tablet patches and the tools it installs are made for one software version: the reMarkable Paper Pro
Move on 3.29. Other models are built for, not tested. [`tablet/firmware.txt`](../../tablet/firmware.txt) lists, for
each supported version, every interface patch this repository ships with its sha256 and the interface files it
changes, the patches other repositories ship for it, and the values of `SUPPORTED` and `SIDEBAR_FROM` in
[`src/link/mod.rs`](../../src/link/mod.rs). A unit test compares them on every change (CI's test job), so a version
is supported only once it is written down there.

This page is what to do when reMarkable publishes a new version.

## What has never been seen after a real update

None of the steps below has run on a tablet after a real reMarkable update. They follow from what each piece does
and from its own documentation:

- the cloud proxy's `repair` (its README lists it as not yet tested);
- the `repair` of rmKeepAwake and of rmTripletap;
- this server's **Software changed to** line and its **Reconnect**, and the hash table's **Rebuild**;
- the **reMarkable OS** tab's slot controls (install into the other slot, switch, **Reboot**), which have not run on
  a real tablet at all, so the way back in step 6 is itself untried;
- a `.qmd` patch of 3.29 loaded on a later version, which may load, load in part, or keep the interface from
  starting;
- a server moved back to an older image while the tablet has a newer dispatcher.

The first real update is therefore a test of all of it: do it on a tablet you can afford to set up again, with the
way back below ready.

## 1. Hold the update

On every tablet, **Tablet**, **Software**, **Install updates by itself**: **Turn off**
([tablet-link.md](tablet-link.md), the Software actions). The tablet then installs nothing until you choose. The
tablet's own switch in its settings does the same. While it stays off, the tablet runs the tested version, and
nothing on the server needs to change.

A point release of a supported version (3.29.2 after 3.29.1) still matches `SUPPORTED` (`3.29.`): the server offers
its actions there at once. Hold it and test it like a new version all the same.

## 2. Install it into the other slot, keeping the way back

On a Paper Pro, the **reMarkable OS** tab installs a version into the slot that is not running and keeps the running
one as it is ([tablet-link.md](tablet-link.md#slots)). Install the new version there, check the slot, and press
**Reboot**. The slot you came from keeps the tested version.

## 3. Read what the update took

Press **Check link**. On a new version expect:

- **Software changed to** the new version, with **Reconnect**;
- **Hashtable** says **Rebuild**: the patches find nothing until the table is built for this version;
- the cloud proxy (rmfakecloud-proxy-rs) `status` says `repair=needed`, and the tablet does not reach the server
  until `repair` runs ([its README](https://github.com/MaymiPR/rmfakecloud-proxy-rs#readme));
- rmKeepAwake and rmTripletap say `repair=needed` in their status lines.

Write down what each says before anything is repaired: when a tablet behaves differently from this page, the
difference is the finding.

## 4. Rebuild, in this order

| Order | Repository | What |
|---|---|---|
| 1 | [rmfakecloud-proxy-rs](https://github.com/MaymiPR/rmfakecloud-proxy-rs) | Its `repair` on the tablet, so the tablet syncs again. A change for the new version is a release of the proxy, then its pin here |
| 2 | [rmKeepAwake](https://github.com/MaymiPR/rmKeepAwake), [rmTripletap](https://github.com/MaymiPR/rmTripletap) | Their `repair`; a new release where their system-file code needs a change for the new mount layout |
| 3 | rmfakecloud-rs | The interface patches for the new version beside the old ones (`tablet/*-<version>.qmd`), their section in `tablet/firmware.txt`, the version in `SUPPORTED`, and `SIDEBAR_FROM` when it moves. Today the server serves one set of patches: shipping two versions' patches at once is a change to `src/tablet.rs` and `src/link/` first |
| 4 | [rmObsidian](https://github.com/MaymiPR/rmObsidian), [rmPaprika](https://github.com/MaymiPR/rmPaprika), [rmKeepAwake](https://github.com/MaymiPR/rmKeepAwake) | Their own `-<version>.qmd` and a release; then the pins of their files in this repository move to it |
| 5 | Vellum packages | **Check software** on the Tools tab says, for each installed package, whether a version works on the new software |

A change to `tablet/link.sh` raises its dispatcher number ([CONTRIBUTING.md](../../CONTRIBUTING.md#changing-the-code)).

## 5. Test on the tablet

On the new version, each once, and write the result in the pull request that adds the version:

- the tablet syncs both ways, and a document made on the web ui reaches it;
- **Install patches** and **Pair** on a tablet added with **Add a tablet**: the entries appear, and the interface
  starts;
- **Archive to server**, **Convert**, the rmObsidian and rmPaprika entries, and the keep-awake switch;
- a restart of the interface, and a restart of the tablet: everything is still there;

## 6. The way back

When the new version fails, on the **reMarkable OS** tab switch to the slot that holds the tested version and press
**Reboot** ([tablet-link.md](tablet-link.md#slots)). **Restarted into slot A** (or B) then shows one **Reconnect**,
which sets up the patches, the mods and the cloud proxy again there. Keep **Install updates by itself** off until the
version is supported. Move the tablet back rather than the server: an older server image with a newer dispatcher
on the tablet has not been tried.
