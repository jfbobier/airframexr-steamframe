# Testing the AirFrameXR client on a Steam Frame

**This build has never run on a Steam Frame.** It was compiled for the headset and its start was checked
under emulation on a PC; nothing past that has been tried. Your report decides what gets fixed first.

## What you need

- A Windows PC with an NVIDIA RTX card and the [AirFrameXR](https://github.com/jfbobier/AirFrameXR) streamer
  (2.0.1 or newer).
- A Steam Frame with **Developer Mode** on (Settings > System > Developer Mode) and SteamVR running.
- The PC and the Frame on the same network.

## Install

1. Get `airframexr-steamframe-<version>-arm64.tar.gz` onto the Frame: download it in the headset's
   browser, or copy it over SSH (`sudo systemctl enable --now sshd` and `passwd` on the Frame, then
   `scp airframexr-steamframe-*.tar.gz <user>@<frame-ip>:` from the PC).
2. In a terminal on the Frame (or over SSH):

   ```
   tar xzf airframexr-steamframe-*-arm64.tar.gz
   ./airframexr-steamframe-*-arm64/install.sh
   ```

3. In Steam: **Add a Non-Steam Game**, pick **AirFrameXR**, then start it from the library.
4. On the PC, open the streamer and use **Find headset**: the Frame shows up as a headset with a
   `.client` name. Trust it.

## What to report

- Did the AirFrameXR welcome panel appear in the headset?
- Did the stream start? Is the picture right: both eyes, normal colours, no green or garbled areas?
- Do the controllers work, and do they look where your hands are? X and Y (right controller) act as the
  Touch controller's X and Y, and Menu as its menu button, so games made for Quest controllers get them.
  The d-pad, View and the bumpers are sent to the PC but the streamer does not use them yet.
- Sound from the PC, and your microphone on the PC?

Open an issue at <https://github.com/jfbobier/airframexr-steamframe/issues>, one per test session, and attach these files, even
when everything works:

- `~/.local/state/airframexr/steamframe.log` (this run) and `steamframe.previous.log` (the run before),
  on the Frame;
- the streamer's log, on the PC.

## What the log will tell us

These are the open questions; the client writes the answers to its log by itself.

| Question | Log lines |
| --- | --- |
| Which video decoder the Frame offers, and its formats | `V4L2 decoder ...`, `VideoOutputMplane format ...`, `VideoCaptureMplane format ...` |
| Whether the decoder can hand out a plain (linear) 10-bit picture | `Decoder picture ...`, `Decoder output set ...`, `Picture layout ...` |
| Whether the GPU accepts the decoder's buffers | errors starting with `vkCreateImage (dmabuf` or `vkAllocateMemory (dmabuf import)` |
| The display rate SteamVR runs | `Display refresh rates listed ... running at ...` |
| Where SteamVR's OpenXR loader is | `OpenXR loader: ...` |
| Whether the Frame's own controller profile is used | `Steam Frame controller bindings suggested` or `... refused`, then `Interaction profile /user/hand/left: ...` |

## Experimental: AV1 (10-bit)

Off by default (the client announces HEVC only). To try AV1, start the client with
`AIRFRAMEXR_FRAME_AV1=1`. It then announces AV1 only if the V4L2 decoder lists `AV01` (SteamOS 0.5.10
or newer; older builds do not offer it, the log says `the decoder offers AV1: false`). The streamer
(AirFrameXR) must be set to AV1 as well. In the log, look for `Decoder codec AV1: stream is 10-bit`,
then `Decoder output set ... P010`. If the decoder only offers compressed `Q10C`, the client stops
with an explicit message: please send that log.

If the client cannot find SteamVR's OpenXR loader, set its path in `AIRFRAMEXR_OPENXR_LOADER`; if the
decoder is not `/dev/video-dec0`, set `AIRFRAMEXR_V4L2_DECODER`.
