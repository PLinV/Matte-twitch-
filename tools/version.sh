#!/bin/sh
# Cargo.toml, manifest.json and the changelog must say the same version;
# with a tag (v1.2.3), that one.
#
#   tools/version.sh [tag]
set -eu
cd "$(dirname "$0")/.."
CARGO="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
MANIFEST="$(sed -n 's/^ *"version": "\(.*\)",/\1/p' manifest.json)"
fail() { echo "$1" >&2; exit 1; }
[ "$CARGO" = "$MANIFEST" ] || fail "Cargo.toml says $CARGO, manifest.json $MANIFEST"
grep -q "^## \[$CARGO\]" CHANGELOG.md || fail "CHANGELOG.md has no section for $CARGO"
[ -z "${1:-}" ] || [ "$1" = "v$CARGO" ] || fail "the tag is $1, the version $CARGO"
echo "$CARGO"
