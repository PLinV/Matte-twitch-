#!/bin/sh
# Push what tools/payload.sh made to a registry, the way Matte's App Store
# installs it: an artifact per architecture, each signed by digest, then an
# index of them, tagged <version> and latest.
#
#   tools/publish.sh <registry/repository> <version> <cosign.key>
#
# COSIGN_PASSWORD is the key's password. A registry on localhost is reached
# without TLS. Needs oras, cosign and jq.
set -eu
REPO="$1" VERSION="$2" KEY="$3"
cd "$(dirname "$0")/.."
PLAIN="" INSECURE=""
case "$REPO" in localhost:*) PLAIN=--plain-http INSECURE=--allow-insecure-registry ;; esac
W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT

jq -n --arg version "$VERSION" '{
    "org.opencontainers.image.title": "Twitch",
    "org.opencontainers.image.description": "Twitch pour Matte : les lives, les vidéos et les clips",
    "org.opencontainers.image.version": $version,
    "org.opencontainers.image.source": "https://github.com/PLinV/Matte-twitch-",
    "org.opencontainers.image.licenses": "GPL-3.0-or-later"
}' > "$W/annotations.json"
jq '{"$manifest": .}' "$W/annotations.json" > "$W/manifest-annotations.json"

echo '[]' > "$W/manifests.json"
for ARCH in x86_64 aarch64; do
    case "$ARCH" in x86_64) PLATFORM=amd64 ;; aarch64) PLATFORM=arm64 ;; esac
    oras push $PLAIN "$REPO:$VERSION-$ARCH" \
        --artifact-type application/vnd.matte.app.v1 \
        --annotation-file "$W/manifest-annotations.json" \
        --config "manifest-$ARCH.json:application/vnd.matte.app.config.v1+json" \
        "payload-$ARCH.tar.zst:application/vnd.matte.app.payload.v1.tar+zstd" \
        "icon.png:application/vnd.matte.app.icon.v1+png" \
        "banner.png:application/vnd.matte.app.banner.v1+png"
    oras manifest fetch $PLAIN --descriptor "$REPO:$VERSION-$ARCH" > "$W/descriptor.json"
    # The box reads cosign's simple signing, not the bundles that cosign 3
    # makes unless told otherwise.
    cosign sign --yes --key "$KEY" --tlog-upload=false --new-bundle-format=false \
        --use-signing-config=false $INSECURE "$REPO@$(jq -r .digest "$W/descriptor.json")"
    jq --slurpfile d "$W/descriptor.json" --arg platform "$PLATFORM" '. + [{
        mediaType: $d[0].mediaType, digest: $d[0].digest, size: $d[0].size,
        artifactType: "application/vnd.matte.app.v1",
        platform: {architecture: $platform, os: "linux"}
    }]' "$W/manifests.json" > "$W/more.json"
    mv "$W/more.json" "$W/manifests.json"
done

jq -n --slurpfile manifests "$W/manifests.json" --slurpfile annotations "$W/annotations.json" '{
    schemaVersion: 2,
    mediaType: "application/vnd.oci.image.index.v1+json",
    artifactType: "application/vnd.matte.app.v1",
    manifests: $manifests[0],
    annotations: $annotations[0]
}' > "$W/index.json"
oras manifest push $PLAIN --media-type application/vnd.oci.image.index.v1+json "$REPO:$VERSION" "$W/index.json"
oras tag $PLAIN "$REPO:$VERSION" latest
