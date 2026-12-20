#!/usr/bin/env bash
# Checks the two client files the web ui offers (ui/src/ui/clientFiles.js) at their pins: rmObsidian's menu entry at
# its commit, and rmPaprika's release zip. A pin that names a commit or a release that does not exist would leave the
# integration's guide with a broken download. The menu entry must also have the sha256 written beside its pin and
# read every property of the config.qml this server writes (src/obsidian/mod.rs, config_qml), so a server that writes
# a new setting cannot offer an entry that ignores it. The rmPaprika release is also the one src/tablet.rs fetches the
# sidebar entry of, so the two pins must agree. Needs curl, sha256sum and the network.
set -euo pipefail
cd "$(dirname "$0")/.."
js=ui/src/ui/clientFiles.js
value() { # object, key
    sed -n "/^export const $1 = {/,/^};/s/^ *$2: \"\\([^\"]*\\)\",\$/\\1/p" "$js"
}
ref=$(value RMOBSIDIAN ref)
# the tablet link fetches rmObsidian's menu entry at the same pin (src/link/clients.rs)
for pin in "$(value RMOBSIDIAN ref)" "$(value RMOBSIDIAN sha256)"; do
    grep -q "\"$pin\"" src/link/clients.rs || { echo "FAIL: src/link/clients.rs does not pin $pin as $js does"; exit 1; }
done
sum=$(value RMOBSIDIAN sha256)
file=$(value RMOBSIDIAN file)
version=$(value RMPAPRIKA version)
tag=$(value RMPAPRIKA tag)
if [ -z "$ref" ] || [ -z "$sum" ] || [ -z "$file" ] || [ -z "$version" ]; then
    echo "FAIL: could not read the pins from $js"
    exit 1
fi
# the properties of the server's config.qml: "property string url: ..." and the like
props=$(grep -o 'property [a-z]* [A-Za-z]*:' src/obsidian/mod.rs | awk '{print $3}' | tr -d ':' | sort -u)
if [ -z "$props" ]; then
    echo "FAIL: could not read the properties of config.qml from src/obsidian/mod.rs"
    exit 1
fi
rust=$(sed -n 's/^pub const RMPAPRIKA_VERSION: &str = "\([^"]*\)";$/\1/p' src/tablet.rs)
if [ "$rust" != "$version" ]; then
    echo "FAIL: src/tablet.rs offers rmPaprika ${rust:-of no version}, $js offers $version"
    exit 1
fi
# the release's tag: the version, with a leading v after 1.0.0-rc.1, and the same in both places
rusttag=$(sed -n 's/^pub const RMPAPRIKA_TAG: &str = "\([^"]*\)";$/\1/p' src/tablet.rs)
if [ -z "$tag" ] || [ "$rusttag" != "$tag" ] || [ "${tag#v}" != "$version" ]; then
    echo "FAIL: rmPaprika $version has the tag ${tag:-(none)} in $js and ${rusttag:-(none)} in src/tablet.rs"
    exit 1
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rc=0
entry="https://raw.githubusercontent.com/MaymiPR/rmObsidian/$ref/remarkable/$file"
if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/entry" "$entry"; then
    echo "ok   $entry"
    got=$(sha256sum "$tmp/entry" | cut -d' ' -f1)
    if [ "$got" = "$sum" ]; then echo "ok   sha256 $sum"; else echo "FAIL sha256 $got, the pin says $sum"; rc=1; fi
    # each brace the entry opens outside its strings and comments it closes: one too many and qmldiff drops the file
    if awk '{ gsub(/"([^"\\]|\\.)*"/, ""); sub(/\/\/.*/, ""); o += gsub(/\{/, "{"); c += gsub(/\}/, "}"); if (c > o) { print "line " NR; exit 1 } } END { exit (o != c) }' "$tmp/entry"; then
        echo "ok   the entry closes each brace it opens"
    else
        echo "FAIL the entry's braces do not balance"; rc=1
    fi
    for p in $props; do
        if grep -q "\\.$p\\b" "$tmp/entry"; then echo "ok   the entry reads $p"; else echo "FAIL the entry does not read $p, which config.qml holds"; rc=1; fi
    done
else
    echo "FAIL $entry"
    rc=1
fi
# the release has a sidebar package exactly when src/tablet.rs says it has (RMPAPRIKA_SIDEBAR): the server fetches it
# only then, and a missing one would be a warning at every start
sidebar=$(sed -n 's/^pub const RMPAPRIKA_SIDEBAR: bool = \(true\|false\);$/\1/p' src/tablet.rs)
surl="https://github.com/MaymiPR/rmPaprika/releases/download/$tag/rmpaprika-$version-sidebar.zip"
scode=$(curl -sSL -o /dev/null -w '%{http_code}' --retry 3 "$surl" || true)
case "$sidebar:$scode" in
    true:200) echo "ok   $surl" ;;
    false:404) echo "ok   rmPaprika $version has no sidebar package, as src/tablet.rs says" ;;
    true:*) echo "FAIL $surl answers $scode, src/tablet.rs says the release has it"; rc=1 ;;
    false:200) echo "FAIL rmPaprika $version has a sidebar package: set RMPAPRIKA_SIDEBAR in src/tablet.rs"; rc=1 ;;
    *) echo "FAIL $surl answers $scode, and src/tablet.rs says ${sidebar:-nothing}"; rc=1 ;;
