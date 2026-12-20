#!/bin/sh
# The tablet link's dispatcher, on the reMarkable: /home/root/.homecloud/link.sh. The server's key for this tablet is
# in /home/root/.ssh/authorized_keys with this as its forced command, so that key runs nothing but the actions named
# here, whatever command the server sends:
#
#   no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-pty,command="/home/root/.homecloud/link.sh TAG" KEY TAG
#
# TAG names the server's key (rmfakecloud-link-<id>); the action is the command the server sent
# ($SSH_ORIGINAL_COMMAND). Only its updates and os- actions change the system slots or the updates switch, each on
# the owner's own confirmed press and through the tablet's own tools (its updater, mmc); nothing else here touches
# the bootloader, the partitions, the slots, the update mechanism or the firmware.

tag=$1
# the key's tag first, before anything else runs or is cleared; --vellum-unit is this script run by systemd as the
# unit that carries a Vellum action (below), which the forced command, whose first word is always the tag, never runs
worker=
case $tag in
    rmfakecloud-link-*) ;;
    --vellum-unit) worker=1 ;;
    *) echo "homecloud-link: no key tag" >&2; exit 2 ;;
esac
keys=/home/root/.ssh/authorized_keys
xovi=/home/root/xovi/exthome/qt-resource-rebuilder
pair=/home/root/.config/homecloud/pair-code
proxy=/home/root/rmfakecloud/install.sh
restore=/home/root/.vellum/bin/mount-restore
mods=/home/root/xovi/start
conf=/home/root/.config/remarkable/xochitl.conf
tripletap=/home/root/xovi-tripletap
# the Rust tools that take the place of the two above (rmfakecloud-proxy-rs, xovi-tripletap-rs): each is one program
# that is its own installer, with a status line for scripts (docs/INTERFACE.md in each repository). The proxy's
# proxy.yml is its own (the Go installer never writes one); the shell triple-tap has no file named xovi-tripletap.
proxy_rs=/home/root/rmfakecloud/rmfakecloud-proxy
proxy_yml=/home/root/rmfakecloud/proxy.yml
tripletap_rs=/home/root/xovi-tripletap/xovi-tripletap
appload=/home/root/xovi/exthome/appload
# rmKeepAwake, the optional mod that keeps the tablet awake: its program, which is its own installer, and the program
# the server sends for an install, kept apart until its own install has run (docs/INTERFACE.md in its repository)
keepawake_bin=/home/root/rmkeepawake/rmkeepawake
keepawake_new=/home/root/.homecloud/rmkeepawake.new
# Vellum, the package manager: its program and its apk database
vellum=/home/root/.vellum
# a Vellum action runs whole in its own transient unit, this script in it: Vellum's runs, the check, the take back
# and the last start of the interface, under the guard and the tablet's lock, which the unit holds, so a dropped link
# stops none of it and no other action runs meanwhile. Its output and exit code are kept for vellum-log, and what
# Vellum had before an action is kept for taking it back. Each run of Vellum has a unit of its own, with a time and a
# memory limit: one that hangs or grows past them is ended and the action taken back. The whole unit has a time
# limit too.
vunit=homecloud-vellum
# the unit's files live in a folder of the link's own: Vellum's own uninstall deletes Vellum's folder whole, and with it
# what the link keeps of the run that uninstalls (up to dispatcher 77 they lived in Vellum's folder, and move once)
vstate=/home/root/.homecloud/vellum
vlog=$vstate/homecloud-vellum.log
vcode=$vstate/homecloud-vellum.code
vstep=$vstate/homecloud-vellum.step
snap=$vstate/homecloud-before
# Vellum's own installer (vellum-cli's bootstrap.sh), received from the server and run once, when Vellum is not there:
# only the release this link pins, the one whose sha256 vellum-cli's README gives
vboot=$vstate/vellum-bootstrap.sh
vboot_sum=ae062f89dad4e3d5e6e44c1314293d966013a0d75a875e689503a5d005a61b53
# Tailscale as a piece of the link's own (from dispatcher 79): Tailscale's official static programs, from its pinned
# archives (stable 1.104.5, aarch64 and armv7), in a folder of the link's, run as a unit of their own on the state
# folder Vellum's Tailscale used; xovi's start runs the hook that starts it at each boot, so nothing is written
# outside /home/root
ts=/home/root/.homecloud/tailscale
tshook=/home/root/xovi/scripts/post-start/homecloud-tailscale.sh
tsstate=/home/root/.local/var/lib/tailscale
ts_sum_arm64=e900b0e6e25023a1e504b2c237ce2a32ea0535e006f8c1a1097a490886493b6c
ts_sum_arm=39e2bdf0042f38bf49beec357375c11c711f9c60f8e7242f385b5616c63dcd6e
# how long a new daemon has to come up (seconds), and how long it has to hold, with the same process and no restart
ts_wait=60
ts_settle=5
# the unit that starts it at each boot by itself, whether or not xovi starts: its file in /etc/systemd/system, the one
# file of it outside /home/root. An OS update takes it away with the system partition; until it is written again the
# hook starts the daemon at xovi's start
tsunit=homecloud-tailscaled.service
# where the Paper Pro keeps /etc's overlay: its upper folder and its work folder
tswork=/var/volatile
vtime=600
vmem=256M
vtotal=7200
# the starts of the interface since the link last reset its start counter, one time in seconds a line: the
# interface's unit allows 4 starts in 10 minutes
starts=/run/homecloud-link.starts
# the journal's starts of the interface counted over this boot only ("-b"), or over the last 10 minutes whatever boot
boot_only=
# the units the interface's OnFailure= starts, which reboot the tablet, and the service emergency.target requires: a
# runtime mask does not reach a unit whose own file is in /etc/systemd/system, as emergency.target's is on the Paper
# Pro, so that target is held off by masking what it requires
onfailure="remarkable-fail.service emergency.target rm-emergency.service"
# where a unit's own file outranks a runtime mask
etc_units=/etc/systemd/system
# the run of the dispatcher that holds them masked, by its process id
owner=/run/homecloud-link.guard
# the dispatcher's own version: the server asks a tablet with an older one to be linked again
dispatcher=83
# an install tried on software it was not tested on: the files it replaces, kept until it is known to work
trial=/home/root/.homecloud/trial
# the link's agent (rmLink, from dispatcher 83): one static program that does the actions this script hands it, run
# only while its sha256 is the one written beside it at its install; the one before its last install is kept for
# agent-back. This script keeps what repairs the link: status, the agent's own install, Restore, the trial, and the
# clean-up of a run that was cut off.
agent=/home/root/.homecloud/agent/rmlink
# the run that stopped the interface and has not started it again (pid, boot id, start time): a run killed with no
# trap leaves it, and the next action that takes the lock starts the interface
stopmark=/run/homecloud-link.stopped

# the room left on the file system of a path, in KiB: the POSIX form, which BusyBox does not wrap, read from the
# right of the last line, so a device name on a line of its own still gives the number; empty when df cannot say
free_kb() { df -kP "$1" 2>/dev/null | awk 'NR > 1 && NF >= 4 && $(NF - 2) ~ /^[0-9]+$/ { f = $(NF - 2) } END { print f }'; }
# a size word: digits only and at most 12 of them (under a terabyte), so arithmetic on it cannot overflow
size_word() {
    case $1 in "" | *[!0-9]*) return 1 ;; esac
    [ ${#1} -le 12 ]
}

# the interface's service allows 4 starts in 10 minutes and then reboots the tablet; its start rate counter is
# reset before each start the link causes, so the link's own starts never reach that limit, and that one start is
# noted. A Vellum unit does not reset it while it runs: it counts the starts of the last 10 minutes (its own notes and
# the journal's), read again before each start, makes none that would be the 4th (one stays for a crash restart),
# and resets the counter once, at its end, when the interface runs.
reset() {
    [ -n "$worker" ] && return 0
    systemctl reset-failed xochitl.service 2>/dev/null || true
    date +%s >"$starts" 2>/dev/null || true
}
# the starts in the last 10 minutes: the more of those noted here and of those the journal has (systemd's "Started"
# message for the interface's unit, every start it made, a restart after a crash and the boot's own included)
# the tablet's own battery and whether it charges, as "PERCENT 1" or "PERCENT 0": the supply of type Battery that is
# not a device's (scope=Device; the pen's markers are of type Wireless), charging while a Mains or USB supply is
# online or the battery says Charging or Full; nothing when no such battery says its level
power() {
    pct='' on=0
    # the dispatcher runs with globbing off: it is on for this one read
    set +f
    for s in /sys/class/power_supply/*; do
        case $(cat "$s/type" 2>/dev/null) in
            Battery)
                [ "$(cat "$s/scope" 2>/dev/null)" = Device ] && continue
                [ -n "$pct" ] && continue
                pct=$(tr -dc 0-9 < "$s/capacity" 2>/dev/null)
                case $(cat "$s/status" 2>/dev/null) in Charging | Full) on=1 ;; esac
                ;;
            Mains | USB | USB_*) [ "$(cat "$s/online" 2>/dev/null)" = 1 ] && on=1 ;;
        esac
    done
    set -f
    [ -n "$pct" ] && echo "$pct $on"
}
# what a write that must not lose power midway (an OS install, a restart into another slot) needs: 50% on battery,
# or 20% while charging; refused when the level is not read
enough_power() {
    p=$(power)
    [ -n "$p" ] || { echo "homecloud-link: the battery level could not be read, so this waits: plug in the charger and try again" >&2; exit 4; }
    pct=${p% *}
    if [ "${p#* }" = 1 ]; then
        [ "$pct" -ge 20 ] || { echo "homecloud-link: Battery at $pct% while charging. Wait until 20%." >&2; exit 4; }
    else
        [ "$pct" -ge 50 ] || { echo "homecloud-link: Battery at $pct%. Plug in the charger, or wait until 50%." >&2; exit 4; }
    fi
}
recent() {
    a=$(awk -v t=$(($(date +%s) - 600)) '$1 > t' "$starts" 2>/dev/null | wc -l)
    # shellcheck disable=SC2086 # $boot_only is empty, or the one word -b
    b=$(journalctl -q -o cat $boot_only MESSAGE_ID=39f53479d3a045ac8e11786248231fbf UNIT=xochitl.service --since=-600s 2>/dev/null | wc -l)
    if [ "$a" -gt "$b" ]; then echo "$a"; else echo "$b"; fi
}
noted() { date +%s >>"$starts"; }
# the seconds until fewer than 2 starts are in the last 10 minutes, by the notes and by the journal, the later of the
# two (0 when there are fewer already): the second newest start leaves the window then
clear_in() {
    now=$(date +%s)
    second() { sort -n | awk -v now="$now" '{ p = q; q = $1; n++ } END { s = n >= 2 ? p + 600 - now : 0; if (s < 0) s = 0; print s }'; }
    a=$(awk -v t=$((now - 600)) '$1 > t { print int($1) }' "$starts" 2>/dev/null | second)
    # shellcheck disable=SC2086 # $boot_only is empty, or the one word -b
    b=$(journalctl -q -o short-unix $boot_only MESSAGE_ID=39f53479d3a045ac8e11786248231fbf UNIT=xochitl.service --since=-600s 2>/dev/null |
        awk '{ print int($1) }' | second)
    if [ "${a:-0}" -gt "${b:-0}" ]; then echo "${a:-0}"; else echo "${b:-0}"; fi
}
# the starts line: how many starts the last 10 minutes hold, and in how many seconds a Vellum action is let through
starts_line() {
    n=$(recent)
    c=0
    [ "$n" -lt 2 ] || c=$(clear_in)
    [ "$n" -lt 2 ] || [ "$c" -ge 1 ] || c=1
    echo "homecloud-link starts count=$n clear-in=$c"
}
# whether one more start stays within 3 in 10 minutes: of the 4 the unit allows, one is kept for a crash restart
room() { [ "$(recent)" -lt 3 ]; }
# an interface that fails by itself right now (its unit failed, or systemd restarted it after a crash since it was
# last started) is left alone, and its counter too: the link starts nothing
steady() {
    if systemctl is-failed --quiet xochitl.service 2>/dev/null; then failing; fi
    n=$(systemctl show -p NRestarts --value xochitl.service 2>/dev/null)
    [ "${n:-0}" = 0 ] || failing
}
failing() { echo "homecloud-link: the interface is failing by itself" >&2; exit 3; }
# the input, at most $2 bytes, into $1.homecloud, then moved over $1 only when its sha256 is $3: an input that did
# not arrive whole leaves the old file in place. BusyBox's head has no -c, so dd reads it, in whole blocks.
receive() {
    rm -f "$1.homecloud"
    dd bs=65536 count=$(($2 / 65536)) iflag=fullblock of="$1.homecloud" 2>/dev/null
    got=$(sha256sum "$1.homecloud" 2>/dev/null | cut -d' ' -f1)
    if [ ! -s "$1.homecloud" ] || [ "$got" != "$3" ]; then
        rm -f "$1.homecloud"
        echo "homecloud-link: $1 did not arrive whole; the old file stays" >&2
        exit 4
    fi
}
# Tailscale as the system read says it (from dispatcher 79): up while its daemon answers as running, which it does
# only when signed in; down where a tailscale program is there but not up; none without one
ts_up() {
    cli=$ts/bin/tailscale
    [ -x "$cli" ] || cli=$(command -v tailscale 2>/dev/null)
    [ -n "$cli" ] || { [ -x /home/root/.vellum/bin/tailscale ] && cli=/home/root/.vellum/bin/tailscale; }
    if [ -z "$cli" ]; then echo none; return; fi
    if timeout 10 "$cli" status --json 2>/dev/null | grep -q '"BackendState"[[:space:]]*:[[:space:]]*"Running"'; then echo up; else echo down; fi
}
# the Vellum unit's files, moved once from Vellum's own folder, where dispatchers up to 77 kept them
vmoved() {
    for f in homecloud-vellum.log homecloud-vellum.code homecloud-before.state homecloud-before.world homecloud-before.installed; do
        [ -e "$vellum/state/$f" ] && [ ! -e "$vstate/$f" ] && mkdir -p "$vstate" && mv -f "$vellum/state/$f" "$vstate/$f"
    done
    return 0
}
# the interface sometimes crashes on its way out, and its unit's OnFailure= then starts the units that reboot the
# tablet; a drop-in cannot empty OnFailure=, so while the link stops and starts the interface those units are masked
# in memory (/run, which no umount of /etc reaches, and which a reboot empties), and unmasked again on every way out
# of the dispatcher, so the tablet's protection is back once the interface runs
# this run, as its pid, the boot and its start time, so a pid used again by another process is not taken for it
boot=$(cat "/proc/sys/kernel/random/boot_id" 2>/dev/null)
# the name of a new copy of xochitl.conf in folder $1: the time, then a counter above every copy of that second, so
# the names sort in the order the copies were made (a process id would not: one second can hold two copies, and a
# counter that only skips names in use would start again at 1 once the oldest copies are removed)
copy_name() {
    t=$(date -u +%Y%m%dT%H%M%SZ)
    c=0
    set +f
    for f in "$1/xochitl.conf.$t."*; do
        n=${f##*.}
        case $n in '' | *[!0-9]*) continue ;; esac
        n=$(echo "$n" | sed 's/^0*//')
        [ "${n:-0}" -gt "$c" ] && c=${n:-0}
    done
    set -f
    echo "$1/xochitl.conf.$t.$(printf %06d $((c + 1)))"
}
# the five newest copies of xochitl.conf in folder $1 are kept: their names sort by the time they were made
prune_copies() {
    set +f
    n=0
    for old in "$1"/xochitl.conf.*; do [ -f "$old" ] && n=$((n + 1)); done
    for old in "$1"/xochitl.conf.*; do
        if [ "$n" -gt 5 ] && [ -f "$old" ]; then rm -f "$old"; n=$((n - 1)); fi
    done
    set -f
}
me() { echo "$$ $boot $(sed 's/.*) //' /proc/$$/stat 2>/dev/null | cut -d' ' -f20)"; }
# whether the run noted in the file $1 still goes: the same pid, in this boot, started at the same time
alive() {
    # the file holds three words (pid, boot id, start time) that are split on purpose into $1 to $3
    # shellcheck disable=SC2046
    set -- $(cat "$1" 2>/dev/null)
    [ -n "${1:-}" ] && [ "${2:-}" = "$boot" ] && [ -n "${3:-}" ] && [ "$(sed 's/.*) //' /proc/"$1"/stat 2>/dev/null | cut -d' ' -f20)" = "$3" ]
}
# every way out of a run: an interface this run stopped and did not start again is started (its start counter reset
# first), then the masks are lifted and the lock let go. A signal, a dropped link (PIPE) included, ends the run
# through it; it writes nothing to the output, which may be gone.
finish() {
    # an agent at work is ended first, and what it held let go
    end_agent
    if [ -n "${stopped:-}" ]; then
        # a swap this run left open (it was cut off) is finished first, so the interface never starts on a
        # document half swapped
        [ -n "${locked:-}" ] && [ -f "$journal" ] && resume_swap
        stopped=
        reset
        if [ -z "$worker" ] || room; then
            [ -n "$worker" ] && noted
            if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service >/dev/null 2>&1; fi
        fi
    fi
    [ "$(cat "$stopmark" 2>/dev/null)" = "$(me)" ] && rm -f "$stopmark"
    # a Vellum unit ended at its own limit stops Vellum's run first: nothing writes once the lock is let go
    [ -n "$worker" ] && systemctl stop "$vunit-run.service" >/dev/null 2>&1 && rm -f "$vstep.running"
    unguard
    [ -n "${upload_part:-}" ] && rm -f "$upload_part"
    # the lock only while it is this run's: a Vellum unit takes it over from the run that started it
    [ -n "${locked:-}" ] && [ "$(cat "$lock" 2>/dev/null)" = "$(me)" ] && rm -f "$lock"
    locked=
}
trap finish EXIT
trap 'exit 1' HUP INT TERM PIPE
# the interface stopped by this run, and started again
stop_ui() {
    stopped=1
    me >"$stopmark" 2>/dev/null
    systemctl stop xochitl.service 2>/dev/null
}
started_ui() {
    stopped=
    rm -f "$stopmark"
}
# the agent, whole: its sha256 is the one written beside it at its install
agent_ok() {
    [ -x "$agent" ] && [ -f "$agent.sha256" ] && [ "$(sha256sum "$agent" 2>/dev/null | cut -d' ' -f1)" = "$(cat "$agent.sha256")" ]
}
# the agent as the server reads it: ok and its sha256, missing, or broken
agent_state() {
    if agent_ok; then echo "ok $(cat "$agent.sha256")"; elif [ -e "$agent" ]; then echo broken; else echo missing; fi
}
# an action the agent does: handed to it whole, as this run's child, only while it is whole (exit 6 otherwise). This
# run waits for it; a signal or a dropped link ends this run, and its finish ends the agent first. The agent ends by
# itself when this run is killed with no trap (its parent's death sends it TERM).
hand_off() {
    agent_ok || { echo "homecloud-link: the link's agent is missing or broken; Link again" >&2; exit 6; }
    # the input stays the agent's: a command started in the background reads nothing otherwise
    "$agent" "$@" <&0 &
    child=$!
    child_id="$child $boot $(sed 's/.*) //' /proc/"$child"/stat 2>/dev/null | cut -d' ' -f20)"
    wait "$child"
    code=$?
    child=
    after_agent
    exit "$code"
}
# the agent of a run that ends while it works: TERM, up to 10 seconds to stop, then KILL, and waited for, before
# anything it held is let go
end_agent() {
    [ -n "${child:-}" ] || return 0
    kill -TERM "$child" 2>/dev/null
    i=0
    while [ $i -lt 10 ] && [ -e /proc/"$child" ] && [ "$(sed 's/.*) //' /proc/"$child"/stat 2>/dev/null | cut -d' ' -f1)" != Z ]; do
        sleep 1
        i=$((i + 1))
    done
    kill -KILL "$child" 2>/dev/null
    wait "$child" 2>/dev/null
    child=
    after_agent
}
# what the agent held and did not let go, now that it is gone: the masks, an interface it stopped (started, its start
# counter reset first), the lock; each only while it names the agent
after_agent() {
    if [ "$(cat "$owner" 2>/dev/null)" = "$child_id" ]; then
        # $onfailure is a fixed list of unit names set in this script, split on purpose into one word each
        # shellcheck disable=SC2086
        systemctl unmask --runtime $onfailure >/dev/null 2>&1
        rm -f "$owner"
    fi
    if [ "$(cat "$stopmark" 2>/dev/null)" = "$child_id" ]; then
        rm -f "$stopmark"
        reset
        if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service >/dev/null 2>&1; fi
    fi
    [ "$(cat "$lock" 2>/dev/null)" = "$child_id" ] && rm -f "$lock"
    child_id=
}
# one action that writes or stops the interface at a time on the tablet, whichever server sent it: a second one
# exits 5; a lock whose run is gone (killed, or before a reboot) is taken over by renaming a fresh lock onto it, in
# one step, and read back: of two runs that take it over at once, the one whose lock is not there gives way
lock=/run/homecloud-link.lock
take_lock() {
    # a run of Vellum still going holds every other write back too: one is noted while it runs, and a note left by a
    # unit that was killed is checked with systemd
    if [ -f "$vstep.running" ] && systemctl is-active --quiet "$vunit-run.service" 2>/dev/null; then
        echo "homecloud-link: another action runs on the tablet" >&2
        exit 5
    fi
    if ! (set -C && me >"$lock") 2>/dev/null; then
        if alive "$lock"; then
            echo "homecloud-link: another action runs on the tablet" >&2
            exit 5
        fi
        mine=$(me)
        if ! { echo "$mine" >"$lock.$$" && mv -f "$lock.$$" "$lock"; } || [ "$(cat "$lock" 2>/dev/null)" != "$mine" ]; then
            rm -f "$lock.$$"
            echo "homecloud-link: another action runs on the tablet" >&2
            exit 5
        fi
    fi
    locked=1
}
# the Vellum unit takes the lock over from the run that started it ($1 says it), which waits for the unit; a lock
# another run holds is left alone. Once the unit has it, a dropped link that ends that run leaves it to the unit.
take_over() {
    if [ "$(cat "$lock" 2>/dev/null)" != "$1" ] && alive "$lock"; then
        echo "homecloud-link: another action runs on the tablet" >&2
        exit 5
    fi
    mine=$(me)
    if ! { echo "$mine" >"$lock.$$" && mv -f "$lock.$$" "$lock"; } || [ "$(cat "$lock" 2>/dev/null)" != "$mine" ]; then
        rm -f "$lock.$$"
        echo "homecloud-link: another action runs on the tablet" >&2
        exit 5
    fi
    locked=1
}
# whether the masks hold: a unit of the list whose own file is in /etc/systemd/system (not a link to /dev/null, which
# masks it for good) is held off only when it requires
# at least one unit, and every unit it requires is in the list too and has no file there
held() {
    for u in $onfailure; do
        [ -e "$etc_units/$u" ] || continue
        # masked there for good: it cannot start either
        [ "$(readlink "$etc_units/$u" 2>/dev/null)" = /dev/null ] && continue
        req=$(sed -n 's/^[[:space:]]*Requires=//p' "$etc_units/$u" | tr ' ' '\n' | grep -v '^$')
        [ -n "$req" ] || return 1
        for r in $req; do
            case " $onfailure " in *" $r "*) ;; *) return 1 ;; esac
            [ ! -e "$etc_units/$r" ] || return 1
        done
    done
    return 0
}
guard() {
    [ -n "${guarded:-}" ] && return
    # the owner first: a run killed before it masks leaves an owner only, which the next run clears harmlessly
    me >"$owner"
    # $onfailure is a fixed list of unit names set in this script, split on purpose into one word each
    # shellcheck disable=SC2086
    if ! held || ! systemctl mask --runtime $onfailure >/dev/null 2>&1; then
        rm -f "$owner"
        echo "homecloud-link: the tablet's reboot on a crash could not be held off, so nothing restarts" >&2
        exit 1
    fi
    guarded=1
}
unguard() {
    if [ -n "${guarded:-}" ]; then
        # $onfailure is a fixed list of unit names set in this script, split on purpose into one word each
        # shellcheck disable=SC2086
        systemctl unmask --runtime $onfailure >/dev/null 2>&1
        rm -f "$owner"
        guarded=
    fi
}
# masks a run left behind when it was killed where no trap runs (SIGKILL, its session torn down): that run is gone,
# so they are unmasked before anything else, and the tablet's protection is back; a run still going keeps them
left=none
if [ -f "$owner" ]; then
    if alive "$owner"; then
        left=held
    else
        # $onfailure is a fixed list of unit names set in this script, split on purpose into one word each
        # shellcheck disable=SC2086
        systemctl unmask --runtime $onfailure >/dev/null 2>&1
        rm -f "$owner"
        # noted for the guard action, which says it once, whichever call cleared them
        : >"$owner.cleared"
    fi
