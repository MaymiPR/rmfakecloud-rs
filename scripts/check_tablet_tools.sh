#!/usr/bin/env bash
# Builds every tool the image builds for the tablet again at its pin, and fails unless each file has the sha256 the
# pin gives: a pin that does not reproduce fails on the pull request, not in the image build after the merge. A pin is
# tablet/<tool>.pin: "# commit <hash>" and "# repository <url>" lines, then sha256sum's own "<sha256>  <file>" lines
# for the files the tool's scripts/build.sh puts in its dist/. The Dockerfile builds each the same way. Also checks
# that the server's rmconvert library (Cargo.toml) is the commit rmconverter.pin names. Needs git, rustup and the
# network; each tool's build installs its own pinned toolchain, so CI runs this, not the maintainer's computer.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
rc=0
for pin in tablet/*.pin; do
    tool=$(basename "$pin" .pin)
    commit=$(sed -n 's/^# commit \([0-9a-f]\{40\}\)$/\1/p' "$pin")
    repo=$(sed -n 's|^# repository \(https://github.com/MaymiPR/[A-Za-z0-9._-]*\)$|\1|p' "$pin")
    if [ -z "$commit" ] || [ -z "$repo" ]; then echo "FAIL $pin names no commit or no repository"; rc=1; continue; fi
    echo "== $tool at $commit"
    git clone --quiet "$repo" "$work/$tool"
    git -C "$work/$tool" checkout --quiet "$commit"
    "$work/$tool/scripts/build.sh" > /dev/null
    if (cd "$work/$tool/dist" && grep -v '^#' "$OLDPWD/$pin" | sha256sum -c); then
        echo "ok   $tool reproduces its pin"
    else
        echo "FAIL $tool at $commit does not build the files $pin pins"; rc=1
    fi
done
lib=$(sed -n 's/^rmconvert = .* rev = "\([0-9a-f]\{40\}\)".*/\1/p' Cargo.toml)
pinned=$(sed -n 's/^# commit //p' tablet/rmconverter.pin)
if [ "$lib" = "$pinned" ]; then echo "ok   the rmconvert library is the pinned commit"; else echo "FAIL Cargo.toml's rmconvert is ${lib:-unknown}, tablet/rmconverter.pin is $pinned"; rc=1; fi
exit $rc
