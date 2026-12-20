#!/bin/sh
# Sets up a reMarkable for this server, on the reMarkable, over SSH. The web ui's Devices page, "Add a tablet", shows
# the commands that copy it over and run it:
#
#   sh rmfakecloud-rs-setup.sh [--upstream URL] [CODE]     set up: patches, the cloud proxy, the pairing code
#   sh rmfakecloud-rs-setup.sh --repair [--upstream URL]   after a software update: the cloud proxy only
#   --plan                                            print what it would write, and write nothing
#   --yes                                             write without asking, only under /home/root
#
# Every write is printed first and done only after "y". With --yes it is done without asking, and only when it is
# under /home/root: the cloud proxy's installer, which writes system files, is then left for a run that asks. With
# --plan or --yes it sets up the cloud only (the patches, the proxy and the code), nothing of an integration. It writes under /home/root, and runs the cloud proxy's own
# installer (/home/root/rmfakecloud/install.sh), which writes /etc/hosts and the system's certificate store, and on a
# Paper Pro leaves the system partition writable: Vellum's mount-restore, where it is installed, then makes it
# read-only again. It never touches the bootloader, the partitions, the A/B slots, the update mechanism or the
# firmware.
#
# The server appends the patches it serves after the "exit" at the end, each under a line "#==> <name>".
set -eu

# the address the web ui was opened at, or the server's STORAGE_URL; empty when both are names the proxy answers for
SERVER='@SERVER@'
# HOMECLOUD_ROOT and HOMECLOUD_TTY are for the server's own test, which runs this in a folder with answers from a file
ROOT=${HOMECLOUD_ROOT:-}
TTY=${HOMECLOUD_TTY:-/dev/tty}
XOVI=$ROOT/home/root/xovi/exthome/qt-resource-rebuilder
PROXY=$ROOT/home/root/rmfakecloud
PAIR=$ROOT/home/root/.config/homecloud/pair-code
PAPRIKA=$ROOT/home/root/.local/share/rmpaprika
RESTORE=$ROOT/home/root/.vellum/bin/mount-restore
SELF=$0

repair=no
upstream=''
code=''
# ask: every write after a "y"; plan: printed, nothing written; yes: written without asking, under /home/root only
mode=ask
while [ $# -gt 0 ]; do
    case $1 in
        --repair) repair=yes ;;
        --plan) mode=plan ;;
        --yes) mode=yes ;;
        --upstream) upstream=${2:?--upstream needs an address}; shift ;;
        -h | --help) sed -n '2,16p' "$SELF"; exit 0 ;;
        *) code=$1 ;;
    esac
    shift
done

