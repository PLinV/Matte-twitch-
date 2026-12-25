#!/bin/sh
# Build the app for a box: linked statically, the container's / as a zstd
# tar, and the manifest for that architecture (Matte's
# docs/apps/oci-publishing.md).
#
#   tools/payload.sh [x86_64|aarch64]
#
# Writes payload-<arch>.tar.zst and manifest-<arch>.json.
set -eu
cd "$(dirname "$0")/.."
ARCH="${1:-$(uname -m)}"
TARGET="$ARCH-unknown-linux-gnu"
RUSTFLAGS="-C target-feature=+crt-static" cargo build --locked --release --target "$TARGET"
W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT
# mktemp's folder is the container's /: not only its owner may enter.
chmod 755 "$W"
install -D -m 755 "target/$TARGET/release/matte-twitch" "$W/app/bin/matte-twitch"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$W" -cf - . |
    zstd -q -f -19 -o "payload-$ARCH.tar.zst"
sed "s/\"arch\": \"[a-z0-9_]*\"/\"arch\": \"$ARCH\"/" manifest.json > "manifest-$ARCH.json"