esac
zip="https://github.com/MaymiPR/rmPaprika/releases/download/$tag/rmpaprika-$version-remarkable.zip"
# the tablet link installs the same zip (src/link/clients.rs), pinned by its sha256
zsum=$(sed -n 's/^pub const RMPAPRIKA_ZIP_SHA256: &str = "\([0-9a-f]\{64\}\)";$/\1/p' src/link/clients.rs)
if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/app.zip" "$zip"; then
    echo "ok   $zip"
    got=$(sha256sum "$tmp/app.zip" | cut -d' ' -f1)
    if [ "$got" = "$zsum" ]; then echo "ok   sha256 $zsum"; else echo "FAIL $zip: sha256 $got, src/link/clients.rs says ${zsum:-none}"; rc=1; fi
else
    echo "FAIL $zip"
    rc=1
fi
# the cloud proxy's installers the tablet link delivers (src/link/proxy.rs), at their release and sha256
pversion=$(sed -n 's/^pub const VERSION: &str = "\([^"]*\)";$/\1/p' src/link/proxy.rs)
assets=$(grep -o '"installer-[a-z0-9]*\.sh",' src/link/proxy.rs | tr -d '",')
for asset in $assets; do
    sum=$(grep -A1 "\"$asset\"," src/link/proxy.rs | sed -n 's/^ *"\([0-9a-f]\{64\}\)",$/\1/p')
    url="https://github.com/ddvk/rmfakecloud-proxy/releases/download/$pversion/$asset"
    if [ -z "$pversion" ] || [ -z "$sum" ]; then echo "FAIL: could not read the pin of $asset from src/link/proxy.rs"; rc=1; continue; fi
    if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/$asset" "$url"; then
        got=$(sha256sum "$tmp/$asset" | cut -d' ' -f1)
        if [ "$got" = "$sum" ]; then echo "ok   $url"; else echo "FAIL $url: sha256 $got, the pin says $sum"; rc=1; fi
    else
        echo "FAIL $url"
        rc=1
    fi
done
# xovi-tripletap's files the tablet link delivers (src/link/tripletap.rs), at their commit and sha256; the commit must
# be the one its version tag names
tversion=$(sed -n 's/^pub const VERSION: &str = "\([^"]*\)";$/\1/p' src/link/tripletap.rs)
tcommit=$(sed -n 's/^pub const COMMIT: &str = "\([0-9a-f]\{40\}\)";$/\1/p' src/link/tripletap.rs)
tfiles=$(sed -n 's/^ *("\([a-z0-9.-]*\)", "[a-z0-9.-]*", "\([0-9a-f]\{64\}\)"),$/\1:\2/p' src/link/tripletap.rs)
if [ -z "$tversion" ] || [ -z "$tcommit" ] || [ -z "$tfiles" ]; then
    echo "FAIL: could not read the pins from src/link/tripletap.rs"
    rc=1
else
    # git's own protocol, not the API, which limits requests without a token
    tagged=$(git ls-remote https://github.com/rmitchellscott/xovi-tripletap "refs/tags/$tversion" 2>/dev/null | cut -f1 || true)
    if [ "$tagged" = "$tcommit" ]; then echo "ok   xovi-tripletap $tversion is $tcommit"; else echo "FAIL xovi-tripletap $tversion is ${tagged:-not found}, the pin says $tcommit"; rc=1; fi
    for entry in $tfiles; do
        name=${entry%%:*}
        sum=${entry#*:}
        url="https://raw.githubusercontent.com/rmitchellscott/xovi-tripletap/$tcommit/$name"
        if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/tripletap" "$url"; then
            got=$(sha256sum "$tmp/tripletap" | cut -d' ' -f1)
            if [ "$got" = "$sum" ]; then echo "ok   $url"; else echo "FAIL $url: sha256 $got, the pin says $sum"; rc=1; fi
        else
            echo "FAIL $url"
            rc=1
        fi
    done
fi
# the Rust tools the tablet link installs (src/link/rstools.rs): each build at its release and sha256, and the
# release's own SHA256SUMS naming the same sum. A release that is not tagged yet fails here, and only here.
rtools=$(awk '
    /^ *name: "/ { split($0, a, "\""); name = a[2] }
    /^ *repository: "/ { split($0, a, "\""); repo = a[2] }
    /^ *version: "/ { split($0, a, "\""); ver = a[2] }
    /^ *\("[a-z0-9]*", "[0-9a-f]+"\),$/ { split($0, a, "\""); print repo ":" name ":" ver ":" a[2] ":" a[4] }
' src/link/rstools.rs)
if [ "$(printf '%s\n' "$rtools" | grep -c .)" != 4 ]; then
    echo "FAIL: could not read the four Rust builds from src/link/rstools.rs"
    rc=1
else
    for entry in $rtools; do
        IFS=: read -r repo name ver arch sum <<< "$entry"
        base="https://github.com/MaymiPR/$repo/releases/download/v$ver"
        url="$base/$name-$ver-$arch"
        if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/rs" "$url"; then
            got=$(sha256sum "$tmp/rs" | cut -d' ' -f1)
            if [ "$got" = "$sum" ]; then echo "ok   $url"; else echo "FAIL $url: sha256 $got, the pin says $sum"; rc=1; fi
        else
            echo "FAIL $url (not released yet?)"
            rc=1
        fi
        if curl -fsSL --retry 3 --retry-all-errors -o "$tmp/sums" "$base/SHA256SUMS" && grep -q "^$sum  *$name-$ver-$arch\$" "$tmp/sums"; then
            echo "ok   $base/SHA256SUMS names $name-$ver-$arch"
        else
            echo "FAIL $base/SHA256SUMS does not name $name-$ver-$arch with the pinned sum"
            rc=1
        fi
    done
fi
exit $rc
