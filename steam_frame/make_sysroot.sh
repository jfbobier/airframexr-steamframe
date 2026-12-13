#!/bin/bash
# Extracts the headers and arm64 libraries of Valve's Steam Runtime 3 "sniper" arm64 SDK into a
# sysroot for env.sh. Needs docker; the image is pinned by digest (about 3.3 GB to download once).
set -euo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
S="${STEAM_FRAME_SYSROOT:-$REPO_ROOT/build/sysroot-sniper-arm64}"
IMAGE="registry.gitlab.steamos.cloud/steamrt/sniper/sdk/arm64@sha256:966ad3ef70751b98253f031d22c5b75798ceb9c49612b0a3489fc5f8f58858fc"

docker pull --platform linux/arm64 "$IMAGE"
mkdir -p "$S"
cid=$(docker create --platform linux/arm64 "$IMAGE" /bin/true)
trap 'docker rm "$cid" >/dev/null' EXIT
docker export "$cid" | tar -x -C "$S" --wildcards \
    'usr/include/*' 'usr/lib/aarch64-linux-gnu/*' 'usr/lib/gcc/aarch64-linux-gnu/*' 'lib/*' \
    'usr/share/pkgconfig/*' 'usr/lib/os-release'
# Debian's dev symlinks are absolute (libm.so -> /lib/aarch64-linux-gnu/libm.so.6): inside a sysroot
# they point at the build machine, and the linker silently falls back to the static archives.
find "$S" -type l -lname '/*' | while read -r link; do
    ln -sfn "$S$(readlink "$link")" "$link"
done
echo "sysroot ready: $S"