fi
# what a start says after the mods: " crashed" when the interface crashed on its way out and was started again
crashed=
# while a trial is open, the file at $1 as it is now is kept (or noted as absent) before it is first replaced
keep_old() {
    [ -f "$trial/open" ] || return 0
    awk -v p="$1" '$2 == p { found = 1 } END { exit !found }' "$trial/list" && return 0
    if [ -f "$1" ]; then
        n=$(wc -l < "$trial/list")
        cp -p "$1" "$trial/$n" || { echo "homecloud-link: $1 could not be kept for putting back, so it was not replaced" >&2; exit 4; }
        echo "$n $1" >> "$trial/list"
    else
        echo "- $1" >> "$trial/list"
    fi
}
# the kept files back where they were, and the new ones that had none removed
putback() {
    while read -r n path; do
        if [ "$n" = - ]; then rm -f "$path"; else cp -p "$trial/$n" "$path"; fi
    done < "$trial/list"
}
# the interface runs, with the mods where xovi is there, and keeps running for 15 seconds without a restart; with
# "ui", the mods are left out of it: a change of settings is judged by the interface alone
settle_for=15
settle() {
    [ "${1:-}" = ui ] || [ "$(loaded)" != no ] || return 1
    n0=$(systemctl show -p NRestarts --value xochitl.service 2>/dev/null)
    i=0
    while [ $i -lt "$settle_for" ]; do
        sleep 1
        systemctl is-active --quiet xochitl.service || return 1
        [ "$(systemctl show -p NRestarts --value xochitl.service 2>/dev/null)" = "$n0" ] || return 1
        i=$((i + 1))
    done
}
# documents swapped in from a folder, one document at a time: a document is its uuid's entries (uuid.metadata,
# uuid.content, uuid/, uuid.thumbnails/, ...). For each, every entry the tablet has now is moved aside into a folder
# of .homecloud/replaced/ first, then every entry of the folder moved in; when a move aside fails, the ones moved
# aside go back and that document is skipped. A journal notes each step before it is taken, so a swap cut off (a
# battery gone flat) is finished by the next put back before anything is deleted. The interface is stopped.
docs=/home/root/.local/share/remarkable/xochitl
journal=/home/root/.homecloud/swap.journal
swapped=0
swap() {
    if [ ! -f "$journal" ]; then
        printf 'src %s\ndest %s\n' "$1" "$2" >"$journal"
        sync
    fi
    set +f
    for e in "$1"/* "$1"/.[!.]*; do
        [ -e "$e" ] || [ -L "$e" ] || continue
        n=${e##*/}
        k=${n%%.*}
        echo "${k:-$n}"
    done | sort -u >"$journal.keys"
    set -f
    swapped=0
    while IFS= read -r k; do
        mark=$(awk -v k="$k" 'substr($0, index($0, " ") + 1) == k { m = $1 } END { print m }' "$journal")
        case $mark in done | skip) continue ;; esac
        if [ "$mark" != in ]; then
            if [ -z "$mark" ]; then
                echo "aside $k" >>"$journal"
                sync
            fi
            ok=1
            set +f
            for e in "$docs/$k" "$docs/$k".*; do
                [ -e "$e" ] || [ -L "$e" ] || continue
                mv -f "$e" "$2/" || { ok=; break; }
            done
            if [ -z "$ok" ]; then
                for e in "$2/$k" "$2/$k".*; do
                    [ -e "$e" ] || [ -L "$e" ] || continue
                    mv -f "$e" "$docs/"
                done
                set -f
                echo "skip $k" >>"$journal"
                swapped=1
                continue
            fi
            set -f
            echo "in $k" >>"$journal"
            sync
        fi
        set +f
        for e in "$1/$k" "$1/$k".*; do
            [ -e "$e" ] || [ -L "$e" ] || continue
            n=${e##*/}
            # never into a folder of that name: it would nest
            if [ -e "$docs/$n" ] || [ -L "$docs/$n" ]; then swapped=1; continue; fi
            mv -f "$e" "$docs/$n" || swapped=1
        done
        set -f
        echo "done $k" >>"$journal"
    done <"$journal.keys"
    sync
    rm -f "$journal" "$journal.keys"
    sync
}
# a swap a lost run left: finished as it was meant to go, the interface stopped for it and started again
# a swap a run left open, finished: the rest of its documents swapped, and its folders tidied; the interface is
# stopped, under the guard. Returns 1 when there was none.
resume_swap() {
    [ -f "$journal" ] || return 1
    src=$(sed -n 's/^src //p' "$journal" | head -n 1)
    dest=$(sed -n 's/^dest //p' "$journal" | head -n 1)
    case $src in /home/root/.homecloud/restore/staged/* | /home/root/.homecloud/replaced/*) ;; *) src= ;; esac
    case $dest in /home/root/.homecloud/replaced/*) ;; *) dest= ;; esac
    if [ -z "$src" ] || [ -z "$dest" ] || [ ! -d "$src" ]; then
        rm -f "$journal" "$journal.keys"
        return 1
    fi
    mkdir -p "$dest"
    swap "$src" "$dest"
    case $src in /home/root/.homecloud/restore/*) rm -rf /home/root/.homecloud/restore ;; *) rmdir "$src" 2>/dev/null ;; esac
    rmdir "$dest" 2>/dev/null
    sync
}
# the same, from a run of its own: the interface stopped under the guard for it, and started again after
finish_swap() {
    [ -f "$journal" ] || return 0
    guard
    stop_ui
    reset
    resume_swap
    if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
    started_ui
}
# a folder for what a swap replaces, by the time and this run; replaced folders older than 30 days go
replaced_folder() {
    mkdir -p /home/root/.homecloud/replaced && chmod 700 /home/root/.homecloud/replaced || return 1
    find /home/root/.homecloud/replaced -mindepth 1 -maxdepth 1 -type d -mtime +30 2>/dev/null | while IFS= read -r old; do
        rm -rf "$old"
    done
    replaced=/home/root/.homecloud/replaced/$(date -u +%Y%m%dT%H%M%SZ).$$
    mkdir "$replaced"
}
# whether a Rust tool is on the tablet, by its own files
rs_proxy() { [ -x "$proxy_rs" ] && [ -f "$proxy_yml" ]; }
rs_tripletap() { [ -x "$tripletap_rs" ]; }
# a Rust tool's version, from its status line (which only reads), with "+repair" when the line says repair=needed;
# "unknown" when it says no version, none when the tool is not there. $1 is the program, $2 its name.
rs_said() {
    if command -v timeout >/dev/null 2>&1; then
        line=$(timeout 10 "$1" status </dev/null 2>/dev/null | grep "^$2 status " | tail -n 1)
    else
        line=$("$1" status </dev/null 2>/dev/null | grep "^$2 status " | tail -n 1)
    fi
    v=$(printf '%s\n' "$line" | sed -n 's/.* version=\([0-9A-Za-z.-]*\).*/\1/p')
    case " $line " in *" repair=needed "*) v="${v:-unknown}+repair" ;; esac
    echo "${v:-unknown}"
}
# whether $1 is a build of the Rust tool $2 this link pins, by its sha256: only such a file is run
pinned_rs() {
    [ -x "$1" ] || return 1
    case "$2 $(sha256sum "$1" | cut -d' ' -f1)" in
        "rmfakecloud-proxy c42b200473986b5c7fe433130522032a6b8cc8d6181d4f9e64e24347e0801845" | \
            "rmfakecloud-proxy 322befa0212a3c5ac508df4e4c1df49a6ceab051c79749fda52219c907e26618") return 0 ;;
    esac
    return 1
}
# an address the cloud proxy passes everything on to: http(s), plain characters, and not one it answers for itself
upstream() {
    case $1 in
        http://?* | https://?*) ;;
        *) echo "homecloud-link: not an address" >&2; exit 2 ;;
    esac
    case $1 in
        *[!A-Za-z0-9.:/_-]*) echo "homecloud-link: not an address" >&2; exit 2 ;;
    esac
    host=${1#*://}
    host=${host%%[:/]*}
    case $host in
        localhost | *.localhost | 127.* | appspot.com | *.appspot.com | remarkable.com | *.remarkable.com | \
            remarkable.engineering | *.remarkable.engineering)
            echo "homecloud-link: the proxy answers for $host itself" >&2; exit 2 ;;
    esac
}
# refuses an action of the Go proxy or the shell triple-tap where the Rust tool is: neither replaces it
not_over_rs() {
    case $1 in
        proxy) if rs_proxy; then echo "homecloud-link: rmfakecloud-proxy-rs is on the tablet: the Go proxy does not replace it" >&2; exit 5; fi ;;
        tripletap) if rs_tripletap; then echo "homecloud-link: xovi-tripletap-rs is on the tablet: the shell triple-tap does not replace it" >&2; exit 5; fi ;;
    esac
}
# whether the tablet has xovi, whose start loads the mods
xovi() { [ -x "$mods" ]; }
# starts the interface again: stopped first, under the guard; a crash on its way out leaves the unit failed, which
# reset-failed clears; then started through xovi's start, which loads the mods, or else plainly
start_ui() {
    guard
    stop_ui
    if systemctl is-failed --quiet xochitl.service 2>/dev/null; then crashed=" crashed"; fi
    reset
    if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
    started_ui
}
# whether the running interface has loaded xovi: yes, no, or none when the tablet has no xovi
loaded() {
    xovi || { echo none; return; }
    i=0
    while [ $i -lt 20 ]; do
        p=$(pidof xochitl) && grep -q xovi "/proc/$p/maps" 2>/dev/null && { echo yes; return; }
        sleep 1
        i=$((i + 1))
    done
    echo no
}


# the action and its one argument; no word of it is ever run or expanded
set -f
# the command is split into words on purpose, with globbing off (set -f above), and each word is checked below
# shellcheck disable=SC2086
set -- ${SSH_ORIGINAL_COMMAND:-}
action=${1:-}
arg=${2:-}
want=${3:-}
[ $# -le 3 ] || { echo "homecloud-link: an action takes two arguments at most" >&2; exit 2; }
# every word: plain characters only, never read as an option, at most 256 bytes
for word in "$@"; do
    case $word in
        -* | *[!A-Za-z0-9._/:+,-]*) echo "homecloud-link: not a word of the link" >&2; exit 2 ;;
    esac
    # a comma only in the names of vellum-del and the tags of link-keys-drop
    case $word in
        *,*) { [ "$action" = vellum-del ] || [ "$action" = link-keys-drop ]; } && [ "$word" = "$arg" ] || { echo "homecloud-link: not a word of the link" >&2; exit 2; } ;;
    esac
    [ ${#word} -le 256 ] || { echo "homecloud-link: not a word of the link" >&2; exit 2; }
done
# how many words each action takes; anything else, and any other action, is refused here, before the lock
case $action in
    status | proof | templates | program | token | installed | tripletap-version | converter-remove | os-state | \
        os-done | files-list | files-get | files-mkdir | files-rename | files-delete | backup-size | backup | \
        replaced-list | swap-finish | conf-read | system | pieces | configs | vellum-state | vellum-log | clients | guard | \
        steady | restart | unlink | stock | hashtab-rebuild | xovi-debug | vellum-reenable | unpair | facts | \
        link-keys | agent-state | agent-back) least=0 most=0 ;;
    keepawake | keepawake-file | keepawake-setup | tailscale-file | tailscale-setup) least=1 most=1 ;;
    code | installer | proxy | tripletap | client-remove | updates | tailnet-ssh | os-check | replaced-restore | \
        conf-restore | vellum-del | trial | dispatcher-put | vellum-uninstall | vellum-install | sleep-screen | \
        link-keys-drop | agent-put) least=1 most=1 ;;
    patch | client-file | os-install | os-switch | files-put | vellum-add | vellum-upgrade | rs-proxy) least=1 most=2 ;;
    tripletap-file | restore | conf-set | os-reboot) least=2 most=2 ;;
    *) echo "homecloud-link: not an action of the link" >&2; exit 2 ;;
esac
if [ $(($# - 1)) -lt "$least" ] || [ $(($# - 1)) -gt "$most" ]; then
    echo "homecloud-link: $action takes $least to $most words" >&2
    exit 2
fi
# a sum is 64 hex digits
case $action in
    patch | client-file | os-install)
        case $want in "" | ????????????????????????????????????????????????????????????????) ;; *) want=x ;; esac
        case $want in *[!0-9a-f]*) echo "homecloud-link: not a sha256" >&2; exit 2 ;; esac
        ;;
esac
# the exact form of the words of the actions from dispatcher 59, checked before the lock and before anything put back
case $action in
    rs-proxy)
        [ "$arg" = install ] || { echo "homecloud-link: rs-proxy takes install and an address" >&2; exit 2; }
        upstream "$want"
        ;;
    sleep-screen)
        # reset, or the picture's sha256
        case $arg in
            reset) ;;
            ????????????????????????????????????????????????????????????????)
                case $arg in *[!0-9a-f]*) echo "homecloud-link: sleep-screen takes reset or the picture's sha256" >&2; exit 2 ;; esac
                ;;
            *) echo "homecloud-link: sleep-screen takes reset or the picture's sha256" >&2; exit 2 ;;
        esac
        ;;
    vellum-uninstall)
        case $arg in keep | all) ;; *) echo "homecloud-link: vellum-uninstall takes keep or all" >&2; exit 2 ;; esac
        ;;
    vellum-install)
        [ "$arg" = "$vboot_sum" ] || { echo "homecloud-link: not the pinned release of Vellum's installer" >&2; exit 2; }
        ;;
    vellum-add | vellum-del | vellum-upgrade)
        # a package name and a version: all is for vellum-upgrade only, with no version
        if [ "$arg" = all ] && { [ "$action" != vellum-upgrade ] || [ -n "$want" ]; }; then
            echo "homecloud-link: all is for vellum-upgrade only, with no version" >&2
            exit 2
        fi
        ;;
esac
# the Vellum unit runs Vellum's actions only
if [ -n "$worker" ]; then
    case $action in
        vellum-add | vellum-del | vellum-upgrade | vellum-reenable | vellum-uninstall | vellum-install) ;;
        *) echo "homecloud-link: not an action of the Vellum unit" >&2; exit 2 ;;
    esac
fi

