# Cross-build environment for the Steam Frame client (aarch64-unknown-linux-gnu), sourced by build.sh.
# Links against Valve's Steam Runtime 3 "sniper" arm64 SDK (glibc 2.31), so the binary runs on any
# newer SteamOS. Needs: clang, the aarch64-linux-gnu binutils (the linker clang calls), rustup's
# aarch64-unknown-linux-gnu target, and the sysroot made by make_sysroot.sh.
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export STEAM_FRAME_SYSROOT="${STEAM_FRAME_SYSROOT:-$REPO_ROOT/build/sysroot-sniper-arm64}"
S="$STEAM_FRAME_SYSROOT"
if [ ! -f "$S/usr/lib/aarch64-linux-gnu/crt1.o" ]; then
    echo "No arm64 sysroot at $S: run steam_frame/make_sysroot.sh (or set STEAM_FRAME_SYSROOT)" >&2
    return 1 2>/dev/null || exit 1
fi

TRIPLE_FLAGS="--target=aarch64-linux-gnu --sysroot=$S"
export CC_aarch64_unknown_linux_gnu=clang
export CXX_aarch64_unknown_linux_gnu=clang++
export AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar
export CFLAGS_aarch64_unknown_linux_gnu="$TRIPLE_FLAGS"
export CXXFLAGS_aarch64_unknown_linux_gnu="$TRIPLE_FLAGS"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=clang
# Debian keeps libc, libm, libdl... in /lib/aarch64-linux-gnu (not merged into /usr): the linker
# needs both directories to resolve the libraries' own dependencies.
LINK_DIRS="-C link-arg=-L$S/lib/aarch64-linux-gnu -C link-arg=-Wl,-rpath-link,$S/lib/aarch64-linux-gnu -C link-arg=-Wl,-rpath-link,$S/usr/lib/aarch64-linux-gnu"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=--target=aarch64-linux-gnu -C link-arg=--sysroot=$S $LINK_DIRS"
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR="$S"
export PKG_CONFIG_LIBDIR="$S/usr/lib/aarch64-linux-gnu/pkgconfig:$S/usr/share/pkgconfig"
# v4l2r generates its V4L2 bindings with bindgen. The SDK's kernel headers (5.10) are older than what
# v4l2r uses, so the cross toolchain's kernel headers come first (Arch:
# aarch64-linux-gnu-linux-api-headers, Debian/Ubuntu: linux-libc-dev-arm64-cross).
UAPI="${STEAM_FRAME_UAPI_HEADERS:-/usr/aarch64-linux-gnu/include}"
if [ ! -f "$UAPI/linux/videodev2.h" ]; then
    echo "No arm64 kernel headers at $UAPI (set STEAM_FRAME_UAPI_HEADERS)" >&2
    return 1 2>/dev/null || exit 1
fi
export V4L2R_VIDEODEV2_H_PATH="$UAPI"
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_unknown_linux_gnu="--target=aarch64-linux-gnu -I$UAPI --sysroot=$S"
