#!/usr/bin/env bash
# Builds the link's agent (github.com/MaymiPR/rmLink) at the commit tablet/rmlink.pin names, with the Rust version
# and linker rmLink's own scripts/build.sh pins, and keeps the two builds only when their sha256s are the pinned ones:
# the image carries what the pin says, and nothing is downloaded at run time. The image build and CI run it, so a pin
# that does not build again to the same bytes fails before an image is made.
#
#   scripts/build_rmlink.sh tablet/rmlink.pin <folder for rmlink-aarch64 and rmlink-armv7>
#
# Needs git, rustup and file; installs the pinned Rust and its two musl targets through rustup.
set -euo pipefail
pin=$1
out=$2
commit=$(sed -n 's/^commit \([0-9a-f]\{40\}\)$/\1/p' "$pin")
[ -n "$commit" ] || { echo "build_rmlink: no commit in $pin"; exit 1; }
src=$(mktemp -d)
git -C "$src" init -q
git -C "$src" fetch -q --depth 1 https://github.com/MaymiPR/rmLink "$commit"
git -C "$src" checkout -q FETCH_HEAD
toolchain=$(sed -n 's/^TOOLCHAIN=//p' "$src/scripts/build.sh")
rustup toolchain install "$toolchain" --profile minimal --target aarch64-unknown-linux-musl,armv7-unknown-linux-musleabihf
(cd "$src" && RUSTUP_TOOLCHAIN="$toolchain" scripts/build.sh)
mkdir -p "$out"
for arch in aarch64 armv7; do
    sum=$(sed -n "s/^$arch \([0-9a-f]\{64\}\)\$/\1/p" "$pin")
    [ -n "$sum" ] || { echo "build_rmlink: no $arch sum in $pin"; exit 1; }
    built=("$src"/dist/rmlink-*-"$arch")
    echo "$sum  ${built[0]}" | sha256sum -c -
    cp "${built[0]}" "$out/rmlink-$arch"
done
rm -rf "$src"