say() { printf '%s\n' "$*"; }
# the writes --yes may do: under /home/root
allowed() {
    case $1 in "$ROOT"/home/root/*) return 0 ;; esac
    return 1
}
# asks on the terminal; with --plan it says what it would do, with --yes it does it when the path is allowed
ask() {
    case $mode in
        plan) say ""; say "Would: $*"; return 1 ;;
        yes)
            if [ -n "${2:-}" ] && allowed "$2"; then say ""; say "$1"; return 0; fi
            say ""; say "Not done with --yes (outside /home/root): $1"; return 1 ;;
    esac
    printf '\n%s\nDo it? [y/N] ' "$1"
    answer=''
    read -r answer <&3 || true
    case $answer in y | Y | yes | YES) return 0 ;; *) say "Skipped."; return 1 ;; esac
}
# whether the proxy answers for this address itself: one of reMarkable's cloud names, which its installer points at
# 127.0.0.1 in /etc/hosts, or the reMarkable itself. Passing everything on to it would pass it to the proxy again.
redirected() {
    h=${1#*://}
    h=${h%%[/?#]*}
    h=${h##*@}
    case $h in
        \[*) h=${h#\[}; h=${h%%]*} ;;
        *) h=${h%%:*} ;;
    esac
    h=$(printf '%s' "${h%.}" | tr '[:upper:]' '[:lower:]')
    case $h in
        '' | appspot.com | *.appspot.com | remarkable.com | *.remarkable.com | remarkable.engineering | \
            *.remarkable.engineering | rmfakecloud.localhost | *.rmfakecloud.localhost | localhost | *.localhost | \
            127.* | ::1 | 0.0.0.0) return 0 ;;
    esac
    return 1
}
# a file appended by the server
part() { awk -v f="$1" '/^#==> /{p = ($2 == f); next} p' "$SELF"; }

# the answers are read from the terminal, so they also come when the script itself was piped in
if [ "$mode" = ask ]; then exec 3<"$TTY"; else exec 3</dev/null; fi
[ -e "$ROOT/usr/bin/xochitl" ] || { say "This is not a reMarkable (no /usr/bin/xochitl). Nothing was changed."; exit 1; }
# os-release names the software as IMG_VERSION or VERSION_ID; either is enough to warn about another version
version=$(sed -n -e 's/^IMG_VERSION=//p' -e 's/^VERSION_ID=//p' "$ROOT/etc/os-release" 2>/dev/null | tr -d '"' | head -n 1)
say "reMarkable software ${version:-of an unknown version}; server ${SERVER}"

if [ "$repair" = no ]; then
    say ""
    say "1. Patches for the reMarkable's interface (software 3.29.1 with xovi)"
    case $version in 3.29.1.*) ;; *) say "   These patches are made for 3.29.1; this reMarkable runs ${version:-another version}." ;; esac
    if [ ! -d "$XOVI" ]; then
        say "   $XOVI is not there: xovi with qt-resource-rebuilder is not installed. Patches skipped."
    else
        for f in homecloud-3.29.qmd pairing-3.29.qmd; do
            if [ -z "$(part "$f")" ]; then
                say "   $f is not in this script. Skipped."
            elif ask "Write $XOVI/$f ($(part "$f" | wc -l) lines)." "$XOVI/$f"; then
                part "$f" >"$XOVI/$f.new" && mv "$XOVI/$f.new" "$XOVI/$f"
                say "Written."
            fi
        done
        # rmPaprika's sidebar entry: appended only when the server has the package of the rmPaprika release it is
        # made for. The app is written first, as the entry opens it.
        if [ "$mode" = ask ] && [ -n "$(part rmpaprika-sidebar-3.29.qmd)" ] && [ -n "$(part rmpaprika.qml)" ] &&
            ask "Write rmPaprika's sidebar entry: $PAPRIKA/rmpaprika.qml and $XOVI/rmpaprika-sidebar-3.29.qmd (Paprika in the sidebar opens the app; AppLoad is not needed)."; then
            mkdir -p "$PAPRIKA"
            part rmpaprika.qml >"$PAPRIKA/rmpaprika.qml.new" && mv "$PAPRIKA/rmpaprika.qml.new" "$PAPRIKA/rmpaprika.qml"
            part rmpaprika-sidebar-3.29.qmd >"$XOVI/rmpaprika-sidebar-3.29.qmd.new" &&
                mv "$XOVI/rmpaprika-sidebar-3.29.qmd.new" "$XOVI/rmpaprika-sidebar-3.29.qmd"
            say "Written. The app also needs its config.qml from the web ui's Paprika page in /home/root/.config/rmpaprika/."
        fi
    fi
fi

say ""
say "2. The cloud proxy: reMarkable's cloud names in /etc/hosts and its certificate authority in the trust store"
if [ -x "$PROXY/rmfakecloud-proxy" ] && [ -f "$PROXY/proxy.yml" ]; then
    # rmfakecloud-proxy-rs took the Go proxy's place: its own commands look after it, and the Go installer never goes
    # over it
    say "   rmfakecloud-proxy-rs is installed: the Go installer is not run over it. After a software update run"
    say "   $PROXY/rmfakecloud-proxy repair; to point it at another server, $PROXY/rmfakecloud-proxy setcloud URL."
elif [ ! -x "$PROXY/install.sh" ]; then
    say "   $PROXY/install.sh is not there. Install rmfakecloud-proxy first, as docs/remarkable/setup.md says, then run"
    say "   this again."
else
    say "   The proxy answers for reMarkable's cloud names itself, so it needs the server by another name: its address"
    say "   on your network or Tailscale (for example http://192.0.2.10:3000), or a host name that is not reMarkable's."
    if [ -n "$upstream" ] && redirected "$upstream"; then
        say "   $upstream is one of the names the proxy answers for itself: it would pass everything on to itself."
        upstream=''
    fi
    [ "$mode" = ask ] || upstream=${upstream:-$SERVER}
    while [ -z "$upstream" ]; do
        if [ -n "$SERVER" ]; then
            printf 'The address the proxy passes everything on to [%s]: ' "$SERVER"
        else
            printf 'The address the proxy passes everything on to: '
        fi
        typed=''
        read -r typed <&3 || { upstream=${typed:-$SERVER}; break; }
        upstream=${typed:-$SERVER}
        [ -n "$upstream" ] || break
        if redirected "$upstream"; then
            say "   $upstream is one of the names the proxy answers for itself: it would pass everything on to itself."
            upstream=''
        fi
    done
    if [ -z "$upstream" ] || redirected "$upstream"; then
        say "   No address. The proxy step is skipped: run this again with --upstream and the server's address."
    elif [ -x "$RESTORE" ]; then
        if ask "Run $PROXY/install.sh install $upstream (it writes /etc/hosts, the trust store and the proxy's service), then $RESTORE (the system partition read-only again)."; then
            "$PROXY/install.sh" install "$upstream"
            "$RESTORE"
            say "Done."
        fi
    elif ask "Run $PROXY/install.sh install $upstream (it writes /etc/hosts, the trust store and the proxy's service)."; then
        "$PROXY/install.sh" install "$upstream"
        say "Done. $RESTORE is not there: on a Paper Pro the system partition stays writable until the next restart."
    fi
fi

if [ "$repair" = no ] && [ -n "$code" ]; then
    say ""
    say "3. The pairing code"
    case $code in
        [a-z][a-z][a-z][a-z][a-z][a-z][a-z][a-z]) ;;
        *) say "   \"$code\" is not a pairing code of eight letters. Skipped."; code='' ;;
    esac
    if [ -n "$code" ] && ask "Write the code to $PAIR (the pairing patch reads it once and empties it)." "$PAIR"; then
        mkdir -p "$(dirname "$PAIR")"
        umask 077
        printf '%s\n' "$code" >"$PAIR"
        say "Written. It works once and for a few minutes."
    fi
fi

say ""
[ "$mode" = plan ] && { say "Nothing was written."; exit 0; }
say "Restart xovi, as after any patch, to load the patches."
say "Then, if it is not paired yet, open Settings, Account: with the pairing patch it pairs by itself."
exit 0
