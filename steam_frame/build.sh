#!/bin/bash
# Builds the Steam Frame client (release) and packs it for testers:
#   build/steam-frame/airframexr-steamframe-<version>-arm64.tar.gz (+ .sha256)
# Needs the sysroot (make_sysroot.sh) and the tools listed in env.sh.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/env.sh"
cd "$REPO_ROOT"

VERSION=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' alvr/client_steamframe/Cargo.toml | head -1)
cargo build --release --target aarch64-unknown-linux-gnu -p alvr_client_steamframe

BIN=target/aarch64-unknown-linux-gnu/release/airframexr-steamframe
GLIBC=$(aarch64-linux-gnu-readelf -V "$BIN" | grep -oE 'GLIBC_2\.[0-9]+' | sort -Vu | tail -1)
echo "airframexr-steamframe $VERSION needs $GLIBC (SteamOS has newer)"

OUT=build/steam-frame
NAME=airframexr-steamframe-$VERSION-arm64
rm -rf "${OUT:?}/$NAME"
mkdir -p "$OUT/$NAME"
cp "$BIN" steam_frame/airframexr-steamframe.sh steam_frame/install.sh steam_frame/TESTING.md LICENSE \
    "$OUT/$NAME/"
tar -C "$OUT" -czf "$OUT/$NAME.tar.gz" "$NAME"
(cd "$OUT" && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
echo "packed: $OUT/$NAME.tar.gz"