# each action's words in their exact form, here, before the lock and before any recovery that holds it: a word the
# action does not take is refused without anything run. The actions check them again where they use them.
nope() { echo "homecloud-link: $action takes other words" >&2; exit 2; }
sum_word() { [ ${#1} -eq 64 ] && case $1 in *[!0-9a-f]*) false ;; esac; }
case $action in
    dispatcher-put | agent-put) sum_word "$arg" || nope ;;
    patch) case $arg in homecloud-3.29.qmd | pairing-3.29.qmd) ;; *) nope ;; esac ;;
    code) case $arg in [a-z][a-z][a-z][a-z][a-z][a-z][a-z][a-z]) ;; *) nope ;; esac ;;
    installer)
        case $arg in
            837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535 | \
                aefa10e7c9924f8157bac899bb92173f916f842b6b5e830303adce2204afb227) ;;
            *) nope ;;
        esac
        ;;
    proxy)
        # an address, and none the proxy itself answers for
        case $arg in http://?* | https://?*) ;; *) nope ;; esac
        case $arg in *[!A-Za-z0-9.:/_-]*) nope ;; esac
        host=${arg#*://}
        host=${host%%[:/]*}
        case $host in
            localhost | *.localhost | 127.* | appspot.com | *.appspot.com | remarkable.com | *.remarkable.com | \
                remarkable.engineering | *.remarkable.engineering) nope ;;
        esac
        ;;
    tripletap) [ "$arg" = v1.1.1 ] || nope ;;
    keepawake) case $arg in on | off | status) ;; *) nope ;; esac ;;
    keepawake-file) sum_word "$arg" || nope ;;
    keepawake-setup) case $arg in install | repair | uninstall) ;; *) nope ;; esac ;;
    tailscale-file)
        # only the pinned archive of the tablet's own board
        case "$(uname -m) $arg" in "aarch64 $ts_sum_arm64" | "armv7l $ts_sum_arm") ;; *) nope ;; esac
        ;;
    tailscale-setup) case $arg in install | repair | uninstall | state) ;; *) nope ;; esac ;;
    tripletap-file)
        # a pinned file of triple-tap, with its own sum
        case "$arg $want" in
            "main.sh 7d48bef7eaa29c47fdd2052b5c8feb6512b967d7026b532e0d2a111fc7331d0a" | \
                "config.default 82a3e184943d73b210d1b5cb8cb95a3c7049ec0bb4db4e6394f77cedde292cc5" | \
                "enable.sh 8cce83b9199f47c9b8cf2d4bb3ff90866e971f3f07d1313a9971d6bf3843a87d" | \
                "uninstall.sh c8c1d8505306a2a7d9a4efdcc2402c1e4354d6dd45818a7f394ba60ca004c8c5" | \
                "xovi-tripletap.service a2f8350dc66ec0b72d16ea3546dea4a2e9e7b0c86c25f5abc2d66e10f8e5260c" | \
                "evtest bb2d491c93e3c7069f546c4f4545cee2beb87b85ef8b7883670716846c59591a" | \
                "evtest be47f54ae1ba33875d1c7007cb18e8cd4a450ec48c2dd607f3abd154e2ddacee") ;;
            *) nope ;;
        esac
        ;;
    client-file)
        case $arg in
            rmobsidian/rmobsidian-3.29.qmd | rmpaprika/rmpaprika-sidebar-3.29.qmd | rmobsidian/config.qml | \
                rmpaprika/config.qml | homecloud/config.qml | rmpaprika/manifest.json | rmpaprika/icon.png | \
                rmpaprika/resources.rcc | rmpaprika/rmpaprika.qml | rm-convert/rm-convert | rm-convert/rm-convert.sh | \
                rm-convert/rm-convert-3.29.qmd) ;;
            *) nope ;;
        esac
        ;;
    client-remove) case $arg in rmobsidian/archive-cloud.svg | rmobsidian/archive-server.svg | rmpaprika/appload) ;; *) nope ;; esac ;;
    updates) case $arg in on | off) ;; *) nope ;; esac ;;
    tailnet-ssh) case $arg in on | off | state) ;; *) nope ;; esac ;;
    trial) case $arg in begin | restart | verify) ;; *) nope ;; esac ;;
    os-check) case $arg in 2 | 3) ;; *) nope ;; esac ;;
    os-switch)
        case $arg in 2 | 3) ;; *) nope ;; esac
        case $want in "" | [0-9]*/[0-9a-z]*) ;; *) nope ;; esac
        ;;
    os-reboot)
        # the slot and what the server saw of it working: a version and a sha256
        case $arg in 2 | 3) ;; *) nope ;; esac
        case $want in [0-9]*.[0-9]*/????????????????????????????????????????????????????????????????) ;; *) nope ;; esac
        case $want in *[!0-9./a-f]*) nope ;; esac
        ;;
    os-install) { size_word "$arg" && sum_word "$want"; } || nope ;;
    files-put)
        size_word "$arg" || nope
        case $want in "" | replace) ;; *) nope ;; esac
        ;;
    restore) { size_word "$arg" && sum_word "$want"; } || nope ;;
    replaced-restore)
        case $arg in [0-9]*T[0-9]*Z.[0-9]*) ;; *) nope ;; esac
        case $arg in *[!0-9TZ.]*) nope ;; esac
        [ ${#arg} -le 40 ] || nope
        ;;
    conf-set)
        # a section and a key, neither of them one that holds a secret
        case "$arg$want" in *[!A-Za-z0-9_]* | "$arg" | "$want") nope ;; esac
        case $(echo "$want" | tr '[:upper:]' '[:lower:]') in *token* | *password* | *passphrase* | *secret* | *email* | *key*) nope ;; esac
        [ "$(echo "$arg" | tr '[:upper:]' '[:lower:]')" != wifinetworks ] || nope
        ;;
    conf-restore)
        case $arg in xochitl.conf.[0-9]*T[0-9]*Z.[0-9]*) ;; *) nope ;; esac
        case $arg in *[!A-Za-z0-9.]*) nope ;; esac
        [ ${#arg} -le 60 ] || nope
        ;;
    vellum-add | vellum-upgrade)
        case $arg in *[!A-Za-z0-9._+-]*) nope ;; esac
        case $want in *[!A-Za-z0-9._+-]*) nope ;; esac
        [ ${#arg} -le 64 ] && [ ${#want} -le 64 ] || nope
        ;;
    vellum-del)
        # one name, or up to 16 joined by commas: no empty one, each starting with a letter or digit (never read as an
        # option), each of at most 64 characters, all not among them
        case $arg in "" | ,* | *, | *,,*) nope ;; esac
        case ",$arg" in *,[!A-Za-z0-9]*) nope ;; esac
        case $arg in *[!A-Za-z0-9._+,-]*) nope ;; esac
        [ -z "$want" ] || nope
        [ "$(echo "$arg" | tr ',' '\n' | awk 'length($0) > 64 || $0 == "all" { bad = 1 } END { print (bad || NR > 16) ? "no" : "ok" }')" = ok ] || nope
        ;;
    link-keys-drop)
        # the ids of other link keys' tags (rmfakecloud-link-<id>), up to 16 joined by commas: letters, digits and
        # dashes, each of at most 64, never this key's own
        case $arg in "" | ,* | *, | *,,*) nope ;; esac
        case $arg in *[!A-Za-z0-9,-]*) nope ;; esac
        [ -z "$want" ] || nope
        [ "$(echo "$arg" | tr ',' '\n' | awk -v me="${tag#rmfakecloud-link-}" 'length($0) > 64 || $0 == me { bad = 1 } END { print (bad || NR > 16) ? "no" : "ok" }')" = ok ] || nope
        ;;
esac

# what only reads runs beside anything; every other action takes the tablet's one lock first
case "$action $arg" in
    "status "* | "proof "* | "templates "* | "program "* | "token "* | "installed "* | "tripletap-version "* | "os-state "* | \
        "files-list "* | "files-get "* | "backup-size "* | "conf-read "* | "system "* | "pieces "* | "configs "* | \
        "vellum-state "* | "vellum-log "* | "clients "* | "guard "* | "steady "* | "tailnet-ssh state" | "replaced-list "* | \
        "facts " | "link-keys "* | "keepawake "* | "tailscale-setup state" | "agent-state "*) ;;
    *)
        if [ -n "$worker" ]; then take_over "${HOMECLOUD_PARENT:-}"; else take_lock; fi
        # a trial the tablet's restart cut off (a patch can power the tablet off) is put back by the first action
        # that holds the lock after it: the trial notes the boot it was opened in, and that one is over
        if [ -f "$trial/open" ] && [ "$(cat "$trial/open")" != "$boot" ]; then
            putback
            rm -rf "$trial"
        fi
        # and a put back cut off (a battery gone flat, a run killed) is finished before anything else
        finish_swap
        # then an interface a run killed with no trap left stopped (its marker names a run that is gone) is started,
        # its start counter reset first
        if [ -f "$stopmark" ] && ! alive "$stopmark"; then
            rm -f "$stopmark"
            if ! systemctl is-active --quiet xochitl.service 2>/dev/null; then
                reset
                if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service >/dev/null 2>&1; fi
            fi
        fi
        ;;
esac

case $action in
    proof)
        # the one-time secret the pasted command left, proving to the server that this is the tablet the command ran
        # on: its sha256, never the secret itself, and then it is gone
        p=/home/root/.homecloud/link-proof
        if [ -f "$p" ]; then
            echo "homecloud-link proof $(sha256sum "$p" | cut -d' ' -f1)"
            rm -f "$p"
        else
            echo "homecloud-link proof none"
        fi
        ;;
    dispatcher-put)
        # a newer dispatcher from the server, over this key: the input, at most 256 KiB, with the sha256 given, then
        # put in this one's place whole (a new file renamed over it; this run keeps reading the old one)
        case $arg in
            "" | *[!0-9a-f]*) echo "homecloud-link: dispatcher-put takes the new dispatcher's sha256" >&2; exit 2 ;;
        esac
        [ ${#arg} -eq 64 ] && [ -z "$want" ] || { echo "homecloud-link: dispatcher-put takes the new dispatcher's sha256" >&2; exit 2; }
        self=/home/root/.homecloud/link.sh
        receive "$self" 262144 "$arg"
        head -n 1 "$self.homecloud" | grep -q '^#!/bin/sh' || { rm -f "$self.homecloud"; echo "homecloud-link: that is not a dispatcher" >&2; exit 4; }
        # the one it replaces is kept beside it (from dispatcher 83), for putting back by hand
        cp -p "$self" "$self.prev" 2>/dev/null
        chmod 700 "$self.homecloud" && mv -f "$self.homecloud" "$self" || exit 4
        echo "homecloud-link dispatcher-put done"
        ;;
    agent-state)
        echo "homecloud-link agent $(agent_state)"
        ;;
    agent-put)
        # a new agent from the server: at most 16 MiB with the sha256 given, run once to say its own version and that
        # same sum (a test build says more, and is refused), then put in place by renames; the one it replaces is kept
        # for agent-back while it is whole
        { mkdir -p "${agent%/*}" && chmod 700 "${agent%/*}"; } || exit 4
        free=$(free_kb /home/root/)
        [ "${free:-0}" -ge 49152 ] || { echo "homecloud-link: /home/root has too little room for the agent" >&2; exit 4; }
        receive "$agent.new" 16777216 "$arg"
        chmod 700 "$agent.new.homecloud"
        said=$("$agent.new.homecloud" self-test 2>/dev/null)
        # the line is split on purpose into its words, with globbing off (set -f above)
        # shellcheck disable=SC2086
        set -- $said
        if [ $# != 4 ] || [ "$1 $2" != "rmlink ok" ] || [ "$4" != "$arg" ]; then
            rm -f "$agent.new.homecloud"
            echo "homecloud-link: that is not the link's agent" >&2
            exit 4
        fi
        if agent_ok; then
            { mv -f "$agent" "$agent.prev" && mv -f "$agent.sha256" "$agent.prev.sha256"; } || exit 4
        fi
        { echo "$arg" >"$agent.sha256.homecloud" && mv -f "$agent.new.homecloud" "$agent" && mv -f "$agent.sha256.homecloud" "$agent.sha256"; } || exit 4
        echo "homecloud-link agent-put done $3"
        ;;
    agent-back)
        # the agent before the last install back in its place, while it is whole; the one it replaces, while whole,
        # becomes the one before
        rm -f "$agent.swap" "$agent.swap.sha256"
        if [ ! -f "$agent.prev" ] || [ "$(sha256sum "$agent.prev" | cut -d' ' -f1)" != "$(cat "$agent.prev.sha256" 2>/dev/null)" ]; then
            echo "homecloud-link: there is no earlier agent to go back to" >&2
            exit 4
        fi
        if agent_ok; then
            { mv -f "$agent" "$agent.swap" && mv -f "$agent.sha256" "$agent.swap.sha256"; } || exit 4
        fi
        { mv -f "$agent.prev" "$agent" && mv -f "$agent.prev.sha256" "$agent.sha256"; } || exit 4
        if [ -f "$agent.swap" ]; then
            { mv -f "$agent.swap" "$agent.prev" && mv -f "$agent.swap.sha256" "$agent.prev.sha256"; } || exit 4
        fi
        echo "homecloud-link agent-back done"
        ;;
    status)
        # the link works: the software version, for the server to check its actions against, this file's, and the
        # board ("reMarkable Chiappa"), for the server to name the model
        version=$(sed -n 's/^IMG_VERSION="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' /etc/os-release)
        board=$(tr -d '\000' < /proc/device-tree/model 2>/dev/null)
        echo "homecloud-link ok $version $dispatcher $board"
        ;;
    templates)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the page templates, as a tar stream of the .template files; nothing is written
        cd /usr/share/remarkable/templates || exit 1
        # the one glob the link expands, of the folder's own file names
        set +f
        tar -cf - -- *.template
        ;;
    program)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the interface's program, whose resources hold its fonts; nothing is written
        cat /usr/bin/xochitl
        ;;
    patch)
        # one of the Home cloud patches, from the input, into xovi's qt-resource-rebuilder; at most 1 MB
        case $arg in
            homecloud-3.29.qmd | pairing-3.29.qmd) ;;
            *) echo "homecloud-link: not a patch of the link" >&2; exit 2 ;;
        esac
        [ -d "$xovi" ] || { echo "homecloud-link: xovi with qt-resource-rebuilder is not installed" >&2; exit 1; }
        receive "$xovi/$arg" 1048576 "$want"
        keep_old "$xovi/$arg"
        mv "$xovi/$arg.homecloud" "$xovi/$arg"
        echo "homecloud-link written $xovi/$arg"
        ;;
    code)
        # a pairing code of eight letters, which the pairing patch reads once and empties
        case $arg in
            [a-z][a-z][a-z][a-z][a-z][a-z][a-z][a-z]) ;;
            *) echo "homecloud-link: not a pairing code" >&2; exit 2 ;;
        esac
        mkdir -p "${pair%/*}"
        (umask 077 && printf '%s\n' "$arg" >"$pair")
        [ "$(cat "$pair" 2>/dev/null)" = "$arg" ] || { echo "homecloud-link: the pairing code was not written" >&2; exit 4; }
        echo "homecloud-link written $pair"
        ;;
    installer)
        # ddvk's rmfakecloud-proxy installer, from the input, into /home/root/rmfakecloud; only a release this link
        # pins (v0.0.11: installer-rmpro.sh for the Paper Pro family, installer-rm12.sh for reMarkable 1 and 2)
        case $arg in
            837fef38dacebf196b0ff012b59c10440f3ff23a2270d7c70b4f01aa6a608535 | \
                aefa10e7c9924f8157bac899bb92173f916f842b6b5e830303adce2204afb227) ;;
            *) echo "homecloud-link: not a pinned release of the proxy's installer" >&2; exit 2 ;;
        esac
        not_over_rs proxy
        mkdir -p "${proxy%/*}"
        receive "$proxy" 8388608 "$arg"
        chmod 755 "$proxy.homecloud"
        mv "$proxy.homecloud" "$proxy"
        echo "homecloud-link written $proxy"
        ;;
    token)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # whether the interface still holds a device token, so it thinks it is paired; never the token itself
        if grep -q '^devicetoken=..*' "$conf" 2>/dev/null; then
            echo "homecloud-link token yes"
        else
            echo "homecloud-link token no"
        fi
        ;;
    installed)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the sha256 of the proxy's installer on the tablet, or none
        if [ -f "$proxy" ]; then
            echo "homecloud-link installed $(sha256sum "$proxy" | cut -d' ' -f1)"
        else
            echo "homecloud-link installed none"
        fi
        ;;
    proxy)
        # the cloud proxy, by its own installer, passing everything on to the address given: it writes /etc/hosts,
        # the proxy's service, its certificate authority into the trust store, and restarts the interface;
        # Vellum's mount-restore then makes the system partition read-only again
        upstream "$arg"
        not_over_rs proxy
        [ -x "$proxy" ] || { echo "homecloud-link: the cloud proxy's installer is not on the tablet" >&2; exit 1; }
        # the installer starts the interface once without xovi (it unmounts /etc, which holds xovi's drop-in), and
        # xovi's start once more to load the mods
        steady
        guard
        reset
        if ! said=$("$proxy" install "$arg" </dev/null 2>&1); then
            printf '%s\n' "$said" | tail -n 5 >&2
            if [ -x "$restore" ]; then "$restore" >/dev/null 2>&1; fi
            if xovi; then start_ui; fi
            exit 1
        fi
        if [ -x "$restore" ]; then "$restore" >/dev/null 2>&1; fi
        if xovi; then start_ui; fi
        echo "homecloud-link proxy installed $(loaded)$crashed"
        ;;
    rs-proxy)
        # the cloud proxy by rmfakecloud-proxy-rs where it is installed already: kept, and pointed at the address given
        # by its own install, which writes /etc/hosts, its service and its certificate authority in the trust store,
        # and restarts the interface once, through xovi's start, only when the names it resolves or the authorities
        # it trusts changed: under the guard, the start limit reset first, and started again when the tool leaves it
        # stopped. Only a build this link pins is run; any other is left untouched.
        rs_proxy || { echo "homecloud-link: rmfakecloud-proxy-rs is not on the tablet" >&2; exit 1; }
        pinned_rs "$proxy_rs" rmfakecloud-proxy || { echo "homecloud-link: the tablet's rmfakecloud-proxy is not a build this server knows" >&2; exit 5; }
        # the address it passes on to now, kept: an install that fails midway is taken back by the tool's own install
        # with it, which writes the lasting copy on the system partition as well as the running one
        before=$(sed -n 's/^upstream: *"\{0,1\}\([^"]*\)"\{0,1\} *$/\1/p' "$proxy_yml" | head -n 1)
        ( upstream "$before" ) >/dev/null 2>&1 || before=
        # a plain http address is the server's own choice, which the Go proxy took as it is
        rs_install() { case $1 in http://*) "$proxy_rs" install "$1" --allow-http ;; *) "$proxy_rs" install "$1" ;; esac; }
        steady
        guard
        reset
        if said=$(rs_install "$want" </dev/null 2>&1); then ok=1; else ok=; fi
        line=$(printf '%s\n' "$said" | tail -n 1)
        case "$line " in
            "rmfakecloud-proxy "*" restart="*) ;;
            *) [ -z "$ok" ] || said="rmfakecloud-proxy-rs did not say how it went"; ok= ;;
        esac
        if [ -z "$ok" ]; then
            printf '%s\n' "$said" | tail -n 5 >&2
            if [ -n "$before" ] && [ "$before" != "$want" ]; then
                reset
                if rs_install "$before" </dev/null >/dev/null 2>&1; then
                    echo "homecloud-link: the cloud proxy's settings before were put back" >&2
                else
                    echo "homecloud-link: the cloud proxy's settings before could not be put back" >&2
                fi
            fi
            systemctl is-active --quiet xochitl.service 2>/dev/null || start_ui
            exit 4
        fi
        systemctl is-active --quiet xochitl.service 2>/dev/null || start_ui
        echo "homecloud-link rs-proxy $line mods=$(loaded)$crashed"
        ;;
    tripletap-file)
        # one file of rmitchellscott's xovi-tripletap v1.1.1 (GPL-3.0), from the input, into /home/root/xovi-tripletap;
        # only the files and sums this link pins
        case "$arg $want" in
            "main.sh 7d48bef7eaa29c47fdd2052b5c8feb6512b967d7026b532e0d2a111fc7331d0a" | \
                "config.default 82a3e184943d73b210d1b5cb8cb95a3c7049ec0bb4db4e6394f77cedde292cc5" | \
                "enable.sh 8cce83b9199f47c9b8cf2d4bb3ff90866e971f3f07d1313a9971d6bf3843a87d" | \
                "uninstall.sh c8c1d8505306a2a7d9a4efdcc2402c1e4354d6dd45818a7f394ba60ca004c8c5" | \
                "xovi-tripletap.service a2f8350dc66ec0b72d16ea3546dea4a2e9e7b0c86c25f5abc2d66e10f8e5260c" | \
                "evtest bb2d491c93e3c7069f546c4f4545cee2beb87b85ef8b7883670716846c59591a" | \
                "evtest be47f54ae1ba33875d1c7007cb18e8cd4a450ec48c2dd607f3abd154e2ddacee") ;;
            *) echo "homecloud-link: not a pinned file of triple-tap" >&2; exit 2 ;;
        esac
        not_over_rs tripletap
        mkdir -p "$tripletap"
        receive "$tripletap/$arg" 1048576 "$want"
        case $arg in
            *.sh | evtest) chmod 755 "$tripletap/$arg.homecloud" ;;
        esac
        mv "$tripletap/$arg.homecloud" "$tripletap/$arg"
        echo "homecloud-link written $tripletap/$arg"
        ;;
    tripletap)
        # triple-tap's own enable.sh: on a Paper Pro it makes the system partition writable and unmounts /etc (which
        # holds xovi's drop-in), copies its service into /etc/systemd/system and enables it; Vellum's mount-restore
        # then makes the partition read-only again, and xovi's start loads the mods again
        [ "$arg" = v1.1.1 ] || { echo "homecloud-link: not the pinned triple-tap" >&2; exit 2; }
        not_over_rs tripletap
        xovi || { echo "homecloud-link: xovi is not installed" >&2; exit 1; }
        for f in main.sh config.default enable.sh xovi-tripletap.service evtest; do
            [ -f "$tripletap/$f" ] || { echo "homecloud-link: triple-tap's $f is not on the tablet" >&2; exit 1; }
        done
        steady
        guard
        [ -f "$tripletap/config" ] || cp "$tripletap/config.default" "$tripletap/config"
        echo "$arg" > "$tripletap/version.txt"
        if ! said=$(bash "$tripletap/enable.sh" </dev/null 2>&1); then
            printf '%s\n' "$said" | tail -n 5 >&2
            if [ -x "$restore" ]; then "$restore" >/dev/null 2>&1; fi
            start_ui
            exit 1
        fi
        if [ -x "$restore" ]; then "$restore" >/dev/null 2>&1; fi
        start_ui
        echo "homecloud-link tripletap installed $(loaded)$crashed"
        ;;
    tripletap-version)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # triple-tap's version when its service is enabled, or none
        v=$(tr -dc 'A-Za-z0-9.-' < "$tripletap/version.txt" 2>/dev/null)
        if [ -n "$v" ] && systemctl is-enabled --quiet xovi-tripletap.service 2>/dev/null; then
            echo "homecloud-link tripletap $v"
        else
            echo "homecloud-link tripletap none"
        fi
        ;;
    client-file)
        # one file of the integrations' tablet clients (rMObsidian's menu entry, rMPaprika's app and sidebar entry), or
        # the cloud patches' own config.qml, from the input, at most 1 MB, into its one place under /home/root
        case $arg in
            rmobsidian/rmobsidian-3.29.qmd | rmpaprika/rmpaprika-sidebar-3.29.qmd) to=$xovi/${arg#*/} ;;
            rmobsidian/config.qml | rmpaprika/config.qml | homecloud/config.qml) to=/home/root/.config/$arg ;;
            rmpaprika/manifest.json | rmpaprika/icon.png | rmpaprika/resources.rcc) to=$appload/$arg ;;
            rmpaprika/rmpaprika.qml) to=/home/root/.local/share/$arg ;;
            # rm-convert, the converter: its program (at most 32 MB), xovi's start hook and the Convert entry
            rm-convert/rm-convert) to=/home/root/rm-convert/rm-convert ;;
            rm-convert/rm-convert.sh) to=/home/root/xovi/scripts/post-start/rm-convert.sh ;;
            rm-convert/rm-convert-3.29.qmd) to=$xovi/rm-convert-3.29.qmd ;;
            *) echo "homecloud-link: not a file of the integrations" >&2; exit 2 ;;
        esac
        most=1048576
        [ "$arg" = rm-convert/rm-convert ] && most=33554432
        case $to in
            "$xovi"/*) [ -d "$xovi" ] || { echo "homecloud-link: xovi with qt-resource-rebuilder is not installed" >&2; exit 1; } ;;
            "$appload"/*) [ -d "$appload" ] || { echo "homecloud-link: AppLoad is not installed" >&2; exit 1; } ;;
        esac
        mkdir -p "${to%/*}"
        receive "$to" "$most" "$want"
        case $arg in
            # a config.qml stays as written: its new token is the one that works, and alone it changes nothing
            */config.qml) chmod 600 "$to.homecloud" ;;
            rm-convert/rm-convert | rm-convert/rm-convert.sh) chmod 755 "$to.homecloud" ;;
        esac
        case $arg in
            */config.qml) ;;
            *) keep_old "$to" ;;
        esac
        mv "$to.homecloud" "$to"
        echo "homecloud-link written $to"
        ;;
    client-remove)
        # a file an integration's client no longer uses, from a closed list: the icons of rMObsidian's old archive
        # entry, which the Home cloud patch draws itself now
        case $arg in
            rmobsidian/archive-cloud.svg | rmobsidian/archive-server.svg) rm -f "/home/root/.config/$arg" ;;
            # rMPaprika's AppLoad copy, where its own sidebar entry opens the app (3.29.1 and later): moved aside
            # into the backup folder, the one copy before it replaced, so it can be put back by hand
            rmpaprika/appload)
                if [ -d "$appload/rmpaprika" ]; then
                    mkdir -p /home/root/.homecloud/backup
                    rm -rf /home/root/.homecloud/backup/appload-rmpaprika
                    mv "$appload/rmpaprika" /home/root/.homecloud/backup/appload-rmpaprika
                fi
                ;;
            *) echo "homecloud-link: not a file the link removes" >&2; exit 2 ;;
        esac
        echo "homecloud-link removed $arg"
        ;;
    keepawake)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        [ "$arg" = status ] && agent_ok && hand_off "$@"
        # rmKeepAwake's own on, off or status: its one status line, read from the tablet and never kept here. Beside
        # anything: on and off write only its switch file, and the service takes the change. Without the program the
        # line says so, with its exit code 3, as the program itself does.
        if [ ! -x "$keepawake_bin" ]; then
            echo "rmkeepawake status installed=no switch=off holding=no reasons=none until=0 poked=0"
            exit 3
        fi
        if command -v timeout >/dev/null 2>&1; then
            timeout 20 "$keepawake_bin" "$arg" </dev/null
        else
            "$keepawake_bin" "$arg" </dev/null
        fi
        exit $?
        ;;
    keepawake-file)
        # rmKeepAwake's program for an install, from the input, at most 16 MB, kept only when its sha256 is the one the
        # server pinned; it is built for aarch64 only
        if [ "$(uname -m)" != aarch64 ]; then
            echo "homecloud-link: Keep awake is built for the Paper Pro family only" >&2
            exit 5
        fi
        mkdir -p "${keepawake_new%/*}"
        receive "$keepawake_new" 16777216 "$arg"
        chmod 700 "$keepawake_new.homecloud"
        mv "$keepawake_new.homecloud" "$keepawake_new"
        echo "homecloud-link written $keepawake_new"
        ;;
    keepawake-setup)
        # rmKeepAwake's own install (of the program just sent), repair or uninstall: it writes its folder, its service
        # and the link that enables it, and never restarts the interface. Its last line says how it went.
        if [ "$arg" = install ]; then prog=$keepawake_new; else prog=$keepawake_bin; fi
        if [ ! -x "$prog" ]; then
            if [ "$arg" = install ]; then echo "homecloud-link: Keep awake's program was not sent" >&2; exit 1; fi
            echo "homecloud-link: Keep awake is not installed" >&2
            exit 3
        fi
        out=$("$prog" "$arg" </dev/null 2>&1)
        code=$?
        [ "$arg" != install ] || rm -f "$keepawake_new"
        printf '%s\n' "$out"
        last=$(printf '%s\n' "$out" | grep '^rmkeepawake \(installed\|repaired\|uninstalled\) restart=no' | tail -n 1)
        if [ "$code" -ne 0 ] || [ -z "$last" ]; then
            echo "homecloud-link: Keep awake's $arg failed: $(printf '%s\n' "$out" | tail -n 1)" >&2
            exit 1
        fi
        echo "homecloud-link keepawake $arg done"
        ;;
    tailscale-file)
        # Tailscale's archive for an install or an update, from the input, at most 64 MB, kept only with the sum the
        # word pins; its two programs are taken out into a folder of their own and must each say their version here,
        # so one that does not run on this tablet never replaces one that does
        free=$(df -k "${ts%/*/*}" 2>/dev/null | awk 'NR == 2 { print $4 }')
        [ "${free:-0}" -ge 204800 ] || { echo "homecloud-link: less than 200 MB free in /home/root" >&2; exit 5; }
        mkdir -p "$ts"
        rm -rf "${ts:?}/new"
        receive "$ts/archive.tgz" 67108864 "$arg"
        mkdir -p "$ts/new"
        tar -xzf "$ts/archive.tgz.homecloud" -C "$ts/new" 2>/dev/null
        rm -f "$ts/archive.tgz.homecloud"
        for b in tailscaled tailscale; do
            f=$(find "$ts/new" -mindepth 2 -maxdepth 2 -type f -name "$b" | head -n 1)
            if [ -z "$f" ] || ! mv -f "$f" "$ts/new/$b.prog" || ! chmod 755 "$ts/new/$b.prog" ||
                ! timeout 10 "$ts/new/$b.prog" --version >/dev/null 2>&1; then
                rm -rf "${ts:?}/new"
                echo "homecloud-link: Tailscale's $b does not run on this tablet; nothing changed" >&2
                exit 4
            fi
        done
        v=$(timeout 10 "$ts/new/tailscaled.prog" --version 2>/dev/null | head -n 1 | tr -dc '0-9.')
        find "$ts/new" -mindepth 1 -maxdepth 1 ! -name '*.prog' -exec rm -rf {} + 2>/dev/null
        echo "${v:-unknown}" >"$ts/new/version"
        echo "homecloud-link written $ts/new version=${v:-unknown}"
        ;;
    tailscale-setup)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        [ "$arg" = state ] && agent_ok && hand_off "$@"
        # Tailscale's programs put in place (install: the ones tailscale-file kept), the hook that starts them at each
        # boot written again (repair), or both taken away (uninstall: its state, and so its sign-in, stays); state says
        # how the last one went. Its daemon runs as a unit of its own, homecloud-tailscaled, on the state Vellum's
        # Tailscale used, with the port and tun mode the running daemon has (else Vellum's defaults file, else Vellum's
        # defaults); Vellum's tailscaled.service, on the same state, is stopped first. The one stop and start runs in
        # a unit of its own, which writes how it went whatever becomes of the link: a link over Tailscale drops while
        # it runs. Nothing restarts the interface or the tablet.
        said_state() {
            v=$(tr -dc '0-9.' <"$ts/version" 2>/dev/null)
            echo "homecloud-link tailscale-setup state version=${v:-none} active=$(systemctl is-active homecloud-tailscaled 2>/dev/null || true) boot=$(if [ -f "$etc_units/$tsunit" ]; then echo yes; else echo no; fi) last=$(tr -dc '[:lower:]' <"$ts/result" 2>/dev/null) left=$(tr -dc 'a-z,' <"$ts/left" 2>/dev/null)"
        }
        case $arg in
            state)
                said_state
                exit 0
                ;;
            install)
                [ -d "${tshook%/*}" ] || { echo "homecloud-link: the tablet has no xovi, whose start runs the hook" >&2; exit 6; }
                for b in tailscaled tailscale; do
                    timeout 10 "$ts/new/$b.prog" --version >/dev/null 2>&1 || { echo "homecloud-link: Tailscale's programs were not sent, or do not run" >&2; exit 1; }
                done
                # the port and tun mode: as the running daemon has them, else as Vellum's file says, else Vellum's
                # defaults, so the daemon comes back as it ran; an earlier install's choice stays
                if [ ! -f "$ts/flags" ]; then
                    port=41641
                    tun=userspace
                    pid=$(pidof tailscaled 2>/dev/null | cut -d' ' -f1)
                    args=
                    [ -z "$pid" ] || args=$(tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null)
                    if [ -n "$args" ]; then
                        p=$(printf '%s\n' "$args" | sed -n 's/.*--port[= ]\([0-9][0-9]*\).*/\1/p')
                        [ -z "$p" ] || port=$p
                        case " $args " in *" --tun userspace-networking "* | *" --tun=userspace-networking "*) ;; *) tun=kernel ;; esac
                    elif [ -f "$vellum/etc/default/tailscaled" ]; then
                        p=$(sed -n 's/^PORT="*\([0-9][0-9]*\)"*.*/\1/p' "$vellum/etc/default/tailscaled" | head -n 1)
                        [ -z "$p" ] || port=$p
                        grep -q '^FLAGS=.*userspace-networking' "$vellum/etc/default/tailscaled" || tun=kernel
                    fi
                    if [ "$tun" = kernel ]; then flags=; else flags="--tun userspace-networking"; fi
                    printf 'PORT=%s\nFLAGS="%s"\n' "$port" "$flags" >"$ts/flags.homecloud"
                    mv -f "$ts/flags.homecloud" "$ts/flags"
                fi
                # the way back over Vellum's: where Vellum's program is gone while its daemon still runs (from a file
                # deleted under it), a copy of that running program, from /proc, kept until the new daemon holds
                rm -rf "${ts:?}/was"
                pid=$(pidof tailscaled 2>/dev/null | cut -d' ' -f1)
                if [ ! -d "$ts/bin" ] && [ ! -x "$vellum/bin/tailscaled" ] && [ -n "$pid" ]; then
                    mkdir -p "$ts/was"
                    if cat "/proc/$pid/exe" >"$ts/was/tailscaled.homecloud" 2>/dev/null && chmod 755 "$ts/was/tailscaled.homecloud" &&
                        timeout 10 "$ts/was/tailscaled.homecloud" --version >/dev/null 2>&1; then
                        mv -f "$ts/was/tailscaled.homecloud" "$ts/was/tailscaled"
                    else
                        rm -rf "${ts:?}/was"
                    fi
                fi
                ;;
            repair | uninstall)
                [ -x "$ts/bin/tailscaled" ] || { echo "homecloud-link: Tailscale is not installed" >&2; exit 3; }
                [ "$arg" = uninstall ] || [ -d "${tshook%/*}" ] || { echo "homecloud-link: the tablet has no xovi, whose start runs the hook" >&2; exit 6; }
                ;;
        esac
        if [ "$arg" != uninstall ]; then
            cat >"$tshook.homecloud" <<HOOK
