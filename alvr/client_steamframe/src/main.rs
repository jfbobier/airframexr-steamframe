//! AirFrameXR client for the Steam Frame: a native Linux arm64 OpenXR program that runs on
//! SteamVR's runtime on the headset. Everything lives in `alvr_client_openxr`; this is only the
//! process entry point (the Quest APK enters through `android_main` instead).

#[cfg(target_os = "linux")]
fn main() {
    alvr_client_openxr::entry_point();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The Steam Frame client is built for Linux (aarch64-unknown-linux-gnu) only.");
}
