<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="branding/airframexr-horizontal-dark.png">
    <img src="branding/airframexr-horizontal-light.png" alt="AirFrameXR" width="420">
  </picture>
</p>

# AirFrameXR for Steam Frame

**The Steam Frame client for [AirFrameXR](https://github.com/jfbobier/AirFrameXR): wireless PC VR for NVIDIA cards, without
SteamVR on the PC.**

**Version 0.1.1 · alpha · never run on a Steam Frame.** The client is built for the headset and its start was checked under
emulation on a PC. Nothing past that has been tried: no headset, no stream, no picture. Testers with a Frame are what this needs
now (0.1.1 adds experimental AV1 10-bit, off by default: see the TESTING.md section): see [`steam_frame/TESTING.md`](steam_frame/TESTING.md).

## What it is

The same client as [AirFrameXR for Meta Quest](https://github.com/jfbobier/airframexr-metaquest) (one code base, see
[`README-QUEST.md`](README-QUEST.md)), built as a native program for the Frame's SteamOS:

- **Native Linux arm64, on SteamVR's OpenXR runtime on the headset.** Not an Android APK: Valve's Android layer on the Frame
  (Lepton) has software video decoders only, too slow for the stream. The program loads SteamVR's own OpenXR loader and renders
  with Vulkan, as the Quest client does.
- **Hardware HEVC decoding through V4L2.** The Frame's video decoder (Qualcomm Iris, `/dev/video-dec0`) is driven directly. Its
  pictures are asked for as plain NV12 (8-bit) or P010 (10-bit) and handed to the GPU as dmabufs, without a CPU copy.
- **The Quest renderer, with one new step.** The decoded picture's two planes are imported into Vulkan with their exact layout and
  converted to RGB in a small shader (BT.709, the range the stream declares). Everything after that, the reprojection and the
  foveated-encoding decoding, is the Quest client's code.
- **Built for SteamOS of any age.** Cross-compiled against Valve's Steam Runtime 3 arm64 SDK: the program needs glibc 2.30 and
  ALSA, nothing else.

## Status

| Part | State |
| --- | --- |
| Builds for the Frame (aarch64 Linux) and still for the Quest (Android) | done, compile checked |
| Starts, logs, looks for SteamVR's OpenXR loader | checked under QEMU on a PC (no runtime there, so it stops at that step) |
| OpenXR session on SteamVR, the welcome panel, controllers | not tried |
| Steam Frame controller profile: Touch inputs from the Frame's buttons, plus the d-pad, View and bumpers sent to the streamer (the streamer does not use those three yet) | built, not tried |
| Hardware decoding (V4L2) and the GPU import of its pictures | not tried |
| Sound and microphone (ALSA, through SteamOS's PipeWire) | not tried |

The open questions, and the log lines that answer them, are listed in [`steam_frame/TESTING.md`](steam_frame/TESTING.md).

## Install

Steam Frame with Developer Mode on: see [`steam_frame/TESTING.md`](steam_frame/TESTING.md). Releases are a `.tar.gz` with the
program, a launcher that keeps a log, and an install script.

## Build

Linux or WSL with `clang`, the `aarch64-linux-gnu` binutils and kernel headers (Arch: `aarch64-linux-gnu-gcc`,
`aarch64-linux-gnu-linux-api-headers`; Debian/Ubuntu: `binutils-aarch64-linux-gnu`, `linux-libc-dev-arm64-cross`), Docker, and
the Rust `aarch64-unknown-linux-gnu` target.

```
git submodule update --init openvr
steam_frame/make_sysroot.sh        # once: Valve's Steam Runtime 3 arm64 SDK as a sysroot (3.3 GB download)
steam_frame/build.sh               # build/steam-frame/airframexr-steamframe-<version>-arm64.tar.gz
```

The program is the `alvr_client_steamframe` crate; nearly all of its code is shared with the Quest client
(`alvr_client_openxr`, `alvr_client_core`, `alvr_graphics`). The Linux-only parts are the V4L2 decoder
(`alvr/client_core/src/video_decoder/linux.rs`) and the dmabuf import in the staging pass (`alvr/graphics/src/staging.rs`,
`staging_fragment_yuv.frag`). The Quest APK builds as before (`README-QUEST.md`).

## Credits

A fork of **[ALVR](https://github.com/alvr-org/ALVR)** at tag `v20.14.1`, speaking the ALVR protocol version 20: the streaming
protocol, the client core, the OpenXR client, the foveated-encoding decoding, the tracking and input code and the build system are
the work of polygraphene and the alvr-org contributors ([`README-ALVR.md`](README-ALVR.md)). AirFrameXR is an independent project,
not affiliated with the ALVR project or with Valve.

The V4L2 calls go through **[v4l2r](https://github.com/Gnurou/v4l2r)** (MIT). What other projects found on the Frame (the decoder
device, no Vulkan Video, the 144 Hz listing, the stock ALVR client's failure in Lepton) guided the design; no code was taken from
them.

## Privacy

The app collects, stores and sends no personal data and makes no internet connection: it talks only to the AirFrameXR streamer
on your PC, over your own network (as the Quest client, [`PRIVACY.md`](PRIVACY.md)).

## License

MIT, as ALVR (see `LICENSE`, which keeps the original copyright holders).