#!/bin/sh
# rmfakecloud's Tailscale: its daemon as a unit of its own, on Tailscale's state in /home/root. Written by the tablet
# link (tailscale-setup) and removed by its uninstall; Vellum's tailscaled.service, on the same state, is stopped first.
[ -x $ts/bin/tailscaled ] || exit 0
systemctl is-active --quiet homecloud-tailscaled && exit 0
systemctl stop tailscaled.service 2>/dev/null
[ -f $etc_units/$tsunit ] && exec systemctl start homecloud-tailscaled
systemctl reset-failed homecloud-tailscaled 2>/dev/null
. $ts/flags
exec systemd-run --unit=homecloud-tailscaled --property=Restart=on-failure --property=RestartSec=5 \\
    $ts/bin/tailscaled --state=$tsstate/tailscaled.state --socket=/run/tailscale/tailscaled.sock --port="\$PORT" \$FLAGS
HOOK
            chmod 755 "$tshook.homecloud"
            mv -f "$tshook.homecloud" "$tshook"
            # the boot unit's file, as Tailscale's own unit with this folder's paths and, as Vellum's had it, after
            # /home is mounted; the setup unit copies it into place once the daemon holds
            cat >"$ts/$tsunit" <<UNIT
[Unit]
Description=Tailscale node agent, as the tablet link of rmfakecloud installs it
Documentation=https://tailscale.com/docs/
Wants=network-pre.target
After=network-pre.target NetworkManager.service systemd-resolved.service home.mount
Requires=home.mount
ConditionPathExists=$ts/bin/tailscaled

[Service]
EnvironmentFile=$ts/flags
ExecStart=$ts/bin/tailscaled --state=$tsstate/tailscaled.state --socket=/run/tailscale/tailscaled.sock --port=\${PORT} \$FLAGS
ExecStopPost=$ts/bin/tailscaled --cleanup
Restart=on-failure
RuntimeDirectory=tailscale
RuntimeDirectoryMode=0755
StateDirectory=tailscale
StateDirectoryMode=0700
CacheDirectory=tailscale
CacheDirectoryMode=0750
Type=notify

[Install]
WantedBy=multi-user.target
UNIT
        fi
        rm -f "$ts/result" "$ts/left"
        # whether Tailscale was up before: then the new daemon has to be up again, not only started. An install asks
        # the running daemon with the new tailscale program, as a tablet may have no tailscale program of its own left
        if [ "$arg" = install ] && timeout 10 "$ts/new/tailscale.prog" status --json 2>/dev/null | grep -q '"BackendState"[[:space:]]*:[[:space:]]*"Running"'; then
            before=up
        else
            before=$(ts_up)
        fi
        # the switch, in a unit of its own, which writes how it went whatever becomes of the link. Install keeps the
        # programs that ran aside, moves the new ones in and starts the daemon on them, stopping the one that runs
        # (one stop and start); repair starts it only where it does not run; uninstall stops it and takes the programs
        # and the hook away. A daemon counts as running only once it holds: up again where it was up before, then
        # active for ts_settle seconds with the same process and no restart. Otherwise what ran before is put back
        # and started: the link's own earlier programs, the copy of Vellum's running program, or Vellum's
        # tailscaled.service. The result is running,
        # restored (it did not hold, and what ran before runs again), down (nor did that) or uninstalled.
        systemd-run --unit=homecloud-tailscale-setup --collect --wait --quiet -p StandardInput=null \
            --setenv=TS="$ts" --setenv=HOOK="$tshook" --setenv=VERB="$arg" --setenv=BEFORE="$before" --setenv=STATE="$tsstate/tailscaled.state" \
            --setenv=WAIT="$ts_wait" --setenv=SETTLE="$ts_settle" --setenv=UNITS="$etc_units" --setenv=UNIT="$tsunit" --setenv=WORK="$tswork" \
            /bin/sh -c '
                active() {
                    n=0
                    until systemctl is-active --quiet "$1"; do
                        [ $n -ge "$2" ] && return 1
                        sleep 1
                        n=$((n + 1))
                    done
                }
                # the system partition writable and /etc without its overlay while the file is written, as the Vellum
                # mount-rw does, then both as they were, as its mount-restore does; only what was changed is put back
                rw() {
                    wasro=
                    wasover=
                    case ,$(awk "\$2 == \"/\" { o = \$4 } END { print o }" "/proc/mounts"), in
                        *,ro,*) mount -o remount,rw / || return 1; wasro=1 ;;
                    esac
                    # the overlay as it is mounted now, to mount it again the same; the Vellum options where its line
                    # does not name its three folders
                    overopts=$(awk "\$2 == \"/etc\" && \$3 == \"overlay\" { o = \$4 } END { print o }" "/proc/mounts")
                    case $overopts in
                        *lowerdir=*upperdir=*workdir=*) ;;
                        ?*) overopts=rw,relatime,lowerdir=/etc,upperdir=$WORK/etc,workdir=$WORK/.etc-work ;;
                    esac
                    if [ -d "$WORK/.etc-work" ] && [ -n "$overopts" ]; then
                        umount -R /etc || return 1
                        wasover=1
                    fi
                }
                # both put back as they were, each checked: what was not is noted in left (etc, root), and the result
                # says so whatever became of Tailscale
                asitwas() {
                    left=
                    if [ -n "$wasover" ]; then
                        rm -rf "${WORK:?}/.etc-work/"*
                        mount -t overlay overlay -o "$overopts" /etc &&
                            awk "\$2 == \"/etc\" && \$3 == \"overlay\" { f = 1 } END { exit !f }" "/proc/mounts" || left=etc
                    fi
                    if [ -n "$wasro" ]; then
                        sync
                        { mount -o remount,ro / &&
                            case ,$(awk "\$2 == \"/\" { o = \$4 } END { print o }" "/proc/mounts"), in *,ro,*) true ;; *) false ;; esac; } ||
                            left="${left:+$left,}root"
                    fi
                    wasro=
                    wasover=
                    [ -z "$left" ] || echo "$left" >"$TS/left"
                    [ -z "$left" ]
                }
                # the boot unit in place and wanted at boot, where the Vellum unit no longer is; nothing restarts
                persist() {
                    [ -f "$UNITS/$UNIT" ] && cmp -s "$TS/$UNIT" "$UNITS/$UNIT" && [ -L "$UNITS/multi-user.target.wants/$UNIT" ] &&
                        [ ! -e "$UNITS/multi-user.target.wants/tailscaled.service" ] && return 0
                    rw || { asitwas; return 1; }
                    ok=0
                    { cp -f "$TS/$UNIT" "$UNITS/$UNIT.homecloud" && mv -f "$UNITS/$UNIT.homecloud" "$UNITS/$UNIT" &&
                        mkdir -p "$UNITS/multi-user.target.wants" &&
                        ln -sf "../$UNIT" "$UNITS/multi-user.target.wants/$UNIT" &&
                        rm -f "$UNITS/multi-user.target.wants/tailscaled.service"; } || ok=1
                    sync
                    asitwas
                    systemctl daemon-reload 2>/dev/null
                    return $ok
                }
                unpersist() {
                    [ -e "$UNITS/$UNIT" ] || [ -L "$UNITS/multi-user.target.wants/$UNIT" ] || return 0
                    rw || { asitwas; return 1; }
                    rm -f "$UNITS/multi-user.target.wants/$UNIT" "$UNITS/$UNIT"
                    sync
                    asitwas
                    systemctl daemon-reload 2>/dev/null
                }
                proven() {
                    active homecloud-tailscaled "$WAIT" || return 1
                    if [ "$BEFORE" = up ]; then
                        n=0
                        until timeout 10 "$TS/bin/tailscale" status --json 2>/dev/null | grep -q "\"BackendState\"[[:space:]]*:[[:space:]]*\"Running\""; do
                            [ $n -ge "$WAIT" ] && return 1
                            sleep 2
                            n=$((n + 2))
                        done
                    fi
                    pid=$(systemctl show -p MainPID --value homecloud-tailscaled)
                    sleep "$SETTLE"
                    systemctl is-active --quiet homecloud-tailscaled &&
                        [ "$(systemctl show -p MainPID --value homecloud-tailscaled)" = "$pid" ] &&
                        [ "$(systemctl show -p NRestarts --value homecloud-tailscaled)" = 0 ]
                }
                case $VERB in
                    install)
                        for b in tailscaled tailscale; do mv -f "$TS/new/$b.prog" "$TS/new/$b"; done
                        mv -f "$TS/new/version" "$TS/version.new"
                        rm -rf "${TS:?}/bin.old"
                        rm -f "$TS/version.old"
                        systemctl stop homecloud-tailscaled 2>/dev/null
                        systemctl reset-failed homecloud-tailscaled 2>/dev/null
                        systemctl stop tailscaled.service 2>/dev/null
                        if [ -d "$TS/bin" ]; then
                            mv -f "$TS/bin" "$TS/bin.old"
                            cp -f "$TS/version" "$TS/version.old" 2>/dev/null
                        fi
                        mv -f "$TS/new" "$TS/bin"
                        mv -f "$TS/version.new" "$TS/version"
                        ;;
                    uninstall)
                        rm -f "$HOOK"
                        systemctl stop homecloud-tailscaled 2>/dev/null
                        systemctl reset-failed homecloud-tailscaled 2>/dev/null
                        unpersist
                        rm -rf "${TS:?}/bin" "${TS:?}/was"
                        rm -f "$TS/version" "$TS/flags" "$TS/$UNIT"
                        echo uninstalled >"$TS/result"
                        sync
                        exit 0
                        ;;
                esac
                sh "$HOOK" >/dev/null 2>&1
                if proven; then
                    rm -rf "${TS:?}/bin.old" "${TS:?}/was"
                    rm -f "$TS/version.old"
                    # it holds: now its boot unit; where that file cannot be written it runs on, started by the hook
                    if persist; then echo running >"$TS/result"; else echo unbooted >"$TS/result"; fi
                elif [ "$VERB" = install ]; then
                    systemctl stop homecloud-tailscaled 2>/dev/null
                    systemctl reset-failed homecloud-tailscaled 2>/dev/null
                    if [ -d "$TS/bin.old" ]; then
                        rm -rf "${TS:?}/bin"
                        mv -f "$TS/bin.old" "$TS/bin"
                        mv -f "$TS/version.old" "$TS/version" 2>/dev/null
                        sh "$HOOK" >/dev/null 2>&1
                        back=homecloud-tailscaled
                    else
                        rm -f "$HOOK"
                        unpersist
                        rm -rf "${TS:?}/bin"
                        . "$TS/flags"
                        rm -f "$TS/version" "$TS/flags"
                        if [ -x "$TS/was/tailscaled" ]; then
                            systemd-run --unit=homecloud-tailscaled --property=Restart=on-failure --property=RestartSec=5 \
                                "$TS/was/tailscaled" --state="$STATE" --socket=/run/tailscale/tailscaled.sock --port="$PORT" $FLAGS
                            back=homecloud-tailscaled
                        else
                            systemctl start tailscaled.service 2>/dev/null
                            back=tailscaled.service
                        fi
                    fi
                    if active "$back" 15; then echo restored >"$TS/result"; else echo down >"$TS/result"; fi
                else
                    echo down >"$TS/result"
                fi
                sync
            ' >/dev/null 2>&1
        said_state
        if [ -s "$ts/left" ]; then
            echo "homecloud-link: the system partition or /etc was not put back as it was ($(cat "$ts/left")); a restart of the tablet puts it back" >&2
            exit 1
        fi
        case $(cat "$ts/result" 2>/dev/null) in
            running | uninstalled) ;;
            unbooted) echo "homecloud-link: Tailscale runs, but its boot unit could not be written" >&2; exit 1 ;;
            restored) echo "homecloud-link: Tailscale's new daemon did not hold; what ran before runs again" >&2; exit 1 ;;
            *) echo "homecloud-link: Tailscale's daemon did not start" >&2; exit 1 ;;
        esac
        ;;
    converter-remove)
        # rm-convert taken off: the Convert entry, the start hook and the program, then its unit stopped; the
        # documents it kept in /home/root/rm-convert stay. The interface restarts afterwards, from the server.
        rm -f "$xovi/rm-convert-3.29.qmd" /home/root/xovi/scripts/post-start/rm-convert.sh /home/root/rm-convert/rm-convert
        systemctl stop rm-convert 2>/dev/null
        systemctl reset-failed rm-convert 2>/dev/null
        echo "homecloud-link removed rm-convert"
        ;;
    updates)
        # automatic updates on or off, on the owner's own press: the AutoUpdate line of xochitl.conf under [General]
        # (a copy of the file is kept first, the new one is written beside it and renamed over it, and only that one
        # line differs), then the update service stopped or started, as the tablet's own switch does. Nothing is
        # disabled or enabled, so /etc is not written; at the next start the service runs again and the line stays.
        # The interface keeps its settings in memory and shows its own value, so the line is changed while it is
        # stopped, under the guard, and it reads the new one as it starts again.
        case $arg in
            on) want=true ;;
            off) want=false ;;
            *) echo "homecloud-link: updates takes on or off" >&2; exit 2 ;;
        esac
        steady
        # the AutoUpdate lines under [General], as "value" lines
        general() { awk '/^\[/ { g = ($0 == "[General]") } g && /^AutoUpdate=/ { print substr($0, 12) }' "$1"; }
        [ -f "$conf" ] || { echo "homecloud-link: the tablet has no xochitl.conf" >&2; exit 4; }
        grep -q '^\[General\]' "$conf" || { echo "homecloud-link: xochitl.conf has no [General] section, so nothing was changed" >&2; exit 4; }
        mkdir -p /home/root/.homecloud/backup
        kept=$(copy_name /home/root/.homecloud/backup)
        cp -p "$conf" "$kept" || { echo "homecloud-link: the copy of xochitl.conf could not be kept, so nothing was changed" >&2; exit 4; }
        new="$conf.homecloud"
        rm -f "$new"
        cp -p "$conf" "$new" || exit 4
        awk -v want="$want" '
            /^\[/ { if (general && !done) { print "AutoUpdate=" want; done = 1 } general = ($0 == "[General]") }
            general && /^AutoUpdate=/ { if (!done) { print "AutoUpdate=" want; done = 1 } next }
            { print }
            END { if (general && !done) print "AutoUpdate=" want }
        ' "$conf" >"$new"
        # one line changed or added, and nothing else
        before=$(grep -v '^AutoUpdate=' "$conf" | sha256sum)
        after=$(grep -v '^AutoUpdate=' "$new" | sha256sum)
        if [ "$before" != "$after" ] || [ "$(general "$new")" != "$want" ]; then
            rm -f "$new"
            echo "homecloud-link: the new xochitl.conf did not come out as one changed line, so nothing was changed" >&2
            exit 4
        fi
        guard
        stop_ui
        if systemctl is-failed --quiet xochitl.service 2>/dev/null; then crashed=" crashed"; fi
        reset
        # what the interface wrote on its way out is in $conf now: the line is set in that, as above
        awk -v want="$want" '
            /^\[/ { if (general && !done) { print "AutoUpdate=" want; done = 1 } general = ($0 == "[General]") }
            general && /^AutoUpdate=/ { if (!done) { print "AutoUpdate=" want; done = 1 } next }
            { print }
            END { if (general && !done) print "AutoUpdate=" want }
        ' "$conf" >"$new"
        sync
        if [ "$(grep -v '^AutoUpdate=' "$conf" | sha256sum)" = "$(grep -v '^AutoUpdate=' "$new" | sha256sum)" ] && [ "$(general "$new")" = "$want" ]; then
            mv -f "$new" "$conf"
        else
            rm -f "$new"
        fi
        sync
        if [ "$want" = false ]; then systemctl stop update-engine.service 2>/dev/null; else systemctl start update-engine.service 2>/dev/null; fi
        # read back what lasts and what runs now
        now=on
        if [ "$(general "$conf")" = false ]; then now=off; fi
        engine=$(systemctl is-active update-engine.service 2>/dev/null | tr -dc 'a-z-')
        failed=
        if [ "$now" != "$arg" ]; then
            cp -p "$kept" "$conf"
            failed=1
        fi
        if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
        started_ui
        started=$(loaded)
        if [ -n "$failed" ]; then
            echo "homecloud-link: xochitl.conf did not keep the change; the copy was put back" >&2
            exit 4
        fi
        prune_copies /home/root/.homecloud/backup
        echo "homecloud-link updates autoupdate=$now engine=${engine:-none} backup=$kept mods=$started$crashed"
        ;;
    tailnet-ssh)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        [ "$arg" = state ] && agent_ok && hand_off "$@"
        # the link over Tailscale, where Tailscale SSH answers port 22 and reads no keys: a dropbear of the link's own
        # on the tailnet address alone, port 2222, with keys only (no password logins), so the server's key and its
        # forced command work there too. xovi's start runs its hook, which starts it as a unit of its own that is gone
        # at the next boot; nothing is written outside /home/root.
        hook=/home/root/xovi/scripts/post-start/homecloud-ssh.sh
        tailnet() { ip -4 -o addr show tailscale0 2>/dev/null | awk '{ print $4 }' | cut -d/ -f1 | tr -dc '0-9.'; }
        case $arg in
            on)
                [ -d "${hook%/*}" ] || { echo "homecloud-link: the tablet has no xovi, whose start runs the hook" >&2; exit 6; }
                [ -n "$(tailnet)" ] || { echo "homecloud-link: Tailscale is not running on the tablet" >&2; exit 4; }
                cat >"$hook.homecloud" <<'HOOK'
