#!/usr/bin/env bash
# Builds each tablet tool this server carries at the commit its pin names, and keeps the builds only when their
# sha256s are the pinned ones. A pin is tablet/<tool>.pin:
#
#   # commit <40 hex digits>
#   # repository https://github.com/MaymiPR/<Repository>
#   <sha256>  <file in the tool's dist/>
#   ...
#
# The tool is fetched from its public repository over https, with no credentials, by its full commit id only (no
# branch or tag name), and refused unless HEAD is that commit. It is built by its own scripts/build.sh, with the Rust
# version that script names (installed through rustup, nothing else) and with no RUSTFLAGS from outside, then
# checked with `sha256sum -c` against the pin's lines. The image build runs it once per tool, and CI ("Tablet tools
# at their pins") for every pin, so a pin that does not build again to its sums fails before an image is made.
#
#   scripts/check_tablet_tools.sh [--into <folder>] [tablet/<tool>.pin ...]
#
# With --into, each tool's pinned files are copied to <folder>/<tool>/. With no pin named, every tablet/*.pin.
set -euo pipefail
into=
if [ "${1:-}" = --into ]; then
    into=$2
    shift 2
fi
if [ $# -eq 0 ]; then
    set -- "$(dirname "$0")"/../tablet/*.pin
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for pin in "$@"; do
    pin="$(cd "$(dirname "$pin")" && pwd)/$(basename "$pin")"
    tool=$(basename "$pin" .pin)
    commit=$(sed -n 's/^# commit \([0-9a-f]\{40\}\)$/\1/p' "$pin")
    repo=$(sed -n 's#^\# repository \(https://github\.com/MaymiPR/[A-Za-z0-9._-]*\)$#\1#p' "$pin")
    [ -n "$commit" ] && [ -n "$repo" ] || { echo "$pin: no commit or repository line"; exit 1; }
    grep -q '^[0-9a-f]\{64\}  ' "$pin" || { echo "$pin: no files"; exit 1; }
    src="$work/$tool"
    git init -q "$src"
    git -C "$src" -c credential.helper= fetch -q --depth 1 "$repo" "$commit"
    git -C "$src" checkout -q FETCH_HEAD
    [ "$(git -C "$src" rev-parse HEAD)" = "$commit" ] || { echo "$pin: fetched something other than $commit"; exit 1; }
    toolchain=$(sed -n 's/^\(export RUSTUP_TOOLCHAIN\|TOOLCHAIN\)=\([0-9.]*\)$/\2/p' "$src/scripts/build.sh" | head -n1)
    [ -n "$toolchain" ] || { echo "$tool: its scripts/build.sh names no Rust version"; exit 1; }
    rustup toolchain install "$toolchain" --profile minimal --target aarch64-unknown-linux-musl,armv7-unknown-linux-musleabihf
    (cd "$src" && env -u RUSTFLAGS RUSTUP_TOOLCHAIN="$toolchain" scripts/build.sh)
    (cd "$src/dist" && grep -v '^#' "$pin" | sha256sum -c -) || {
        # the pins are an amd64 build machine's: Cargo puts the build machine's target triple into the hash of each
        # build script, and from there into the crates above it, so another machine builds other bytes
        [ "$(uname -m)" = x86_64 ] || echo "$tool: the pinned builds are an amd64 machine's, and this one is $(uname -m);" \
            "build on amd64, or give the image build an amd64 build: --build-context tablet-tools=<folder> (release.yml)"
        exit 1
    }
    if [ -n "$into" ]; then
        mkdir -p "$into/$tool"
        grep -v '^#' "$pin" | while read -r _ file; do cp "$src/dist/$file" "$into/$tool/$file"; done
    fi
    echo "$tool: the builds at $commit are the pinned ones"
done
