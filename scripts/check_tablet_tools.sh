#!/usr/bin/env bash
# Builds each tool the image holds for the tablet at its pin, and fails unless every file has the sha256 the pin
# gives: a pin that does not reproduce fails on the pull request (CI job "Tablet tools at their pins"), and the image
# build runs the same script for each tool's stage, so the two cannot differ.
#
#   scripts/check_tablet_tools.sh [tablet/<tool>.pin ...]    every tablet/*.pin when none is named
#
# A pin is tablet/<tool>.pin: "# commit <40 hex>", "# repository https://github.com/MaymiPR/<Repo>", then the lines
# of the tool's dist/SHA256SUMS as they are ("<sha256>  <file>"). The tool's scripts/build.sh makes dist/ and pins its
# own toolchain. With TOOLS_DIR set, each tool is built in $TOOLS_DIR/<Repo> and kept there (the image copies
# <Repo>/dist/); without it, in a folder deleted afterwards. When the pins checked include rmconverter.pin and
# Cargo.toml is here, the server's rmconvert library must be the same commit. Needs git, rustup and the network; each
# build installs its own pinned toolchain, so CI and the image build run this, not the maintainer's computer.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(pwd)
if [ $# -eq 0 ]; then set -- tablet/*.pin; fi
if [ -n "${TOOLS_DIR:-}" ]; then
    work=$TOOLS_DIR
    mkdir -p "$work"
else
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
fi
rc=0
for pin in "$@"; do
    commit=$(sed -n 's/^# commit \([0-9a-f]\{40\}\)$/\1/p' "$pin")
    repo=$(sed -n 's|^# repository \(https://github.com/MaymiPR/[A-Za-z0-9._-]*\)$|\1|p' "$pin")
    if [ -z "$commit" ] || [ -z "$repo" ]; then echo "FAIL $pin names no commit or no repository"; rc=1; continue; fi
    at="$work/${repo##*/}"
    echo "== ${repo##*/} at $commit"
    rm -rf "$at"
    git init --quiet "$at"
    git -C "$at" fetch --quiet --depth 1 "$repo" "$commit"
    git -C "$at" checkout --quiet FETCH_HEAD
    if [ "$(git -C "$at" rev-parse HEAD)" != "$commit" ]; then echo "FAIL $repo did not give $commit"; rc=1; continue; fi
    # the tool's build sets its own flags; the caller's would change the bytes
    (cd "$at" && env -u RUSTFLAGS -u RUSTUP_TOOLCHAIN scripts/build.sh > /dev/null)
    if (cd "$at/dist" && grep -v '^#' "$root/$pin" | sha256sum -c); then
        echo "ok   ${repo##*/} reproduces $pin"
    else
        echo "FAIL ${repo##*/} at $commit does not build the files $pin pins"; rc=1
        if [ "$(uname -m)" != x86_64 ]; then
            echo "     the pinned files are an amd64 build machine's: Cargo names the crates that have a build script after"
            echo "     the build machine, so this $(uname -m) one builds other bytes. Build on amd64, or give the image build"
            echo "     an amd64 build with --build-context tablet-tools=<dir> (.github/workflows/release.yml does)."
        fi
    fi
    if [ "$(basename "$pin")" = rmconverter.pin ] && [ -f Cargo.toml ]; then
        lib=$(sed -n 's/^rmconvert = .* rev = "\([0-9a-f]\{40\}\)".*/\1/p' Cargo.toml)
        if [ "$lib" = "$commit" ]; then echo "ok   the rmconvert library is the pinned commit"; else echo "FAIL Cargo.toml's rmconvert is ${lib:-unknown}, $pin is $commit"; rc=1; fi
    fi
done
exit $rc