#!/bin/sh
# rmfakecloud's tablet link over Tailscale: dropbear on the tailnet address alone, port 2222, keys only. Written by
# the tablet link (tailnet-ssh on) and removed by tailnet-ssh off.
cat /sys/devices/platform/lpgpr/secboot /sys/devices/platform/lpgpr/facmode 2>/dev/null | grep -q -e unlocked -e on || exit 0
systemctl is-active --quiet homecloud-ssh && exit 0
systemctl reset-failed homecloud-ssh 2>/dev/null
# until Tailscale is up (after a software update, its package waits for Re-enable) it waits without failing
exec systemd-run --unit=homecloud-ssh --property=Restart=always --property=RestartSec=15 /bin/sh -c \
    'while ip=$(ip -4 -o addr show tailscale0 2>/dev/null | awk "{ print \$4 }" | cut -d/ -f1); [ -z "$ip" ]; do sleep 30; done; exec /usr/sbin/dropbear -F -E -s -G root -p "$ip:2222" -r /etc/dropbear/dropbear_ed25519_host_key'
HOOK
                chmod 755 "$hook.homecloud"
                mv -f "$hook.homecloud" "$hook"
                sh "$hook" >/dev/null 2>&1
                sleep 2
                ;;
            off)
                rm -f "$hook"
                systemctl stop homecloud-ssh 2>/dev/null
                systemctl reset-failed homecloud-ssh 2>/dev/null
                ;;
            state) ;;
            *) echo "homecloud-link: tailnet-ssh takes on, off or state" >&2; exit 2 ;;
        esac
        hooked=no
        [ -f "$hook" ] && hooked=yes
        address=$(tailnet)
        # whether Tailscale SSH itself answers port 22 on the tailnet, from Tailscale's own settings (from dispatcher 59)
        tssh=unknown
        if command -v tailscale >/dev/null 2>&1 && prefs=$(timeout 10 tailscale debug prefs 2>/dev/null); then
            tssh=no
            echo "$prefs" | grep -q '"RunSSH": *true' && tssh=yes
        fi
        echo "homecloud-link tailnet-ssh hook=$hooked unit=$(systemctl is-active homecloud-ssh 2>/dev/null | tr -dc "[:lower:]") address=${address:+$address:2222} tssh=$tssh"
        ;;
    os-state | os-check | os-install | os-done | os-switch | os-reboot)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        [ "$action" = os-state ] && agent_ok && hand_off "$@"
        # the words first, before the slots are looked at
        case "$action $arg" in
            "os-check 2" | "os-check 3" | "os-switch 2" | "os-switch 3" | "os-install "[0-9]* | "os-state " | "os-done " | "os-reboot 2" | "os-reboot 3") ;;
            *) echo "homecloud-link: $action takes other words" >&2; exit 2 ;;
        esac
        case $arg in *[!0-9]*) echo "homecloud-link: $action takes other words" >&2; exit 2 ;; esac
        if [ "$action" = os-switch ] || [ "$action" = os-reboot ]; then
            case $want in "" | [0-9]*/[0-9a-z]*) ;; *) echo "homecloud-link: $action takes other words" >&2; exit 2 ;; esac
        fi
        # the tablet's two system slots, for the OS tools of a Paper Pro on 3.22 or later. os-state and os-check only
        # read (os-check mounts the other slot read only, under /run); os-install and os-switch run only on the
        # owner's own confirmed press, and never restart the tablet: the new slot boots at the next restart.
        clean() { tr -dc 'A-Za-z0-9./_-' | cut -c1-64; }
        lpgpr=/sys/devices/platform/lpgpr
        unit=homecloud-swupdate
        image=/home/root/.homecloud/os/image.swu
        [ -x /usr/sbin/rootdev ] && [ -x /usr/sbin/swupdate-from-image-file ] ||
            { echo "homecloud-link: this tablet has no slots the link knows" >&2; exit 6; }
        os=$(sed -n 's/^IMG_VERSION=//p' /etc/os-release 2>/dev/null | tr -d '"' | clean)
        active=$(/usr/sbin/rootdev --active 2>/dev/null | clean)
        next=$(/usr/sbin/rootdev --next-boot 2>/dev/null | clean)
        pending=$(clean < "$lpgpr/swu_status" 2>/dev/null)
        # the board and its revision ("board revision" in the file, said as board/revision), which an image's
        # hardware-compatibility names
        hw=$(head -n 1 /etc/hwrevision 2>/dev/null | tr ' ' '/' | clean)
        case $active in /dev/mmcblk0p2) other=3 ;; /dev/mmcblk0p3) other=2 ;; *) echo "homecloud-link: the running slot is not one the link knows" >&2; exit 6 ;; esac
        install=none
        case $(systemctl show -p ActiveState --value "$unit" 2>/dev/null) in
            activating | active | reloading | deactivating)
                install=running
                [ "$(systemctl show -p SubState --value "$unit" 2>/dev/null)" = exited ] && install="done"
                ;;
            failed) install=failed ;;
        esac
        # the version a slot holds: its filesystem checked without writing, then mounted read only to read it
        slot() {
            e2fsck -fn "/dev/mmcblk0p$1" >/dev/null 2>&1
            case $? in 0) fsck=ok ;; 127) fsck=unavailable ;; *) fsck=bad ;; esac
            version_of "$1"
        }
        version_of() {
            dev=/dev/mmcblk0p$1
            at=/run/homecloud-slot
            mkdir -p "$at"
            version=none
            # ro,noload: an ext4 journal is not replayed, so nothing on the slot is written
            if mount -o ro,noload "$dev" "$at" 2>/dev/null; then
                version=$(sed -n 's/^IMG_VERSION=//p' "$at/etc/os-release" 2>/dev/null | tr -d '"' | clean)
                umount "$at" 2>/dev/null
            fi
            rmdir "$at" 2>/dev/null
            [ -n "$version" ] || version=none
        }
        # whether nothing holds slot $1: it is not mounted, and fuser, which must be there, finds no process using it
        idle() {
            grep -q "^/dev/mmcblk0p$1 " "/proc/mounts" 2>/dev/null && return 1
            command -v fuser >/dev/null 2>&1 || return 1
            ! fuser "/dev/mmcblk0p$1" >/dev/null 2>&1
        }
        # at least 3.22, where the boot partition is set by mmc alone
        recent() { echo "$1" | awk -F. '{ exit !($1 > 3 || ($1 == 3 && $2 >= 22)) }'; }
        # the boot partition that goes with slot $1, and the sha256 of its first MiB: with the slot's version, what
        # the server remembers of a slot it saw working, and checks again before it boots it
        bootdev() { if [ "$1" = 3 ]; then echo /dev/mmcblk0boot1; else echo /dev/mmcblk0boot0; fi; }
        bootsum() {
            s=$(dd if="$(bootdev "$1")" bs=65536 count=16 2>/dev/null | sha256sum | cut -d' ' -f1 | tr -dc '0-9a-f')
            [ ${#s} -eq 64 ] && echo "$s" || echo none
        }
        # whether a boot partition holds a bootloader image: on the reMarkable Paper Pro Move (chiappa) an i.MX 9
        # container header at its start, version 0 and tag 0x87 (00 20 02 87 as read on one). Read with dd and
        # BusyBox's hexdump; the other models' formats are not known here, so they are not switched.
        bootable() {
            case $hw in chiappa/*) ;; *) return 1 ;; esac
            h=$(dd if="$1" bs=4 count=1 2>/dev/null | hexdump -v -e '1/1 "%02x"' 2>/dev/null)
            case $h in 00????87) return 0 ;; esac
            return 1
        }
        running=2
        [ "$other" = 2 ] && running=3
        case $action in
            os-state)
                echo "homecloud-link os-state os=${os:-none} active=$active next=${next:-none} pending=${pending:-none} other=$other install=$install hw=${hw:-none} boot=$(bootsum "$running") battery=$(power | tr ' ' /)"
                ;;
            os-check)
                [ "$arg" = "$other" ] || { echo "homecloud-link: only the slot that is not running is checked" >&2; exit 2; }
                [ "$install" = running ] && { echo "homecloud-link: an install is writing that slot" >&2; exit 4; }
                slot "$arg"
                echo "homecloud-link os-check slot=$arg fsck=$fsck version=$version boot=$(bootsum "$arg")"
                ;;
            os-install)
                # the image on the input, of the size and sha256 the server says; written to /home (not /tmp, which is
                # memory), checked, then the stock updater runs it as its own unit, so a dropped link does not stop it
                size_word "$arg" || { echo "homecloud-link: os-install takes the image's size and sha256" >&2; exit 2; }
                case "$want" in *[!0-9a-f]*) want=x ;; esac
                [ ${#want} -eq 64 ] || { echo "homecloud-link: os-install takes the image's size and sha256" >&2; exit 2; }
                recent "$os" || { echo "homecloud-link: an image is installed here only on 3.22 or later" >&2; exit 4; }
                [ "$install" = none ] || { echo "homecloud-link: an install ran and is not read yet" >&2; exit 4; }
                if [ "$pending" = 1 ] || [ "$active" != "$next" ]; then echo "homecloud-link: the tablet already starts another slot at its next restart" >&2; exit 4; fi
                idle "$other" || { echo "homecloud-link: the other slot is mounted or held open, or fuser is missing to tell" >&2; exit 4; }
                enough_power
                # the stock updater checks an image's signature with the key its arguments name (-k); without a key
                # file named there by its path, and there (a comment or a variable does not count), nothing is installed
                key=$(grep -v '^[[:space:]]*#' /usr/lib/swupdate/conf.d/09-swupdate-args 2>/dev/null |
                    sed -n -e 's/[[:space:]]#.*//' -e 's/.*-k[[:space:]][[:space:]]*\(\/[^[:space:]"$]*\).*/\1/p' | head -n 1)
                [ -n "$key" ] && [ -s "$key" ] ||
                    { echo "homecloud-link: the tablet's updater names no key to check an image's signature with, so nothing was installed" >&2; exit 4; }
                free=$(free_kb /home/root/)
                if [ "${free:-0}" -lt $((arg / 1024 + 65536)) ]; then echo "homecloud-link: the tablet has $((${free:-0} / 1024)) MB free and the image needs $((arg / 1048576 + 64)) MB" >&2; exit 4; fi
                mkdir -p "${image%/*}"
                chmod 700 "${image%/*}"
                # the image and no more, removed again by finish when the run is cut off before the updater has it
                upload_part=$image
                dd bs=65536 count=$((arg / 65536 + 1)) iflag=fullblock of="$image" 2>/dev/null
                if [ "$(stat -c %s "$image" 2>/dev/null)" != "$arg" ] || [ "$(sha256sum "$image" | cut -d' ' -f1)" != "$want" ]; then
                    rm -f "$image"
                    echo "homecloud-link: the image did not arrive whole, so nothing was installed" >&2
                    exit 4
                fi
                systemctl reset-failed "$unit" 2>/dev/null
                systemd-run --no-block --remain-after-exit --unit="$unit" --service-type=oneshot /usr/sbin/swupdate-from-image-file "$image" >/dev/null 2>&1 ||
                    { rm -f "$image"; echo "homecloud-link: the updater did not start" >&2; exit 4; }
                upload_part=
                echo "homecloud-link os-install started slot=$other"
                ;;
            os-done)
                # an install that ended, read once: the updater's last lines, its unit stopped and the image removed
                case $install in
                    "done" | failed) ;;
                    *) echo "homecloud-link: no install has ended" >&2; exit 4 ;;
                esac
                id=$(systemctl show -p InvocationID --value "$unit" 2>/dev/null | clean)
                [ -n "$id" ] && journalctl --no-pager -o cat "_SYSTEMD_INVOCATION_ID=$id" 2>/dev/null | tail -n 20 | tr -cd ' -~\n' | sed 's/^/log /'
                systemctl stop "$unit" 2>/dev/null
                systemctl reset-failed "$unit" 2>/dev/null
                rm -f "$image"
                # what the install left in the slot, for the server to know it again
                version_of "$other"
                echo "homecloud-link os-done result=$install slot=$other pending=$(clean < "$lpgpr/swu_status" 2>/dev/null) version=$version boot=$(bootsum "$other")"
                ;;
            os-switch)
                # the next restart boots slot 2 or 3: the slot that is not next now. To another slot than the running
                # one only when its filesystem is sound and it holds a version. Nothing restarts.
                case $arg in 2 | 3) ;; *) echo "homecloud-link: os-switch takes 2 or 3" >&2; exit 2 ;; esac
                case $hw in chiappa/*) ;; *) echo "homecloud-link: switching the boot slot is not supported on this model" >&2; exit 4 ;; esac
                recent "$os" || { echo "homecloud-link: the boot slot is switched here only on 3.22 or later" >&2; exit 4; }
                [ "$next" != "/dev/mmcblk0p$arg" ] || { echo "homecloud-link: that slot already starts next" >&2; exit 4; }
                [ "$install" = running ] && { echo "homecloud-link: an install is writing the other slot" >&2; exit 4; }
                [ "$pending" = 1 ] && { echo "homecloud-link: an installed update waits for the next restart" >&2; exit 4; }
                if [ "$arg" = "$other" ]; then
                    idle "$arg" || { echo "homecloud-link: that slot is mounted or held open, or fuser is missing to tell" >&2; exit 4; }
                    slot "$arg"
                    if [ "$fsck" != ok ] || [ "$version" = none ]; then
                        echo "homecloud-link: slot $arg did not pass its check (filesystem $fsck, version $version), so nothing was switched" >&2
                        exit 4
                    fi
                    # a slot older than 3.22 is not booted by mmc alone
                    recent "$version" || { echo "homecloud-link: slot $arg holds $version, older than 3.22, so nothing was switched" >&2; exit 4; }
                    # the slot as it was when it was last seen working: its version and its boot partition the same
                    [ "$want" = "$version/$(bootsum "$arg")" ] ||
                        { echo "homecloud-link: slot $arg changed since it was last seen working, so nothing was switched" >&2; exit 4; }
                fi
                # the boot partition that goes with the slot must hold a bootloader
                bdev=$(bootdev "$arg")
                bootable "$bdev" || { echo "homecloud-link: ${bdev##*/} holds no bootloader image the link knows, so nothing was switched" >&2; exit 4; }
                ab=a
                [ "$arg" = 3 ] && ab=b
                echo 0 >"$lpgpr/root${ab}_errcnt" 2>/dev/null
                if [ "$arg" = 2 ]; then mmc bootpart enable 1 0 /dev/mmcblk0boot0; else mmc bootpart enable 2 0 /dev/mmcblk0boot1; fi
                code=$?
                now=$(/usr/sbin/rootdev --next-boot 2>/dev/null | clean)
                echo "homecloud-link os-switch code=$code next=${now:-none}"
                [ "$now" = "/dev/mmcblk0p$arg" ] || exit 4
                ;;
            os-reboot)
                # the restart that boots slot N, the one an install or a switch made next, on the owner's own press.
                # It runs only on what os-switch would boot: the slot that is not running, whose last install did not
                # fail, whose filesystem is sound, which holds 3.22 or later, and which still holds the version and the
                # boot partition the server saw working (os-reboot N VERSION/SHA256); refused while an install writes,
                # when nothing waits for a restart, and on a battery below 50%. The crash guard holds through the
                # shutdown, so the interface's stop on the way down starts nothing else: its masks are in /run, which
                # the restart empties, and a restart that does not come leaves them to the next call's clearing of a
                # run that is gone
                [ "$install" = running ] && { echo "homecloud-link: an install is writing the other slot" >&2; exit 4; }
                [ "$install" = failed ] && { echo "homecloud-link: the last install into slot $other failed, so the tablet is not restarted into it" >&2; exit 4; }
                if [ "$pending" != 1 ] && [ "$active" = "$next" ]; then echo "homecloud-link: nothing waits for a restart" >&2; exit 4; fi
                [ "$arg" = "$other" ] || { echo "homecloud-link: the restart boots slot $other, not $arg" >&2; exit 4; }
                recent "$os" || { echo "homecloud-link: the tablet is restarted here only on 3.22 or later" >&2; exit 4; }
                idle "$arg" || { echo "homecloud-link: that slot is mounted or held open, or fuser is missing to tell" >&2; exit 4; }
                slot "$arg"
                if [ "$fsck" != ok ] || [ "$version" = none ] || ! recent "$version"; then
                    echo "homecloud-link: slot $arg did not pass its check (filesystem $fsck, version $version), so nothing restarts" >&2
                    exit 4
                fi
                [ "$want" = "$version/$(bootsum "$arg")" ] ||
                    { echo "homecloud-link: slot $arg is not as it was seen working, so nothing restarts" >&2; exit 4; }
                bdev=$(bootdev "$arg")
                bootable "$bdev" || { echo "homecloud-link: ${bdev##*/} holds no bootloader image the link knows, so nothing restarts" >&2; exit 4; }
                enough_power
                guard
                systemctl reboot >/dev/null 2>&1 || { echo "homecloud-link: the tablet did not restart" >&2; exit 4; }
                guarded=
                echo "homecloud-link os-reboot yes"
                ;;
        esac
        ;;
    files-list | files-get | files-put | files-mkdir | files-rename | files-delete)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        [ "$action" = files-list ] && agent_ok && hand_off "$@"
        # the Files tool: a path (two for a rename) on the first lines of the input, absolute and without control
        # characters, "." or ".." parts. Anything may be listed or downloaded; only what is under /home/root/ may be
        # written, renamed or deleted, checked on the real folder it is in, so a link does not lead out of it.
        IFS= read -r one || [ -n "$one" ] || { echo "homecloud-link: no path" >&2; exit 2; }
        two=
        if [ "$action" = files-rename ]; then IFS= read -r two || [ -n "$two" ] || { echo "homecloud-link: no new name" >&2; exit 2; }; fi
        # a download of a file that holds a cloud token is asked for twice: "confirmed" on the next line
        asked=
        if [ "$action" = files-get ]; then IFS= read -r asked || true; fi
        # what a file holds, by where it really is: "kept" for keys, the link's own files, passwords and Wi-Fi,
        # which the browser never gets; "token" for settings that hold a cloud token; else "plain"
        secret() {
            real=$(realpath "$1" 2>/dev/null) || real=$1
            # a process's open files and mapped files (its threads' too, as /proc/N/task/M/fd/ matches), by the
            # path asked for: what they lead to may be gone or anonymous, and realpath then names nothing to judge
            for p in "$1" "$real"; do
                case $p in /proc/*/fd/* | /proc/*/fdinfo/* | /proc/*/map_files/*) echo kept; return ;; esac
            done
            case $real in
                /home/root/.ssh/* | /home/root/.homecloud/* | /etc/dropbear/* | /etc/ssh/* | *.key | *_key | */id_rsa | \
                    */id_ecdsa | */id_ed25519 | */id_dsa | /etc/shadow | /etc/gshadow | /etc/shadow- | /etc/gshadow- | \
                    */system-connections/* | */wpa_supplicant*.conf | /var/lib/tailscale/* | */tailscaled.state | \
                    /proc/*/environ | /proc/*/mem | /proc/*/pagemap | /proc/kcore | /sys/firmware/* | *.pem) echo kept ;;
                # the interface's settings hold the Wi-Fi passwords besides the cloud token: changed through Settings,
                # never downloaded
                */xochitl.conf | */xochitl.conf.*) echo kept ;;
                /home/root/.config/remarkable/* | /home/root/.config/*/config.qml) echo token ;;
                *) echo plain ;;
            esac
        }
        plainpath() {
            case $1 in
                /*) ;;
                *) return 1 ;;
            esac
            case $1 in
                */./* | */../* | */. | */.. | *//*) return 1 ;;
            esac
            [ -z "$(printf '%s' "$1" | tr -d ' -~')" ] && [ ${#1} -le 1024 ]
        }
        # a path that may be written: its folder, followed to where it really is, is /home/root/ or under it, and it
        # is not the link's own (the server's key in .ssh, the dispatcher in .homecloud) nor one of the tablet's folders
        writable() {
            plainpath "$1" || return 1
            name=${1##*/}
            [ -n "$name" ] || return 1
            where=$(realpath "${1%/*}/" 2>/dev/null) || return 1
            case $where/$name/ in
                /home/root/.ssh/* | /home/root/.homecloud/* | /home/root/.local/ | /home/root/.config/ | /home/root/.local/share/ | /home/root/.local/share/remarkable/ | /home/root/.local/share/remarkable/xochitl/) return 1 ;;
                # the interface's settings folder and file: changed through Settings, which checks and keeps a copy
                /home/root/.config/remarkable/ | /home/root/.config/remarkable/xochitl.conf/) return 1 ;;
                /home/root/?*) ;;
                *) return 1 ;;
            esac
        }
        for p in "$one" $two; do
            plainpath "$p" || { echo "homecloud-link: not a path the link takes" >&2; exit 2; }
        done
        case $action in
            files-list)
                [ -d "$one" ] || { echo "homecloud-link: no such folder" >&2; exit 4; }
                echo "homecloud-link files"
                set +f
                for f in "${one%/}"/* "${one%/}"/.[!.]* "${one%/}"/..?*; do
                    [ -e "$f" ] || [ -L "$f" ] || continue
                    n=${f##*/}
                    [ -z "$(printf '%s' "$n" | tr -d ' -~')" ] || continue
                    if [ -L "$f" ]; then k=l; elif [ -d "$f" ]; then k=d; elif [ -f "$f" ]; then k=f; else k=o; fi
                    # a file the browser does not get is "k", one asked for twice "t"
                    if [ $k = f ]; then
                        case $(secret "$f") in kept) k=k ;; token) k=t ;; esac
                    fi
                    echo "$k $(stat -c '%s %Y' "$f" 2>/dev/null || echo '0 0') $n"
                done
                set -f
                ;;
            files-get)
                # what is kept back first, so whether it is there is not said either
                [ "$(secret "$one")" = kept ] && { echo "homecloud-link: kept back: it holds a key, a password or the link's own files" >&2; exit 2; }
                [ -f "$one" ] || { echo "homecloud-link: not a file" >&2; exit 4; }
                case $(secret "$one") in
                    kept) echo "homecloud-link: kept back: it holds a key, a password or the link's own files" >&2; exit 2 ;;
                    token)
                        if [ "$asked" != confirmed ]; then
                            echo "homecloud-link: it holds a cloud token: confirm to download it" >&2
                            exit 7
                        fi
                        ;;
                esac
                cat -- "$one"
                ;;
            files-put)
                # files-put SIZE [replace]: the file's size first, and "replace" when the owner said yes to
                # replacing a file of that name
                size_word "$arg" || { echo "homecloud-link: files-put takes the file's size" >&2; exit 2; }
                case "$want" in "" | replace) ;; *) echo "homecloud-link: files-put takes the file's size" >&2; exit 2 ;; esac
                writable "$one" || { echo "homecloud-link: only files under /home/root are written" >&2; exit 2; }
                [ -d "$one" ] && { echo "homecloud-link: a folder has that name" >&2; exit 4; }
                if { [ -e "$one" ] || [ -L "$one" ]; } && [ "$want" != replace ]; then
                    echo "homecloud-link: that name is taken: confirm to replace it" >&2
                    exit 7
                fi
                # parts an upload cut off left behind: only one writer runs at a time, so any there is stale
                set +f
                for old in "${one%/*}"/.homecloud-upload.*; do [ -f "$old" ] && rm -f "$old"; done
                set -f
                # room for it and 16 MiB to spare
                room=$(free_kb "${one%/*}/")
                if [ -z "$room" ] || [ "$room" -lt $((arg / 1024 + 16384)) ]; then
                    echo "homecloud-link: there is not room for it on the tablet" >&2
                    exit 4
                fi
                part="${one%/*}/.homecloud-upload.$$"
                upload_part=$part
                # SIZE bytes and no more: whole blocks are read, so more than it says makes it the wrong size
                dd bs=65536 count=$((arg / 65536 + 1)) iflag=fullblock of="$part" 2>/dev/null ||
                    { echo "homecloud-link: the file could not be written" >&2; exit 4; }
                [ "$(stat -c %s "$part" 2>/dev/null)" = "$arg" ] || { echo "homecloud-link: the file did not arrive whole" >&2; exit 4; }
                mv -f "$part" "$one" || exit 4
                upload_part=
                sync
                echo "homecloud-link files-put $(stat -c %s "$one")"
                ;;
            files-mkdir)
                writable "$one" || { echo "homecloud-link: only folders under /home/root are made" >&2; exit 2; }
                [ -e "$one" ] && { echo "homecloud-link: that name is taken" >&2; exit 4; }
                mkdir -- "$one" || exit 4
                echo "homecloud-link files-mkdir"
                ;;
            files-rename)
                if ! writable "$one" || ! writable "$two"; then
                    echo "homecloud-link: only what is under /home/root is renamed" >&2
                    exit 2
                fi
                [ -e "$one" ] || [ -L "$one" ] || { echo "homecloud-link: no such file" >&2; exit 4; }
                [ -e "$two" ] && { echo "homecloud-link: that name is taken" >&2; exit 4; }
                mv -- "$one" "$two" || exit 4
                echo "homecloud-link files-rename"
                ;;
            files-delete)
                # a file, a link or an empty folder: a folder with something in it is not deleted here
                writable "$one" || { echo "homecloud-link: only what is under /home/root is deleted" >&2; exit 2; }
                if [ -L "$one" ] || [ -f "$one" ]; then
                    rm -f -- "$one" || exit 4
                elif [ -d "$one" ]; then
                    rmdir -- "$one" 2>/dev/null || { echo "homecloud-link: the folder is not empty" >&2; exit 4; }
                else
                    echo "homecloud-link: no such file" >&2
                    exit 4
                fi
                echo "homecloud-link files-delete"
                ;;
        esac
        ;;
    backup-size)
        # how much a backup holds, and the room left, in KiB, read only
        used=$(du -sk /home/root/.local/share/remarkable/xochitl 2>/dev/null | awk '{ print $1 }')
        free=$(free_kb /home/root/)
        echo "homecloud-link backup-size used=${used:-0} free=${free:-0}"
        ;;
    backup)
        # the documents and the settings, as a tar on the standard output and nothing else; the interface keeps
        # running, and what it wrote is flushed first
        [ -d /home/root/.local/share/remarkable/xochitl ] || { echo "homecloud-link: the tablet has no documents folder" >&2; exit 4; }
        sync
        cd /home/root/ || exit 4
        set -- .local/share/remarkable/xochitl
        # the settings without their Wi-Fi networks, whose passphrases stay on the tablet: a copy beside the link's
        # files, sent under its own name, and removed again however the run ends
        if [ -f "$conf" ]; then
            send=/home/root/.homecloud/send
            mkdir -p "$send" && chmod 700 "$send" || exit 4
            upload_part=$send/xochitl.conf
            (umask 077 && awk '/^\[/ { skip = (tolower(substr($0, 2, length($0) - 2)) == "wifinetworks") } !skip' "$conf" >"$upload_part") || exit 4
            set -- "$@" .homecloud/send/xochitl.conf
        fi
        tar -cf - "$@"
        ;;
    restore)
        # a backup put back: the server sends a tar it checked, of the documents only, with the settings it held
        # as a copy for Settings (.homecloud/backup/xochitl.conf.<time>Z.0). Its size and sha256 are the arguments.
        # It is received whole into a file and checked before anything is unpacked, then unpacked into a folder
        # beside the documents while the interface runs. Only then is the interface stopped, under the guard, and
        # each document of the backup swapped in: its current files are moved aside into
        # .homecloud/replaced/<time>/ first (kept until the next put back), so a document is either the one from
        # before or the one from the backup, and the one from before can be taken back. A document made since stays.
        size_word "$arg" || { echo "homecloud-link: restore takes the size of what it is sent" >&2; exit 2; }
        case $want in
            "" | *[!0-9a-f]*) echo "homecloud-link: restore takes the sha256 of what it is sent" >&2; exit 2 ;;
        esac
        [ ${#want} -eq 64 ] || { echo "homecloud-link: restore takes the sha256 of what it is sent" >&2; exit 2; }
        docs_rel=.local/share/remarkable/xochitl
        work=/home/root/.homecloud/restore
        # a swap cut off is finished first; what is left of a put back cut off before its swap is removed: it was
        # never in the documents
        finish_swap
        rm -rf "$work"
        # the received file and the unpacked copy are both on /home at once
        free=$(free_kb /home/root/)
        need=$((arg * 2 / 1024 + 65536))
        if [ "${free:-0}" -lt "$need" ]; then
            echo "homecloud-link: the tablet has $((${free:-0} / 1024)) MB free and the backup needs $((need / 1024)) MB, so nothing was changed" >&2
            exit 4
        fi
        steady
        mkdir -p "$work/staged" /home/root/.homecloud/backup "$docs" && chmod 700 "$work" /home/root/.homecloud/backup || exit 4
        # the whole stream, at most its size, then its size and sum checked
        dd bs=65536 count=$((arg / 65536 + 1)) iflag=fullblock of="$work/stream.tar" 2>/dev/null
        got=$(sha256sum "$work/stream.tar" 2>/dev/null | cut -d' ' -f1)
        if [ "$(stat -c %s "$work/stream.tar" 2>/dev/null)" != "$arg" ] || [ "$got" != "$want" ]; then
            rm -rf "$work"
            echo "homecloud-link: the backup did not arrive whole, so nothing was changed" >&2
            exit 4
        fi
        if ! tar -xf "$work/stream.tar" -C "$work/staged"; then
            rm -rf "$work"
            echo "homecloud-link: the backup could not be unpacked, so nothing was changed" >&2
            exit 4
        fi
        rm -f "$work/stream.tar"
        # the settings' copy goes where Settings finds it; it is not the tablet's settings
        set +f
        for f in "$work/staged/.homecloud/backup/"xochitl.conf.*; do
            [ -f "$f" ] && mv -f "$f" /home/root/.homecloud/backup/
        done
        set -f
        replaced_folder || exit 4
        guard
        stop_ui
        if systemctl is-failed --quiet xochitl.service 2>/dev/null; then crashed=" crashed"; fi
        reset
        mkdir -p "$work/staged/$docs_rel"
        swap "$work/staged/$docs_rel" "$replaced"
        code=$swapped
        rm -rf "$work"
        # a put back that replaced nothing keeps no folder
        rmdir "$replaced" 2>/dev/null && replaced=
        sync
        if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
        started_ui
        started=$(loaded)
        echo "homecloud-link restore code=$code replaced=${replaced##*/} mods=$started$crashed"
        ;;
    replaced-list)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the folders of documents put backs replaced, newest first: name, documents, KB; "swap pending" when a put
        # back was cut off, which the next action that writes finishes
        echo "homecloud-link replaced"
        [ -f "$journal" ] && echo "swap pending"
        set +f
        for d in /home/root/.homecloud/replaced/*; do
            [ -d "$d" ] || continue
            n=0
            for m in "$d"/*.metadata; do [ -f "$m" ] && n=$((n + 1)); done
            echo "r ${d##*/} $n $(du -sk "$d" 2>/dev/null | cut -f1)"
        done | sort -r
        set -f
        ;;
    swap-finish)
        # a put back that was cut off, finished: the lock taken above does it
        echo "homecloud-link swap-finish done"
        ;;
    replaced-restore)
        # the documents a put back replaced, taken back: swapped in the same way, and the ones they replace now
        # kept in a folder of their own, so this can be taken back too
        case $arg in *[!0-9TZ.]* | "") echo "homecloud-link: not a folder of replaced documents" >&2; exit 2 ;; esac
        case $arg in [0-9]*T[0-9]*Z.[0-9]*) ;; *) echo "homecloud-link: not a folder of replaced documents" >&2; exit 2 ;; esac
        [ -z "$want" ] || { echo "homecloud-link: replaced-restore takes one folder" >&2; exit 2; }
        finish_swap
        from=/home/root/.homecloud/replaced/$arg
        [ -d "$from" ] || { echo "homecloud-link: no such folder of replaced documents" >&2; exit 4; }
        steady
        replaced_folder || exit 4
        guard
        stop_ui
        if systemctl is-failed --quiet xochitl.service 2>/dev/null; then crashed=" crashed"; fi
        reset
        swap "$from" "$replaced"
        code=$swapped
        rmdir "$from" 2>/dev/null
        rmdir "$replaced" 2>/dev/null && replaced=
        sync
        if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
        started_ui
        started=$(loaded)
        echo "homecloud-link replaced-restore code=$code replaced=${replaced##*/} mods=$started$crashed"
        ;;
    conf-read)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the tablet's settings (xochitl.conf), for the Config tool: "set SECTION KEY=VALUE" for each setting whose
        # section and name are plain words, "hidden SECTION KEY" for one that holds a secret (a token, a password,
        # an e-mail address, every key of [wifinetworks], a Qt @Variant or @ByteArray value, which can hold a Wi-Fi
        # passphrase), whose value is never said, and "copy NAME" for each copy kept before a change
        [ -f "$conf" ] || { echo "homecloud-link: the tablet has no xochitl.conf" >&2; exit 4; }
        echo "homecloud-link conf"
        awk '
            /^\[[A-Za-z0-9_]+\]$/ { s = substr($0, 2, length($0) - 2); next }
            /^\[/ { s = ""; next }
            s != "" && /^[A-Za-z0-9_]+=/ {
                k = $0; sub(/=.*/, "", k); v = substr($0, length(k) + 2)
                if (tolower(k) ~ /token|password|passphrase|secret|email|key/ || tolower(s) == "wifinetworks" || v ~ /^@(Variant|ByteArray)\(/) { print "hidden " s " " k; next }
                gsub(/[^ -~]/, "", v)
                print "set " s " " k "=" substr(v, 1, 300)
            }' "$conf"
        set +f
        for f in /home/root/.homecloud/backup/xochitl.conf.*; do [ -f "$f" ] && echo "copy ${f##*/}"; done
        set -f
        ;;
    conf-set | conf-restore)
        # one setting of xochitl.conf changed (conf-set SECTION KEY, the new value as the input's one line), or the
        # whole file put back from a copy (conf-restore NAME). A copy of the file is kept first. The interface keeps
        # its settings in memory and writes them on its way out, so the change is made while it is stopped, under
        # the guard, in what it wrote, and it reads it as it starts again. A secret is never set or shown here.
        [ -f "$conf" ] || { echo "homecloud-link: the tablet has no xochitl.conf" >&2; exit 4; }
        backups=/home/root/.homecloud/backup
        if [ "$action" = conf-set ]; then
            case "$arg$want" in
                *[!A-Za-z0-9_]* | "$arg" | "$want") echo "homecloud-link: not a setting" >&2; exit 2 ;;
            esac
            case $(echo "$want" | tr '[:upper:]' '[:lower:]') in
                *token* | *password* | *passphrase* | *secret* | *email* | *key*) echo "homecloud-link: that setting holds a secret, which the link does not change" >&2; exit 2 ;;
            esac
            if [ "$(echo "$arg" | tr '[:upper:]' '[:lower:]')" = wifinetworks ]; then
                echo "homecloud-link: that setting holds a secret, which the link does not change" >&2
                exit 2
            fi
            value=$(dd bs=512 count=1 2>/dev/null | head -n 1)
            if [ ${#value} -gt 300 ] || [ -n "$(printf '%s' "$value" | tr -d ' -~')" ]; then
                echo "homecloud-link: a value is one line of at most 300 plain characters" >&2
                exit 2
            fi
            # a value Qt reads as a typed one (@Variant, @ByteArray) is neither written nor replaced here
            case $value in @*)
                echo "homecloud-link: a value cannot start with @" >&2
                exit 2
                ;;
            esac
            # the settings other than this one, to check that nothing else changes
            others() { awk -v sec="$arg" -v key="$want" '/^\[/ { s = substr($0, 2, length($0) - 2) } s == sec && index($0, key "=") == 1 { next } { print }' "$1" | sha256sum; }
            current() { awk -v sec="$arg" -v key="$want" '/^\[/ { s = substr($0, 2, length($0) - 2) } s == sec && index($0, key "=") == 1 { print substr($0, length(key) + 2); exit }' "$1"; }
            setone() { VALUE="$value" awk -v sec="$arg" -v key="$want" '/^\[/ { s = substr($0, 2, length($0) - 2) } s == sec && index($0, key "=") == 1 { print key "=" ENVIRON["VALUE"]; next } { print }' "$1"; }
            awk -v sec="$arg" -v key="$want" '/^\[/ { s = substr($0, 2, length($0) - 2) } s == sec && index($0, key "=") == 1 { f = 1 } END { exit !f }' "$conf" ||
                { echo "homecloud-link: xochitl.conf has no such setting" >&2; exit 4; }
            case $(current "$conf") in @*)
                echo "homecloud-link: that setting holds a secret, which the link does not change" >&2
                exit 2
                ;;
            esac
        else
            case $arg in
                xochitl.conf.[0-9]*T[0-9]*Z.[0-9]*) ;;
                *) echo "homecloud-link: not a copy of xochitl.conf" >&2; exit 2 ;;
            esac
            case $arg in *[!A-Za-z0-9.]*) echo "homecloud-link: not a copy of xochitl.conf" >&2; exit 2 ;; esac
            if [ -n "$want" ] || [ ! -s "$backups/$arg" ] || ! grep -q '^\[General\]' "$backups/$arg"; then
                echo "homecloud-link: no such copy of xochitl.conf" >&2
                exit 4
            fi
        fi
        steady
        mkdir -p "$backups"
        chmod 700 "$backups"
        kept=$(copy_name "$backups")
        cp -p "$conf" "$kept" || { echo "homecloud-link: the copy of xochitl.conf could not be kept, so nothing was changed" >&2; exit 4; }
        chmod 600 "$kept"
        new="$conf.homecloud"
        guard
        stop_ui
        if systemctl is-failed --quiet xochitl.service 2>/dev/null; then crashed=" crashed"; fi
        reset
        failed=
        rm -f "$new"
        # the file as the interface wrote it on its way out, to put back when it does not run with the change
        before=$conf.homecloud-before
        cp -p "$conf" "$before" || { failed="xochitl.conf could not be kept as it was, so nothing was changed"; before=; }
        if [ -n "$failed" ]; then
            :
        elif [ "$action" = conf-set ]; then
            # in what the interface wrote on its way out: that one line, and nothing else
            setone "$conf" >"$new"
            if [ "$(others "$conf")" = "$(others "$new")" ] && [ "$(current "$new")" = "$value" ]; then
                sync
                mv -f "$new" "$conf"
            else
                rm -f "$new"
                failed="xochitl.conf did not come out as one changed line, so nothing was changed"
            fi
        else
            # the copy's settings with the current credentials: tokens, passwords, keys and Wi-Fi networks stay as
            # they are now, so an older copy does not undo a pairing
            awk '
                function secret(s, k) { return tolower(k) ~ /token|password|passphrase|secret|email|key/ || tolower(s) == "wifinetworks" }
                FNR == 1 { f++; s = "" }
                /^\[/ { s = substr($0, 2, length($0) - 2) }
                { k = ""; if ($0 !~ /^\[/ && index($0, "=") > 1) k = substr($0, 1, index($0, "=") - 1) }
                f == 1 { if (k != "" && secret(s, k)) { n++; ks[n] = s SUBSEP k; sec[n] = s; cur[s SUBSEP k] = $0 } next }
                f == 2 { if ($0 ~ /^\[/) seen[s] = 1; if (k != "") have[s SUBSEP k] = 1; next }
                /^\[/ { print; for (i = 1; i <= n; i++) if (sec[i] == s && !(ks[i] in have)) print cur[ks[i]]; next }
                k != "" && secret(s, k) { if ((s SUBSEP k) in cur) print cur[s SUBSEP k]; next }
                { print }
                END { for (i = 1; i <= n; i++) if (!(sec[i] in seen)) { if (!(sec[i] in hdr)) { print "[" sec[i] "]"; hdr[sec[i]] = 1 } print cur[ks[i]] } }
            ' "$conf" "$backups/$arg" "$backups/$arg" >"$new"
            if grep -q '^\[General\]' "$new" 2>/dev/null; then
                sync
                mv -f "$new" "$conf" || failed="the copy could not be put back"
            else
                rm -f "$new"
                failed="the copy could not be put back"
            fi
        fi
        sync
        if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
        started_ui
        started=$(loaded)
        # the interface runs steadily with the change, or the file as it was comes back and it starts again
        if [ -z "$failed" ] && ! settle ui; then
            stop_ui
            reset
            cp -p "$before" "$conf.homecloud" && sync && mv -f "$conf.homecloud" "$conf"
            sync
            if xovi; then "$mods" >/dev/null 2>&1; else systemctl start xochitl.service; fi
            started_ui
            started=$(loaded)
            failed="the interface did not run steadily with the change, so xochitl.conf was put back as it was"
        fi
        [ -n "$before" ] && rm -f "$before"
        prune_copies "$backups"
        if [ -n "$failed" ]; then
            echo "homecloud-link: $failed" >&2
            exit 4
        fi
        if [ "$action" = conf-set ]; then
            echo "homecloud-link conf-set backup=${kept##*/} mods=$started$crashed"
        else
            echo "homecloud-link conf-restore backup=${kept##*/} mods=$started$crashed"
        fi
        ;;
    system)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # what the tablet's system is doing, read only: nothing here writes, starts or stops anything, and the
        # updater's own scripts are not run (sourcing 09-swupdate-args writes swu_status). One line of name=value.
        clean() { tr -dc 'A-Za-z0-9./_-' | cut -c1-64; }
        os=$(sed -n 's/^IMG_VERSION=//p' /etc/os-release 2>/dev/null | tr -d '"' | clean)
        active=none; next=none
        if [ -x /usr/sbin/rootdev ]; then
            active=$(/usr/sbin/rootdev --active 2>/dev/null | clean)
            next=$(/usr/sbin/rootdev --next-boot 2>/dev/null | clean)
        fi
        pending=$(clean < /sys/devices/platform/lpgpr/swu_status 2>/dev/null)
        auto=on
        if grep -qi '^AutoUpdate=false' "$conf" 2>/dev/null; then auto=off; fi
        engine=$(systemctl is-active update-engine.service 2>/dev/null | clean)
        enabled=$(systemctl is-enabled update-engine.service 2>/dev/null | clean)
        # the hash table's head, as hex: the server reads the software it was built for from it
        head=
        if [ -f "$xovi/hashtab" ]; then
            head=$(dd if="$xovi/hashtab" bs=128 count=1 2>/dev/null | hexdump -v -e '1/1 "%02x"' 2>/dev/null | tr -dc '0-9a-f')
        fi
        running=none
        if p=$(pidof xochitl); then
            running=no
            grep -q xovi "/proc/$p/maps" 2>/dev/null && running=yes
        fi
        has() { if [ -e "$1" ]; then echo yes; else echo no; fi; }
        # the versions Vellum installed, where it keeps them (apk's database: P: name, V: version)
        db=/home/root/.vellum/lib/apk/db/installed
        ver() { [ -f "$db" ] && awk -v n="$1" '/^P:/ { p = substr($0, 3) } /^V:/ && p == n { print substr($0, 3); exit }' "$db" | clean; }
        vellumos=$(clean < /home/root/.vellum/state/osver 2>/dev/null)
        echo "homecloud-link system os=${os:-none} active=${active:-none} next=${next:-none} pending=${pending:-none}" \
            "autoupdate=$auto engine=${engine:-none} engineboot=${enabled:-none} mods=$running xovi=$(has /home/root/xovi/xovi.so)" \
            "xoviversion=$(ver xovi) qrr=$(has /home/root/xovi/extensions.d/qt-resource-rebuilder.so)" \
            "qrrversion=$(ver qt-resource-rebuilder) appload=$(has /home/root/xovi/extensions.d/appload.so)" \
            "apploadversion=$(ver appload) hashtab=$(has "$xovi/hashtab") vellum=$(has /home/root/.vellum/bin/vellum)" \
            "vellumversion=$(ver vellum) vellumos=${vellumos:-} hashtabhead=$head" \
            "converter=$(systemctl is-active rm-convert 2>/dev/null || true) webui=$(sed -n 's/^WebInterfaceEnabled=//p' "$conf" 2>/dev/null | head -n 1)" \
            "sleepscreen=$(if grep -q '^SleepScreenPath=.' "$conf" 2>/dev/null; then echo custom; else echo default; fi)" \
            "tailscale=$(ts_up)"
        ;;
    pieces)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # Tailscale: the link's own by its version (+repair where the hook that starts it at boot is gone), Vellum's
        # by its unit, or none (nobuild on a board without a pinned archive)
        ts_said() {
            if [ -x "$ts/bin/tailscaled" ]; then
                v=$(tr -dc '0-9.' <"$ts/version" 2>/dev/null)
                { [ -f "$tshook" ] && [ -f "$etc_units/$tsunit" ]; } || v="${v:-unknown}+repair"
                echo "${v:-unknown}"
            elif grep -qs '^ExecStart=/home/root/.vellum/bin/tailscaled ' /etc/systemd/system/tailscaled.service; then
                echo vellum
            else
                case $(uname -m) in aarch64 | armv7l) echo none ;; *) echo nobuild ;; esac
            fi
        }
        # what is installed of each piece the link puts on the tablet, as name=value: the sha256 of its main file,
        # triple-tap's version while its service is enabled, each Rust tool's version from its status line, or none
        sum() { if [ -f "$1" ]; then sha256sum "$1" | cut -d' ' -f1; else echo none; fi; }
        v=$(tr -dc 'A-Za-z0-9.-' < "$tripletap/version.txt" 2>/dev/null)
        systemctl is-enabled --quiet xovi-tripletap.service 2>/dev/null || v=
        echo "homecloud-link pieces homecloud=$(sum "$xovi/homecloud-3.29.qmd") pairing=$(sum "$xovi/pairing-3.29.qmd")" \
            "rmobsidian=$(sum "$xovi/rmobsidian-3.29.qmd") rmpaprika=$(sum "$appload/rmpaprika/manifest.json")" \
            "sidebar=$(sum "$xovi/rmpaprika-sidebar-3.29.qmd") installer=$(sum "$proxy") tripletap=${v:-none}" \
            "converter=$(sum /home/root/rm-convert/rm-convert)" \
            "proxyrs=$(if rs_proxy; then rs_said "$proxy_rs" rmfakecloud-proxy; else echo none; fi)" \
            "tripletaprs=$(if rs_tripletap; then rs_said "$tripletap_rs" xovi-tripletap; else echo none; fi)" \
            "keepawake=$(if [ -x "$keepawake_bin" ]; then rs_said "$keepawake_bin" rmkeepawake; elif [ "$(uname -m)" != aarch64 ]; then echo nobuild; else echo none; fi)" \
            "tailscale=$(ts_said)" \
            "agent=$(if agent_ok; then cat "$agent.sha256"; elif [ -e "$agent" ]; then echo broken; else echo none; fi)"
        ;;
    configs)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # each client's config.qml as the tablet has it, for the server to check against what it accepts: the address
        # and the sha256 of the token, never the token itself; "none" for one that is not there. Read only.
        said="homecloud-link configs"
        for c in homecloud rmobsidian rmpaprika; do
            f=/home/root/.config/$c/config.qml
            if [ -f "$f" ]; then
                url=$(sed -n 's/^[[:space:]]*property string url:[[:space:]]*"\([^"]*\)".*/\1/p' "$f" | head -n 1 | tr -dc 'A-Za-z0-9.:/_~%-' | cut -c1-200)
                tok=$(sed -n 's/^[[:space:]]*property string token:[[:space:]]*"\([^"]*\)".*/\1/p' "$f" | head -n 1)
                sum=none
                [ -n "$tok" ] && sum=$(printf '%s' "$tok" | sha256sum | cut -d' ' -f1)
                said="$said $c=${url:-none},$sum"
            else
                said="$said $c=none"
            fi
        done
        echo "$said"
        ;;
    vellum-state)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        vmoved
        # what Vellum has installed, read from its files without running it (every vellum call may add or remove its
        # virtual packages first): one head line, then the packages, the world file, and each file a package owns
        # with the sha1 it has now, for the server to see a changed one. Starts nothing, and writes nothing but the move,
        # once, of the Vellum unit's files out of Vellum's folder (vmoved), so the read finds them where they are now.
        if [ ! -x "$vellum/bin/vellum" ]; then
            echo "homecloud-link vellum-state present=no"
            exit 0
        fi
        os=$(sed -n 's/^IMG_VERSION="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' /etc/os-release)
        osver=$(tr -dc 'A-Za-z0-9.+-' <"$vellum/state/osver" 2>/dev/null)
        machine=$(tr -d '\000' </sys/devices/soc0/machine 2>/dev/null | tr ' ' '_' | tr -dc 'A-Za-z0-9._-')
        reenable=unneeded
        if [ -n "$(ls -A "$vellum/hooks/post-os-upgrade" 2>/dev/null)" ]; then
            if [ -e /etc/vellum/reenabled ]; then reenable=ok; else reenable=needed; fi
        fi
        # the mods were set up for another OS than the one that runs
        stale=no
        [ -n "$os" ] && [ -n "$osver" ] && [ "$os" != "$osver" ] && stale=yes
        echo "homecloud-link vellum-state present=yes os=$os osver=$osver arch=$(uname -m) machine=$machine reenable=$reenable stale=$stale"
        # where Vellum fetches from, in order, and its keys: of each, the sha256 of the key's body alone, so the bytes
        # of a private key never leave the tablet
        sed -n 's/^[[:space:]]*\([^#[:space:]][^[:space:]]*\).*$/repo \1/p' "$vellum/etc/apk/repositories" 2>/dev/null
        # (the dispatcher runs with set -f, so the folder is searched, not globbed; a link is not a file here)
        find "$vellum/etc/apk/keys" -maxdepth 1 -type f 2>/dev/null | sort | while read -r k; do
            echo "key $(basename "$k" | tr -dc 'A-Za-z0-9._-') $(sed '/^-----/d' "$k" | tr -d '\r\n ' | sha256sum | cut -d' ' -f1)"
        done
        echo "snapshot $(tr -dc '[:lower:]' <"$snap.state" 2>/dev/null || echo none)"
        starts_line
        db=$vellum/lib/apk/db/installed
        awk '/^P:/ { p = substr($0, 3) } /^V:/ { print "installed " p " " substr($0, 3) }' "$db" 2>/dev/null
        sed -n 's/^\(..*\)$/world \1/p' "$vellum/etc/apk/world" 2>/dev/null
        # apk keeps each file as its folder (F:), its name (R:) and its checksum (Z:Q1 and the sha1 in base64)
        awk '/^P:/ { p = substr($0, 3) } /^F:/ { d = substr($0, 3) } /^R:/ { r = substr($0, 3) }
            /^Z:/ && r != "" { print p " " substr($0, 3) " /" d "/" r; r = "" }' "$db" 2>/dev/null |
            while read -r name z path; do
                [ -L "$path" ] && continue
                sum=missing
                [ -f "$path" ] && sum=$(sha1sum "$path" | cut -d' ' -f1)
                echo "file $name $z $sum $path"
            done
        ;;
    vellum-add | vellum-del | vellum-upgrade | vellum-reenable | vellum-uninstall | vellum-install)
        # one Vellum action on one package, or upgrade all; Vellum's own output passes through, and the last line
        # says its exit code, the interface after it and whether it was taken back. From dispatcher 59 also: the
        # system partition's mods set up again after an OS update (vellum-reenable, then its status), and Vellum taken
        # off, with its packages (vellum-uninstall all) or keeping them (keep). Add and upgrade may name the version
        # the server planned. Every word was checked before the lock.
        v=$vellum/bin/vellum
        vmoved
        if [ "$action" = vellum-install ]; then
            # only onto a tablet without Vellum, whose folder is gone too; the installer is a bash script
            [ ! -e "$vellum" ] || { echo "homecloud-link: Vellum is installed" >&2; exit 6; }
            command -v bash >/dev/null 2>&1 || { echo "homecloud-link: the tablet has no bash for Vellum's installer" >&2; exit 2; }
        else
            [ -x "$v" ] || { echo "homecloud-link: Vellum is not installed" >&2; exit 6; }
        fi
        installed() { awk '/^P:/ { p = substr($0, 3) } /^V:/ { print p " " substr($0, 3) }' "$vellum/lib/apk/db/installed" 2>/dev/null; }
        if [ -z "$worker" ]; then
            steady
            # a run a dropped link left going is still Vellum's
            if systemctl is-active --quiet "$vunit.service" 2>/dev/null || systemctl is-active --quiet "$vunit-run.service" 2>/dev/null; then
                echo "homecloud-link: another Vellum action runs" >&2
                exit 5
            fi
            # an action may start the interface twice (after Vellum, and after taking it back), and one start stays for a
            # crash restart; without a journal to read, the link's own notes count alone, and it says so
            journalctl -q -n 0 >/dev/null 2>&1 || echo "homecloud-link: the journal cannot be read; the interface's starts are counted from the link's notes alone" >&2
            if [ "$(recent)" -ge 2 ]; then
                echo "homecloud-link: the interface was started $(recent) times in the last 10 minutes; try again later" >&2
                starts_line
                exit 4
            fi
            mkdir -p "$vstate"
            # the installer arrives whole and pinned before anything runs; the unit gets no input of its own
            if [ "$action" = vellum-install ]; then
                receive "$vboot" 65536 "$vboot_sum"
                mv -f "$vboot.homecloud" "$vboot"
            fi
            : >"$vlog"
            rm -f "$vcode"
            # the whole action in its own unit, this script in it, which takes the lock over from this run: this run
            # only waits for it and passes on what it said
            systemd-run --unit="$vunit" --collect --wait --quiet -p StandardInput=null -p "StandardOutput=append:$vlog" \
                -p "StandardError=append:$vlog" -p "RuntimeMaxSec=$vtotal" --setenv=PATH="/usr/sbin:/usr/bin:/sbin:/bin" \
                --setenv=SSH_ORIGINAL_COMMAND="$action $arg $want" --setenv=HOMECLOUD_PARENT="$(me)" \
                /bin/sh "$0" --vellum-unit >/dev/null 2>&1
            cat "$vlog"
            if ! grep -q '^homecloud-link vellum ' "$vlog"; then
                echo "homecloud-link: the Vellum unit ended without saying how" >&2
                exit 4
            fi
            exit 0
        fi
        # from here on this is the unit: it holds the lock and the guard until it ends, whatever becomes of the link
        guard
        # each start of the interface: none that would be the 5th in 10 minutes
        ui_on() {
            room || { echo "homecloud-link: the interface was started $(recent) times in the last 10 minutes; it is not started again now, so a crash restart stays possible: start it from the tablet's page in 10 minutes" >&2; return 1; }
            noted
            if [ "${1:-}" = plain ] || ! xovi; then systemctl start xochitl.service; else "$mods" >/dev/null 2>&1; fi
        }
        # the starts systemd or a recipe's hook made while Vellum ran: its restarts, or another start time
        when() { systemctl show -p ActiveEnterTimestampMonotonic --value xochitl.service 2>/dev/null; }
        restarts() { n=$(systemctl show -p NRestarts --value xochitl.service 2>/dev/null); echo "${n:-0}"; }
        seen=$(when)
        crashes=$(restarts)
        # whether the interface ran with the mods before the action: one that ran without them (a stock interface, or
        # the first install of xovi's extensions) does not load what Vellum adds until its next start, so then it is
        # judged alone
        modsin=no
        p=$(pidof xochitl) && grep -q xovi "/proc/$p/maps" 2>/dev/null && modsin=yes
        look() {
            now=$(when)
            c=$(restarts)
            if [ "$c" -gt "$crashes" ] 2>/dev/null; then
                while [ "$crashes" -lt "$c" ]; do noted; crashes=$((crashes + 1)); done
            elif [ "$now" != "$seen" ]; then
                noted
            fi
            seen=$now
            crashes=$c
        }
        # Vellum in a unit of its own, with its limits, its own folder first on its PATH and no input
        vel() {
            rm -f "$vstep"
            : >"$vstep.running"
            systemd-run --unit="$vunit-run" --collect --wait --quiet -p StandardInput=null -p "StandardOutput=append:$vlog" \
                -p "StandardError=append:$vlog" -p "RuntimeMaxSec=$vtime" -p "MemoryMax=$vmem" \
                --setenv=PATH="$vellum/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
                /bin/sh -c '"$0" "$@"; echo $? >"'"$vstep"'"' "$v" "$@" >/dev/null 2>&1
            rm -f "$vstep.running"
            look
            c=$(tr -dc 0-9 <"$vstep" 2>/dev/null)
            [ -n "$c" ] || echo "homecloud-link: vellum $1 was ended at its time or memory limit"
            return "${c:-1}"
        }
        # Vellum's installer in a unit of its own, with the same limits and no input; it writes Vellum's folder and two
        # lines of /home/root/.bashrc, and starts nothing
        boot() {
            rm -f "$vstep"
            : >"$vstep.running"
            systemd-run --unit="$vunit-run" --collect --wait --quiet -p StandardInput=null -p "StandardOutput=append:$vlog" \
                -p "StandardError=append:$vlog" -p "RuntimeMaxSec=$vtime" -p "MemoryMax=$vmem" \
                --setenv=PATH="/usr/sbin:/usr/bin:/sbin:/bin" --setenv=HOME=/home/root \
                /bin/sh -c 'bash "$0"; echo $? >"'"$vstep"'"' "$vboot" >/dev/null 2>&1
            rm -f "$vstep.running" "$vboot"
            look
            c=$(tr -dc 0-9 <"$vstep" 2>/dev/null)
            [ -n "$c" ] || echo "homecloud-link: Vellum's installer was ended at its time or memory limit"
            return "${c:-1}"
        }
        # what Vellum had, back: the world as it was and every package at the version it had, then checked against
        # what was kept; it fails when any of that fails
        take_back() {
            ok=1
            cp "$snap.world" "$vellum/etc/apk/world" || ok=
            vel fix || ok=
            pins=
            while read -r name was; do
                [ "$(installed | awk -v n="$name" '$1 == n { print $2; exit }')" = "$was" ] || pins="$pins $name=$was"
            done <"$snap.installed"
            # the pins are names and versions as Vellum's database has them, split on purpose into one word each
            # shellcheck disable=SC2086
            if [ -n "$pins" ]; then vel add $pins || ok=; fi
            cp "$snap.world" "$vellum/etc/apk/world" || ok=
            [ "$(installed | sort)" = "$(sort "$snap.installed")" ] || ok=
            [ "$(cat "$vellum/etc/apk/world" 2>/dev/null)" = "$(cat "$snap.world")" ] || ok=
            if [ -n "$ok" ]; then echo restored >"$snap.state"; else echo failed >"$snap.state"; fi
            sync
            [ -n "$ok" ]
        }
        # the interface without the mods after a take back, judged alone
        plain_ui() {
            stop_ui
            if ui_on plain; then
                started_ui
                if settle ui; then ui=restored; else ui=down; fi
            else
                started_ui
                ui=held
            fi
        }
        ui=running
        back=none
        code=0
        # an earlier action that did not finish (a power cut, a unit ended at its limit), or whose take back failed,
        # is taken back first, from what it kept, before anything overwrites that
        case $(cat "$snap.state" 2>/dev/null) in
            kept | failed)
                if [ "$action" != vellum-uninstall ] && [ "$action" != vellum-install ]; then
                    echo "homecloud-link: an earlier Vellum action did not finish; it is taken back first"
                    if take_back; then
                        back=earlier
                    else
                        echo "homecloud-link: the earlier action could not be taken back; nothing else runs" >&2
                        # an interface that runs is left as it is; one that does not is started without the mods
                        if systemctl is-active --quiet xochitl.service 2>/dev/null; then ui=running; else plain_ui; fi
                        echo 4 >"$vcode"
                        echo "homecloud-link vellum $action $arg code=4 ui=$ui back=failed"
                        exit 0
                    fi
                fi
                ;;
        esac
        # what Vellum has now, kept to take the action back, and noted as kept until the action ends; an install has
        # nothing to keep (Vellum's installer removes what it made when it fails)
        if [ "$action" = vellum-install ]; then
            :
        elif cp "$vellum/etc/apk/world" "$snap.world.new" 2>/dev/null && installed >"$snap.installed.new" &&
            mv -f "$snap.world.new" "$snap.world" && mv -f "$snap.installed.new" "$snap.installed"; then
            echo kept >"$snap.state"
            sync
        else
            echo "homecloud-link: what Vellum has could not be kept, so nothing changes" >&2
            echo 4 >"$vcode"
            echo "homecloud-link vellum $action $arg code=4 ui=$ui back=$back"
            exit 0
        fi
        case $action in
            vellum-add)
                vel update || echo "homecloud-link: vellum update failed; adding from the index it has"
                vel add "$arg"
                code=$?
                ;;
            vellum-del)
                # one or more names, given apart (word splitting with globbing off, each name checked before the lock)
                # shellcheck disable=SC2046
                vel del $(echo "$arg" | tr ',' ' ')
                code=$?
                ;;
            vellum-upgrade)
                vel update || echo "homecloud-link: vellum update failed; upgrading from the index it has"
                if [ "$arg" = all ]; then vel upgrade -y; else vel upgrade -y "$arg"; fi
                code=$?
                ;;
            vellum-reenable)
                vel reenable
                code=$?
                # only the status says how it went: reenable itself always ends with 0; its last line is in the log
                vel reenable status
                echo "homecloud-link reenable $(tail -n 1 "$vlog" | tr -dc '[:lower:]')"
                ;;
            vellum-uninstall)
                if [ "$arg" = all ]; then vel self uninstall --all -y; else vel self uninstall -y; fi
                code=$?
                ;;
            vellum-install)
                boot
                code=$?
                ;;
        esac
        # the interface runs again: a hook that stopped it does not leave it down; starting counts as running
        now=$(systemctl is-active xochitl.service 2>/dev/null)
        if [ "$now" != active ] && [ "$now" != activating ] && [ "$now" != reloading ]; then
            if ui_on; then
                ui=started
                systemctl is-active --quiet xochitl.service 2>/dev/null || ui=down
            else
                ui=held
            fi
        fi
        # add, upgrade and del are taken back when Vellum failed, installed another version than planned, or left an
        # interface that does not settle
        case $action in
            vellum-add | vellum-del | vellum-upgrade)
                undo=
                if [ "$code" != 0 ]; then
                    echo "homecloud-link: vellum ended with $code; $action $arg is taken back" >&2
                    undo=1
                elif [ -n "$want" ]; then
                    got=$(installed | awk -v n="$arg" '$1 == n { print $2; exit }')
                    if [ "$got" != "$want" ]; then
                        echo "homecloud-link: Vellum installed $arg ${got:-nothing}, not $want" >&2
                        code=7
                        undo=1
                    fi
                fi
                # an interface that was not started again and ran without the mods is judged alone: what Vellum added
                # loads at its next start
                judge=
                [ "$modsin" = no ] && [ "$ui" = running ] && judge=ui
                if [ -z "$undo" ] && { [ "$ui" = held ] || ! settle "$judge"; }; then
                    echo "homecloud-link: the interface did not settle after $action $arg; it is taken back" >&2
                    code=7
                    undo=1
                fi
                if [ -n "$undo" ]; then
                    if take_back; then back=taken; else back=failed; [ "$code" = 0 ] && code=7; fi
                    plain_ui
                else
                    echo ended >"$snap.state"
                fi
                ;;
            vellum-reenable)
                echo ended >"$snap.state"
                ;;
            vellum-install)
                # a take back kept from a Vellum that is gone would put the next action's world onto the new one
                [ "$code" = 0 ] && rm -f "$snap.state" "$snap.world" "$snap.installed"
                ;;
            vellum-uninstall)
                # what was kept stays until Vellum is gone
                if [ "$code" = 0 ]; then rm -f "$snap.state" "$snap.world" "$snap.installed"; else echo ended >"$snap.state"; fi
                ;;
        esac
        # the one reset of the interface's start counter, once the action is over and the interface runs and has
        # settled, still under the guard: a later crash of the interface then finds the counter as the link leaves it
        case $ui in running | started | restored) systemctl reset-failed xochitl.service 2>/dev/null; : >"$starts" ;; esac
        sync
        echo "$code" >"$vcode"
        echo "homecloud-link vellum $action $arg code=$code ui=$ui back=$back"
        ;;
    vellum-log)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        vmoved
        # the last Vellum run's output and whether it still goes, for a server whose reading ended before it did; it
        # writes nothing but the move, once, of the Vellum unit's files out of Vellum's folder (vmoved)
        running=no
        systemctl is-active --quiet "$vunit.service" 2>/dev/null && running=yes
        tail -n 200 "$vlog" 2>/dev/null
        code=$(tr -dc 0-9 <"$vcode" 2>/dev/null)
        echo "homecloud-link vellum-log running=$running code=${code:-none}"
        ;;
    clients)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # the sha256 of each integration's main file on the tablet, or none: rMObsidian's menu entry, rMPaprika's app
        # and its sidebar entry
        said="homecloud-link clients"
        for f in "$xovi/rmobsidian-3.29.qmd" "$appload/rmpaprika/manifest.json" "$xovi/rmpaprika-sidebar-3.29.qmd"; do
            if [ -f "$f" ]; then said="$said $(sha256sum "$f" | cut -d' ' -f1)"; else said="$said none"; fi
        done
        echo "$said"
        ;;
    guard)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # whether masks of the units that reboot the tablet were left behind: none, cleared just now, or held by a run
        # still going
        if [ -f "$owner.cleared" ]; then
            rm -f "$owner.cleared"
            left=cleared
        fi
        echo "homecloud-link guard $left"
        ;;
    facts)
        # handed to the link's agent while it is whole (dispatcher 83); answered here otherwise, so the health check
        # never waits for it
        agent_ok && hand_off "$@"
        # what the server's readiness and health check read, in one line, beside anything and with no lock: the
        # tablet's own battery and whether it charges, its clock, the room under /home/root in KB, and the
        # interface's starts in this boot's last 10 minutes (a restart starts the count again, as systemd's does)
        boot_only=-b
        n=$(recent)
        c=0
        [ "$n" -lt 2 ] || c=$(clear_in)
        [ "$n" -lt 2 ] || [ "$c" -ge 1 ] || c=1
        b=$(power | tr ' ' /)
        echo "homecloud-link facts battery=${b:-none} clock=$(date +%s) home-free=$(free_kb /home/root/) starts=$n clear-in=$c"
        ;;
    steady)
        # read-only: handed to the link's agent while it is whole (dispatcher 86), answered here otherwise
        agent_ok && hand_off "$@"
        # whether the interface runs without failing by itself, so the link may start it
        steady
        echo "homecloud-link steady"
        ;;
    trial)
        # an install tried on software it was not tested on: begin keeps what it replaces; restart (or verify, after
        # an action that restarted the interface itself) checks that the interface runs with the mods for 15 seconds,
        # and when it does not, puts the kept files back and starts it again. All of it guarded, in this one run.
        case $arg in
            begin)
                # a trial left open by a run that stopped on its way is put back first
                [ -f "$trial/open" ] && putback
                rm -rf "$trial"
                mkdir -p "$trial" && chmod 700 "$trial" && : > "$trial/list" && echo "$boot" > "$trial/open" || exit 4
                echo "homecloud-link trial begun"
                ;;
            restart | verify)
                [ -f "$trial/open" ] || { echo "homecloud-link: no trial is open" >&2; exit 4; }
                if [ "$arg" = restart ]; then
                    steady
                    start_ui
                else
                    guard
                fi
                if settle; then
                    rm -rf "$trial"
                    echo "homecloud-link trial worked $(loaded)$crashed"
                else
                    putback
                    rm -rf "$trial"
                    start_ui
                    if settle; then
                        echo "homecloud-link trial putback $(loaded)$crashed"
                    else
                        echo "homecloud-link trial putback-failing $(loaded)$crashed"
                    fi
                fi
                ;;
            *) echo "homecloud-link: trial takes begin, restart or verify" >&2; exit 2 ;;
        esac
        ;;
    stock)
        # the interface without the mods: xovi's own stock start, or the plain one without xovi; under the guard, its
        # start limit reset first, as every start of the link
        steady
        guard
        stop_ui
        reset
        if [ -x /home/root/xovi/stock ]; then /home/root/xovi/stock </dev/null >/dev/null 2>&1; else systemctl start xochitl.service; fi
        started_ui
        ui=running
        systemctl is-active --quiet xochitl.service 2>/dev/null || ui=down
        echo "homecloud-link stock $ui"
        ;;
    hashtab-rebuild | xovi-debug)
        # qt-resource-rebuilder's hash table built again for the software that runs (the tablet asks for its passcode
        # while it builds), or xovi's debug start for 30 seconds: the interface is stopped for it, its output passes
        # through (the last 50 or 200 lines), it reads no input, and then the interface starts with the mods
        if [ "$action" = hashtab-rebuild ]; then tool=/home/root/xovi/rebuild_hashtable limit=900 lines=50; else tool=/home/root/xovi/debug limit=30 lines=200; fi
        [ -x "$tool" ] || { echo "homecloud-link: the tablet has no ${tool##*/}" >&2; exit 6; }
        steady
        guard
        stop_ui
        reset
        out=/home/root/.homecloud/$action.log
        mkdir -p /home/root/.homecloud
        timeout "$limit" "$tool" </dev/null >"$out" 2>&1
        code=$?
        tail -n "$lines" "$out"
        rm -f "$out"
        start_ui
        echo "homecloud-link $action code=$code $(loaded)$crashed"
        ;;
    sleep-screen)
        # the picture the tablet shows asleep: a PNG of at most 8 MiB from the input, with the sha256 given, kept in
        # /home/root/.homecloud and named by SleepScreenPath under [General] of xochitl.conf; reset takes the line
        # and the picture away. A copy of xochitl.conf is kept first, and the line changes while the interface is
        # stopped, as it keeps its settings in memory.
        picture=/home/root/.homecloud/sleep-screen.png
        grep -q '^\[General\]$' "$conf" 2>/dev/null || { echo "homecloud-link: xochitl.conf has no [General] section" >&2; exit 4; }
        steady
        mkdir -p /home/root/.homecloud/backup
        if [ "$arg" != reset ]; then
            receive "$picture" 8388608 "$arg"
            if [ "$(dd if="$picture.homecloud" bs=8 count=1 2>/dev/null | hexdump -v -e '1/1 "%02x"' 2>/dev/null | tr -dc '0-9a-f')" != 89504e470d0a1a0a ]; then
                rm -f "$picture.homecloud"
                echo "homecloud-link: that is not a PNG" >&2
                exit 4
            fi
            value=$picture
        else
            value=
        fi
        kept=$(copy_name /home/root/.homecloud/backup)
        if ! cp -p "$conf" "$kept"; then
            rm -f "$picture.homecloud"
            echo "homecloud-link: the copy of xochitl.conf could not be kept, so nothing was changed" >&2
            exit 4
        fi
        chmod 600 "$kept"
        prune_copies /home/root/.homecloud/backup
        guard
        stop_ui
        reset
        # the line under [General]: replaced, added at the section's end, or taken away for reset
        awk -v v="$value" '
            /^\[/ { if (general && !done && v != "") { print "SleepScreenPath=" v; done = 1 } general = ($0 == "[General]") }
            general && /^SleepScreenPath=/ { if (!done && v != "") print "SleepScreenPath=" v; done = 1; next }
            { print }
            END { if (general && !done && v != "") print "SleepScreenPath=" v }
        ' "$conf" >"$conf.homecloud"
        # nothing but that one line may differ; the new picture takes the old one's place only with the line, the
        # old one kept until the settings are written
        changed=no
        moved=no
        rm -f "$picture.before"
        if [ "$(grep -v '^SleepScreenPath=' "$conf" | sha256sum)" = "$(grep -v '^SleepScreenPath=' "$conf.homecloud" | sha256sum)" ] && sync; then
            if [ -z "$value" ] || { { [ ! -f "$picture" ] || cp -p "$picture" "$picture.before"; } && mv -f "$picture.homecloud" "$picture" && moved=yes; }; then
                mv -f "$conf.homecloud" "$conf" && changed=yes
                sync
            fi
        fi
        if [ "$changed" = yes ]; then
            [ -z "$value" ] && rm -f "$picture"
        else
            rm -f "$conf.homecloud" "$picture.homecloud"
            # the picture as it was: the old one back, or none when there was none
            if [ "$moved" = yes ]; then
                if [ -f "$picture.before" ]; then mv -f "$picture.before" "$picture"; else rm -f "$picture"; fi
            fi
        fi
        rm -f "$picture.before"
        start_ui
        [ "$changed" = yes ] || { echo "homecloud-link: xochitl.conf did not come out as one changed line, so it stays as it was" >&2; exit 4; }
        echo "homecloud-link sleep-screen ${value:-reset} $(loaded)$crashed"
        ;;
    unpair)
        # the tablet unpaired on this server: the devicetoken and usertoken lines of xochitl.conf taken away, so it
        # shows itself as not paired; their values are never read or said. A copy of the file is kept first, and the
        # lines go while the interface is stopped, as it keeps its settings in memory. A tablet that holds neither is
        # left as it is, its interface not restarted.
        [ -f "$conf" ] || { echo "homecloud-link: the tablet has no xochitl.conf" >&2; exit 4; }
        if ! grep -Eq '^(devicetoken|usertoken)=.' "$conf"; then
            echo "homecloud-link unpaired already"
        else
            steady
            mkdir -p /home/root/.homecloud/backup
            kept=$(copy_name /home/root/.homecloud/backup)
            cp -p "$conf" "$kept" || { echo "homecloud-link: the copy of xochitl.conf could not be kept, so nothing was changed" >&2; exit 4; }
            chmod 600 "$kept"
            prune_copies /home/root/.homecloud/backup
            guard
            stop_ui
            reset
            # every other line as it was, the file whole before it takes the old one's place
            changed=no
            if cp -p "$conf" "$conf.homecloud" && grep -Ev '^(devicetoken|usertoken)=' "$conf" >"$conf.homecloud" &&
                [ "$(grep -c '' "$conf.homecloud")" = "$(grep -Evc '^(devicetoken|usertoken)=' "$conf")" ] && sync; then
                mv -f "$conf.homecloud" "$conf" && changed=yes
                sync
            fi
            [ "$changed" = yes ] || rm -f "$conf.homecloud"
            start_ui
            [ "$changed" = yes ] || { echo "homecloud-link: xochitl.conf could not be written, so it stays as it was" >&2; exit 4; }
            echo "homecloud-link unpaired $(loaded)$crashed"
        fi
        ;;
    restart)
        # the interface restarts, through xovi's start when xovi is there, so the mods load
        steady
        start_ui
        echo "homecloud-link restarted $(loaded)$crashed"
        ;;
    unlink)
        # takes this key off the tablet; the dispatcher goes too when no other server's key uses it
        # the other keys must arrive whole: a write cut short (a full /home) leaves the old file as it is
        if [ -f "$keys" ]; then
            grep -v " $tag\$" "$keys" > "$keys.homecloud"
            kept=$?
            all=$(grep -c '' "$keys")
            ours=$(grep -c " $tag\$" "$keys")
            have=$(grep -c '' "$keys.homecloud" 2>/dev/null)
            if [ "$kept" -gt 1 ] || [ "$have" != "$((all - ours))" ] || ! chmod 600 "$keys.homecloud" || ! sync; then
                rm -f "$keys.homecloud"
                echo "homecloud-link: the other keys could not be written whole, so authorized_keys stays as it was" >&2
                exit 4
            fi
            mv "$keys.homecloud" "$keys" || exit 4
        fi
        # the cloud patches' token is this server's: it goes with the key
        rm -f /home/root/.config/homecloud/config.qml
        # with it the agent and the script kept before the last one (from dispatcher 83)
        grep -q 'command="/home/root/.homecloud/link.sh ' "$keys" 2>/dev/null ||
            { rm -f /home/root/.homecloud/link.sh /home/root/.homecloud/link.sh.prev; rm -rf "${agent%/*}"; }
        echo "homecloud-link unlinked"
        ;;
    link-keys)
        # the other link keys in authorized_keys, by their tags' ids: each line whose last word is a link tag
        # (rmfakecloud-link-<id>) other than this key's, at most 16. Nothing else of the file is said.
        others=
        if [ -f "$keys" ]; then
            others=$(awk -v me="$tag" '{ t = $NF } t ~ /^rmfakecloud-link-[A-Za-z0-9-]+$/ && length(t) <= 81 && t != me { print substr(t, 18) }' "$keys" |
                sort -u | head -n 16 | tr '\n' ' ')
        fi
        echo "homecloud-link link-keys ${others% }"
        ;;
    link-keys-drop)
        # the lines of the link keys named by their tags' ids taken out of authorized_keys: a line goes only when its
        # last word is one of those tags, never this key's own, and every other line stays as it was. The file is
        # written whole before it takes the old one's place, or stays as it was.
        if [ ! -f "$keys" ]; then
            echo "homecloud-link link-keys-drop 0"
            exit 0
        fi
        named() { awk -v ids=",$arg," -v me="$tag" -v want="$1" '{ t = $NF; hit = t ~ /^rmfakecloud-link-[A-Za-z0-9-]+$/ && t != me && index(ids, "," substr(t, 18) ",") > 0 }
            want == "count" { n += hit } want == "keep" && !hit { print } END { if (want == "count") print n + 0 }' "$keys"; }
        gone=$(named count)
        all=$(grep -c '' "$keys")
        named keep > "$keys.homecloud"
        have=$(grep -c '' "$keys.homecloud" 2>/dev/null)
        if [ "$have" != "$((all - gone))" ] || ! grep -q " $tag\$" "$keys.homecloud" || ! chmod 600 "$keys.homecloud" || ! sync; then
            rm -f "$keys.homecloud"
            echo "homecloud-link: the other keys could not be written whole, so authorized_keys stays as it was" >&2
            exit 4
        fi
        mv "$keys.homecloud" "$keys" || exit 4
        echo "homecloud-link link-keys-drop $gone"
        ;;
    *)
        echo "homecloud-link: not an action of the link" >&2
        exit 2
        ;;
esac
