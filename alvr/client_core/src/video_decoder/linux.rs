//! Steam Frame (SteamOS on a Snapdragon): hardware decoding with the V4L2 stateful decoder
//! (Qualcomm Iris, `/dev/video-dec0`), the Linux counterpart of `android.rs` (MediaCodec).
//!
//! Bitstream goes into the OUTPUT queue (mmapped buffers, filled by the sink). Decoded pictures come
//! out of the CAPTURE queue as linear NV12 (8 bit) or P010 (10 bit) buffers, exported once as dmabufs
//! and handed to the staging pass as `alvr_graphics::DmabufFrame`. A capture buffer goes back to the
//! decoder only when both the frame queue and the staging pass (after the GPU read it) let go of it.
//!
//! The ioctls go through `v4l2r` (ChromeOS's V4L2 bindings). Written without a device: every
//! decision the driver makes (formats, layout, buffer counts) is logged for the first tester.

use super::VideoDecoderConfig;
use alvr_common::{
    anyhow::{anyhow, bail, Context, Result},
    error, info,
    parking_lot::{Condvar, Mutex},
    warn, RelaxedAtomic,
};
use alvr_graphics::{DmabufFrame, DmabufPlane};
use alvr_session::CodecType;
use nix::poll::{poll, PollFd, PollFlags, PollTimeout};
use std::{
    collections::{HashMap, VecDeque},
    ffi::c_void,
    fs::{File, OpenOptions},
    os::{
        fd::{AsRawFd, OwnedFd, RawFd},
        unix::fs::OpenOptionsExt,
    },
    path::PathBuf,
    sync::{mpsc, Arc, Weak},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use v4l2r::{
    bindings,
    ioctl::{
        self, DqBufIoctlError, Event, EventType, ExpbufFlags, FormatIterator, IoctlConvertError,
        MemoryConsistency, PlaneMapping, SelectionTarget, SelectionType, SubscribeEventFlags,
        V4l2Buffer, V4l2PlanesWithBacking,
    },
    memory::MemoryType,
    Format, PixelFormat, PlaneLayout, QueueType,
};

const NV12: PixelFormat = PixelFormat::from_fourcc(b"NV12");
const P010: PixelFormat = PixelFormat::from_fourcc(b"P010");
// Qualcomm's UBWC-compressed layouts: what Iris may prefer, but not something we can sample
const QC08C: PixelFormat = PixelFormat::from_fourcc(b"Q08C");
const QC10C: PixelFormat = PixelFormat::from_fourcc(b"Q10C");

// v4l2-controls.h (V4L2_CID_CODEC_BASE + 653/654, V4L2_CID_BASE + 39)
const CID_DEC_DISPLAY_DELAY: u32 = 0x0099_0900 + 653;
const CID_DEC_DISPLAY_DELAY_ENABLE: u32 = 0x0099_0900 + 654;
const CID_MIN_BUFFERS_FOR_CAPTURE: u32 = 0x0098_0900 + 39;

const OUTPUT_BUFFERS: u32 = 8;
// Largest compressed frame expected (IDR at full bitrate); the driver may round it up
const OUTPUT_BUFFER_SIZE: u32 = 8 << 20;
// Capture buffers on top of the decoder's own minimum: the frame queue plus the staging pass's
// frames in flight
const EXTRA_CAPTURE_BUFFERS: u32 = 6;

fn decoder_path() -> Result<PathBuf> {
    if let Ok(path) = std::env::var("AIRFRAMEXR_V4L2_DECODER") {
        return Ok(PathBuf::from(path));
    }
    let default = PathBuf::from("/dev/video-dec0");
    if default.exists() {
        return Ok(default);
    }
    bail!("No V4L2 decoder: /dev/video-dec0 does not exist (set AIRFRAMEXR_V4L2_DECODER)")
}

fn codec_fourcc(codec: CodecType) -> PixelFormat {
    match codec {
        CodecType::H264 => PixelFormat::from_fourcc(b"H264"),
        CodecType::Hevc => PixelFormat::from_fourcc(b"HEVC"),
        CodecType::AV1 => PixelFormat::from_fourcc(b"AV01"),
    }
}

/// Whether the V4L2 decoder accepts `codec` on its bitstream queue. Run once at start to build the
/// capabilities we announce: the driver is the source of truth, never the headset model (Valve's
/// Iris fork exposed no AV1 before SteamOS 0.5.10). Says nothing about the bit depth: that is only
/// known when a stream's source change event arrives.
pub fn decoder_offers(codec: CodecType) -> bool {
    match Device::open() {
        Ok(device) => device.log_formats(device.output).contains(&codec_fourcc(codec)),
        Err(e) => {
            warn!("V4L2 decoder probe: {e:#}");
            false
        }
    }
}

fn timeval_of(timestamp: Duration) -> bindings::timeval {
    bindings::timeval {
        tv_sec: timestamp.as_secs() as _,
        tv_usec: timestamp.subsec_micros() as _,
    }
}

// The decoder carries timestamps in microseconds; ALVR identifies frames by nanoseconds.
fn micros_of(tv: bindings::timeval) -> u64 {
    tv.tv_sec as u64 * 1_000_000 + tv.tv_usec as u64
}

struct RawFdRef(RawFd);

impl AsRawFd for RawFdRef {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

struct Device {
    file: File,
    output: QueueType,
    capture: QueueType,
}

impl Device {
    fn open() -> Result<Self> {
        let path = decoder_path()?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)
            .with_context(|| format!("open {}", path.display()))?;

        let caps: ioctl::Capability = ioctl::querycap(&file).context("VIDIOC_QUERYCAP")?;
        let device_caps = caps.device_caps();
        info!(
            "V4L2 decoder {}: driver {}, card {}, caps {device_caps}",
            path.display(),
            caps.driver,
            caps.card
        );
        let (output, capture) = if device_caps.contains(ioctl::Capabilities::VIDEO_M2M_MPLANE) {
            (QueueType::VideoOutputMplane, QueueType::VideoCaptureMplane)
        } else if device_caps.contains(ioctl::Capabilities::VIDEO_M2M) {
            (QueueType::VideoOutput, QueueType::VideoCapture)
        } else {
            bail!("{} is not a memory-to-memory device", path.display());
        };

        Ok(Self {
            file,
            output,
            capture,
        })
    }

    fn log_formats(&self, queue: QueueType) -> Vec<PixelFormat> {
        let formats = FormatIterator::new(&self.file, queue)
            .map(|desc| {
                info!("  {queue:?} format {} ({})", desc.pixelformat, desc.description);
                desc.pixelformat
            })
            .collect();
        formats
    }

    // VIDIOC_S_FMT's wrapper wants `&mut`; the device is shared between threads
    fn raw_fd(&self) -> RawFdRef {
        RawFdRef(self.file.as_raw_fd())
    }

    fn new_buffer(&self, queue: QueueType, index: u32) -> V4l2Buffer {
        V4l2Buffer::new(queue, index, MemoryType::Mmap)
    }
}

/// Bitstream side, shared by the sink (network thread) and the decoder thread.
struct OutputQueue {
    mappings: Vec<PlaneMapping>,
    free: Vec<usize>,
    // microsecond key -> exact ALVR timestamp
    timestamps: HashMap<u64, Duration>,
}

struct Shared {
    device: Device,
    output: Mutex<OutputQueue>,
}

impl Shared {
    // Takes back the bitstream buffers the decoder has consumed.
    fn reclaim_output(&self, output: &mut OutputQueue) {
        loop {
            match ioctl::dqbuf::<V4l2Buffer>(&self.device.file, self.device.output) {
                Ok(buffer) => output.free.push(buffer.index() as usize),
                Err(IoctlConvertError::IoctlError(DqBufIoctlError::NotReady)) => break,
                Err(e) => {
                    warn!("V4L2 output dequeue: {e}");
                    break;
                }
            }
        }
    }

    fn queue_bitstream(&self, timestamp: Duration, data: &[u8]) -> Result<bool> {
        let mut output = self.output.lock();
        self.reclaim_output(&mut output);

        let Some(index) = output.free.pop() else {
            return Ok(false);
        };
        let length = output.mappings[index].len();
        if data.len() > length {
            output.free.push(index);
            bail!(
                "Frame of {} bytes does not fit the decoder's {length} byte buffers",
                data.len()
            );
        }
        output.mappings[index][..data.len()].copy_from_slice(data);
        let length = length as u32;

        let mut buffer = self.device.new_buffer(self.device.output, index as u32);
        {
            let plane = buffer.get_first_plane_mut();
            *plane.bytesused = data.len() as u32;
            *plane.length = length;
        }
        let tv = timeval_of(timestamp);
        buffer.set_timestamp(tv);

        if output.timestamps.len() > 256 {
            // frames the decoder dropped: forget the oldest
            let oldest = *output.timestamps.keys().min().unwrap();
            output.timestamps.remove(&oldest);
        }
        output.timestamps.insert(micros_of(tv), timestamp);

        if let Err(e) = ioctl::qbuf::<_, ()>(&self.device.file, buffer) {
            output.free.push(index);
            bail!("V4L2 output queue: {e}");
        }

        Ok(true)
    }
}

pub struct VideoDecoderSink {
    shared: Arc<Shared>,
}

impl VideoDecoderSink {
    // Returns false if no bitstream buffer is free (the caller drops the frame), like MediaCodec's
    // TryAgainLater on Android.
    pub fn push_frame_nal(&mut self, timestamp: Duration, data: &[u8]) -> Result<bool> {
        self.shared.queue_bitstream(timestamp, data)
    }
}

/// Requeues a capture buffer when the last holder (frame queue, staging pass) lets go of it.
struct CaptureHold {
    generation: u64,
    index: u32,
    release: Mutex<mpsc::Sender<(u64, u32)>>,
}

impl Drop for CaptureHold {
    fn drop(&mut self) {
        self.release
            .lock()
            .send((self.generation, self.index))
            .ok();
    }
}

struct QueuedFrame {
    timestamp: Duration,
    // boxed: the renderer keeps a pointer to it until its next call
    frame: Box<DmabufFrame>,
    in_use: bool,
}

/// The decoded picture layout and the exported buffers of one capture setup.
struct CaptureState {
    generation: u64,
    width: u32,
    height: u32,
    ten_bit: bool,
    luma_offset_pitch: (u64, u64),
    chroma_offset_pitch: (u64, u64),
    // per buffer: luma dmabuf, chroma dmabuf (the same one when the format is contiguous)
    buffers: Vec<(Arc<OwnedFd>, Arc<OwnedFd>)>,
}

pub struct VideoDecoderSource {
    running: Arc<RelaxedAtomic>,
    decoder_thread: Option<JoinHandle<()>>,
    frame_queue: Arc<Mutex<VecDeque<QueuedFrame>>>,
    config: VideoDecoderConfig,
    buffering_running_average: f32,
}

impl VideoDecoderSource {
    /// Same contract as Android: the returned frame stays valid until the next call.
    pub fn dequeue_frame(&mut self) -> Option<(Duration, *mut c_void)> {
        let mut queue = self.frame_queue.lock();

        if queue.front().is_some_and(|frame| frame.in_use) {
            queue.pop_front();
        }

        self.buffering_running_average = self.buffering_running_average
            * self.config.buffering_history_weight
            + queue.len() as f32 * (1. - self.config.buffering_history_weight);
        if self.buffering_running_average > self.config.max_buffering_frames {
            queue.pop_front();
        }

        let queued = queue.front_mut()?;
        queued.in_use = true;
        let frame: *const DmabufFrame = &*queued.frame;

        Some((queued.timestamp, frame.cast_mut().cast()))
    }
}

impl Drop for VideoDecoderSource {
    fn drop(&mut self) {
        self.running.set(false);
        self.decoder_thread.take().map(|t| t.join());
    }
}

struct DecoderThread<F> {
    shared: Arc<Shared>,
    config: VideoDecoderConfig,
    frame_queue: Arc<Mutex<VecDeque<QueuedFrame>>>,
    frame_result_callback: Weak<F>,
    release_sender: mpsc::Sender<(u64, u32)>,
    release_receiver: mpsc::Receiver<(u64, u32)>,
    capture: Option<CaptureState>,
    capture_planes: usize,
    next_generation: u64,
}

impl<F: Fn(Result<Duration>) + Send + Sync + 'static> DecoderThread<F> {
    fn device(&self) -> &Device {
        &self.shared.device
    }

    /// Called on the decoder's source change event (stream start, resolution change): (re)builds
    /// the capture queue from the format the decoder found in the bitstream.
    fn setup_capture(&mut self) -> Result<()> {
        let device = &self.shared.device;

        if self.capture.take().is_some() {
            ioctl::streamoff(&device.file, device.capture).ok();
            // Pictures still held by the renderer stay valid: their dmabufs keep the memory. The
            // frame the renderer was handed stays in the queue (it holds a pointer to it).
            self.frame_queue.lock().retain(|frame| frame.in_use);
            ioctl::reqbufs::<()>(
                &device.file,
                device.capture,
                MemoryType::Mmap,
                0,
                MemoryConsistency::empty(),
            )
            .ok();
        }

        let decoded: Format =
            ioctl::g_fmt(&device.file, device.capture).context("VIDIOC_G_FMT capture")?;
        info!(
            "Decoder picture: {}x{} {} planes {:?}",
            decoded.width, decoded.height, decoded.pixelformat, decoded.plane_fmt
        );
        let offered = device.log_formats(device.capture);

        // The driver's own pick tells the bit depth; we need the linear layout of that depth.
        let ten_bit = [P010, QC10C, PixelFormat::from_fourcc(b"T010")]
            .contains(&decoded.pixelformat);
        let wanted = if ten_bit { P010 } else { NV12 };
        info!(
            "Decoder codec {:?}: stream is {}-bit (driver picked {})",
            self.config.codec,
            if ten_bit { 10 } else { 8 },
            decoded.pixelformat
        );
        if !offered.contains(&wanted) {
            bail!(
                "The decoder offers no linear {wanted} output for this stream (offered: {offered:?}). \
                 Compressed {} cannot be sampled.",
                if ten_bit { QC10C } else { QC08C }
            );
        }
        let format: Format = ioctl::s_fmt(
            &mut device.raw_fd(),
            (
                device.capture,
                &Format {
                    width: decoded.width,
                    height: decoded.height,
                    pixelformat: wanted,
                    plane_fmt: vec![],
                },
            ),
        )
        .context("VIDIOC_S_FMT capture")?;
        if format.pixelformat != wanted {
            bail!("The decoder refused {wanted}, it set {}", format.pixelformat);
        }
        info!(
            "Decoder output set: {}x{} {} planes {:?}",
            format.width, format.height, format.pixelformat, format.plane_fmt
        );

        // Visible area (the buffers are padded)
        let (width, height) = match ioctl::g_selection::<bindings::v4l2_rect>(
            &device.file,
            SelectionType::Capture,
            SelectionTarget::Compose,
        ) {
            Ok(rect) if rect.width > 0 && rect.height > 0 => {
                info!(
                    "Decoder visible rect: {}x{} at {},{}",
                    rect.width, rect.height, rect.left, rect.top
                );
                (rect.width, rect.height)
            }
            other => {
                warn!("VIDIOC_G_SELECTION compose: {other:?}, using the format size");
                (format.width, format.height)
            }
        };

        let (luma_offset_pitch, chroma_offset_pitch) = match format.plane_fmt.as_slice() {
            // NV12 / P010: chroma right after the (padded) luma plane, same pitch
            [PlaneLayout {
                bytesperline,
                sizeimage,
            }] => {
                let pitch = *bytesperline as u64;
                let chroma_offset = pitch * format.height as u64;
                let needed = chroma_offset + pitch * format.height.div_ceil(2) as u64;
                if needed > *sizeimage as u64 {
                    bail!("Unexpected layout: {needed} bytes needed, buffer is {sizeimage}");
                }
                ((0, pitch), (chroma_offset, pitch))
            }
            // NV12M / P010M style: one buffer per plane
            [luma, chroma, ..] => (
                (0, luma.bytesperline as u64),
                (0, chroma.bytesperline as u64),
            ),
            [] => bail!("The decoder reported no plane"),
        };
        info!("Picture layout: luma (offset, pitch) {luma_offset_pitch:?}, chroma {chroma_offset_pitch:?}");

        let min_buffers = ioctl::g_ctrl(&device.file, CID_MIN_BUFFERS_FOR_CAPTURE)
            .map(|count| count.max(1) as u32)
            .unwrap_or(4);
        let count: usize = ioctl::reqbufs(
            &device.file,
            device.capture,
            MemoryType::Mmap,
            min_buffers + EXTRA_CAPTURE_BUFFERS,
            MemoryConsistency::empty(),
        )
        .context("VIDIOC_REQBUFS capture")?;
        info!("Capture buffers: {count} (decoder minimum {min_buffers})");

        let separate_chroma = format.plane_fmt.len() > 1;
        self.capture_planes = format.plane_fmt.len();
        let mut buffers = vec![];
        for index in 0..count {
            let export = |plane| -> Result<Arc<OwnedFd>> {
                Ok(Arc::new(
                    ioctl::expbuf::<OwnedFd>(
                        &device.file,
                        device.capture,
                        index,
                        plane,
                        ExpbufFlags::CLOEXEC | ExpbufFlags::RDONLY,
                    )
                    .context("VIDIOC_EXPBUF")?,
                ))
            };
            let luma = export(0)?;
            let chroma = if separate_chroma {
                export(1)?
            } else {
                Arc::clone(&luma)
            };
            buffers.push((luma, chroma));
        }

        for index in 0..count as u32 {
            self.queue_capture(index)?;
        }
        ioctl::streamon(&device.file, device.capture).context("VIDIOC_STREAMON capture")?;

        self.next_generation += 1;
        self.capture = Some(CaptureState {
            generation: self.next_generation,
            width,
            height,
            ten_bit,
            luma_offset_pitch,
            chroma_offset_pitch,
            buffers,
        });

        Ok(())
    }

    fn queue_capture(&self, index: u32) -> Result<()> {
        let device = self.device();
        let mut buffer = device.new_buffer(device.capture, index);
        if device.capture.is_multiplanar() {
            buffer
                .set_num_planes(self.capture_planes)
                .map_err(|e| anyhow!("capture planes: {e:?}"))?;
        }
        ioctl::qbuf::<_, ()>(&device.file, buffer)
            .map_err(|e| anyhow!("V4L2 capture queue {index}: {e}"))
    }

    fn requeue_released(&self) {
        while let Ok((generation, index)) = self.release_receiver.try_recv() {
            if self
                .capture
                .as_ref()
                .is_some_and(|capture| capture.generation == generation)
            {
                if let Err(e) = self.queue_capture(index) {
                    error!("{e}");
                }
            }
        }
    }

    fn dequeue_pictures(&mut self) -> Result<()> {
        let available_buffering_frames = (2. * self.config.max_buffering_frames).ceil() as usize;

        loop {
            let device = self.device();
            let buffer = match ioctl::dqbuf::<V4l2Buffer>(&device.file, device.capture) {
                Ok(buffer) => buffer,
                Err(IoctlConvertError::IoctlError(DqBufIoctlError::NotReady)) => return Ok(()),
                Err(IoctlConvertError::IoctlError(DqBufIoctlError::Eos)) => return Ok(()),
                Err(e) => bail!("V4L2 capture dequeue: {e}"),
            };
            let index = buffer.index();

            let Some(capture) = &self.capture else {
                continue;
            };
            if buffer.has_error() || *buffer.get_first_plane().bytesused == 0 {
                warn!("Decoder returned an empty or corrupt picture");
                self.queue_capture(index)?;
                continue;
            }

            let key = micros_of(buffer.timestamp());
            let Some(timestamp) = self.shared.output.lock().timestamps.remove(&key) else {
                // the parameter sets buffer, or a picture we know nothing about
                self.queue_capture(index)?;
                continue;
            };

            if let Some(callback) = self.frame_result_callback.upgrade() {
                callback(Ok(timestamp));
            }

            let (luma_fd, chroma_fd) = &capture.buffers[index as usize];
            let frame = DmabufFrame {
                width: capture.width,
                height: capture.height,
                ten_bit: capture.ten_bit,
                luma: DmabufPlane {
                    fd: Arc::clone(luma_fd),
                    offset: capture.luma_offset_pitch.0,
                    row_pitch: capture.luma_offset_pitch.1,
                },
                chroma: DmabufPlane {
                    fd: Arc::clone(chroma_fd),
                    offset: capture.chroma_offset_pitch.0,
                    row_pitch: capture.chroma_offset_pitch.1,
                },
                hold: Arc::new(CaptureHold {
                    generation: capture.generation,
                    index,
                    release: Mutex::new(self.release_sender.clone()),
                }),
            };

            let mut queue = self.frame_queue.lock();
            if queue.len() > available_buffering_frames {
                warn!("Video frame queue overflow!");
                // never the frame the renderer is reading
                if let Some(position) = queue.iter().position(|frame| !frame.in_use) {
                    queue.remove(position);
                }
            }
            queue.push_back(QueuedFrame {
                timestamp,
                frame: Box::new(frame),
                in_use: false,
            });
        }
    }

    fn handle_events(&mut self) -> Result<()> {
        loop {
            match ioctl::dqevent::<Event>(&self.device().file) {
                Ok(Event::SrcChangeEvent(changes)) => {
                    info!("Decoder source change: {changes:?}");
                    self.setup_capture()?;
                }
                Ok(Event::Eos) => info!("Decoder end of stream"),
                Err(_) => return Ok(()),
            }
        }
    }

    fn run(mut self, running: Arc<RelaxedAtomic>) -> Result<()> {
        let mut last_poll_error = Instant::now() - Duration::from_secs(10);
        while running.value() {
            self.requeue_released();

            let revents = {
                let mut fds = [PollFd::new(
                    std::os::fd::AsFd::as_fd(&self.device().file),
                    PollFlags::POLLIN | PollFlags::POLLOUT | PollFlags::POLLPRI,
                )];
                match poll(&mut fds, PollTimeout::from(2u16)) {
                    Ok(0) => continue,
                    Ok(_) => fds[0].revents().unwrap_or(PollFlags::empty()),
                    Err(e) => bail!("poll: {e}"),
                }
            };

            if revents.contains(PollFlags::POLLPRI) {
                self.handle_events()?;
            }
            if revents.contains(PollFlags::POLLOUT) {
                let shared = Arc::clone(&self.shared);
                let mut output = shared.output.lock();
                shared.reclaim_output(&mut output);
            }
            if revents.contains(PollFlags::POLLIN) {
                self.dequeue_pictures()?;
            }
            if revents.contains(PollFlags::POLLERR) {
                // Expected until the capture queue streams (no source change yet); avoid spinning
                if self.capture.is_some() && last_poll_error.elapsed() > Duration::from_secs(1) {
                    warn!("V4L2 decoder poll error");
                    last_poll_error = Instant::now();
                }
                thread::sleep(Duration::from_millis(1));
            }
        }

        let device = self.device();
        ioctl::streamoff(&device.file, device.capture).ok();
        ioctl::streamoff(&device.file, device.output).ok();

        Ok(())
    }
}

fn open_decoder(config: &VideoDecoderConfig) -> Result<Shared> {
    let device = Device::open()?;
    let codec = codec_fourcc(config.codec);

    let offered = device.log_formats(device.output);
    if !offered.contains(&codec) {
        bail!("The V4L2 decoder does not decode {codec} (offered: {offered:?})");
    }
    if config.force_software_decoder {
        warn!("Software decoding is not available on the Steam Frame client; using the hardware decoder");
    }

    let format: Format = ioctl::s_fmt(
        &mut device.raw_fd(),
        (
            device.output,
            &Format {
                // the real size comes from the parameter sets (source change event)
                width: 1920,
                height: 1080,
                pixelformat: codec,
                plane_fmt: vec![PlaneLayout {
                    sizeimage: OUTPUT_BUFFER_SIZE,
                    bytesperline: 0,
                }],
            },
        ),
    )
    .context("VIDIOC_S_FMT output")?;
    info!("Decoder input: {} buffers of {:?}", format.pixelformat, format.plane_fmt);

    // Pictures out in decode order, right away (what vendor.qti-ext-dec-low-latency does with
    // MediaCodec). Not every driver has these controls.
    for (id, value, name) in [
        (CID_DEC_DISPLAY_DELAY_ENABLE, 1, "display delay enable"),
        (CID_DEC_DISPLAY_DELAY, 0, "display delay"),
    ] {
        if let Err(e) = ioctl::s_ctrl(&device.file, id, value) {
            info!("Decoder control {name} = {value} not applied: {e}");
        }
    }

    let count: usize = ioctl::reqbufs(
        &device.file,
        device.output,
        MemoryType::Mmap,
        OUTPUT_BUFFERS,
        MemoryConsistency::empty(),
    )
    .context("VIDIOC_REQBUFS output")?;

    let mut mappings = vec![];
    for index in 0..count {
        let buffer: V4l2Buffer =
            ioctl::querybuf(&device.file, device.output, index).context("VIDIOC_QUERYBUF")?;
        let (offset, length) = match buffer.planes_with_backing_iter() {
            V4l2PlanesWithBacking::Mmap(mut planes) => {
                let plane = planes.next().context("output buffer without plane")?;
                (plane.mem_offset(), *plane.length)
            }
            _ => bail!("output buffer is not mmap"),
        };
        mappings.push(ioctl::mmap(&device.file, offset, length).context("mmap output buffer")?);
    }

    ioctl::subscribe_event(
        &device.file,
        EventType::SourceChange(0),
        SubscribeEventFlags::empty(),
    )
    .context("VIDIOC_SUBSCRIBE_EVENT source change")?;
    ioctl::streamon(&device.file, device.output).context("VIDIOC_STREAMON output")?;

    Ok(Shared {
        device,
        output: Mutex::new(OutputQueue {
            free: (0..mappings.len()).rev().collect(),
            mappings,
            timestamps: HashMap::new(),
        }),
    })
}

// Create a sink/source pair
pub fn video_decoder_split(
    config: VideoDecoderConfig,
    config_nal: Vec<u8>,
    frame_result_callback: impl Fn(Result<Duration>) + Send + Sync + 'static,
) -> Result<(VideoDecoderSink, VideoDecoderSource)> {
    let running = Arc::new(RelaxedAtomic::new(true));
    let frame_queue = Arc::new(Mutex::new(VecDeque::new()));
    let ready = Arc::new((Mutex::new(None::<Result<Arc<Shared>, String>>), Condvar::new()));

    let decoder_thread = thread::spawn({
        let config = config.clone();
        let running = Arc::clone(&running);
        let frame_queue = Arc::clone(&frame_queue);
        let ready = Arc::clone(&ready);
        move || {
            let frame_result_callback = Arc::new(frame_result_callback);

            let shared = match open_decoder(&config).and_then(|shared| {
                let shared = Arc::new(shared);
                // The parameter sets first: the decoder answers with a source change event
                if !config_nal.is_empty() && !shared.queue_bitstream(Duration::ZERO, &config_nal)? {
                    bail!("no free decoder buffer for the parameter sets");
                }
                Ok(shared)
            }) {
                Ok(shared) => shared,
                Err(e) => {
                    *ready.0.lock() = Some(Err(format!("{e:#}")));
                    ready.1.notify_one();
                    return;
                }
            };
            // the parameter sets buffer produces no picture
            shared.output.lock().timestamps.clear();

            *ready.0.lock() = Some(Ok(Arc::clone(&shared)));
            ready.1.notify_one();

            let (release_sender, release_receiver) = mpsc::channel();
            let decoder = DecoderThread {
                shared,
                config,
                frame_queue: Arc::clone(&frame_queue),
                frame_result_callback: Arc::downgrade(&frame_result_callback),
                release_sender,
                release_receiver,
                capture: None,
                capture_planes: 1,
                next_generation: 0,
            };
            if let Err(e) = decoder.run(running) {
                frame_result_callback(Err(e));
            }
            frame_queue.lock().retain(|frame| frame.in_use);
        }
    });

    let shared = {
        let mut lock = ready.0.lock();
        while lock.is_none() {
            ready.1.wait(&mut lock);
        }
        lock.take().unwrap()
    };
    let shared = match shared {
        Ok(shared) => shared,
        Err(e) => {
            decoder_thread.join().ok();
            return Err(anyhow!("V4L2 decoder: {e}"));
        }
    };

    Ok((
        VideoDecoderSink { shared },
        VideoDecoderSource {
            running,
            decoder_thread: Some(decoder_thread),
            frame_queue,
            config,
            buffering_running_average: 0.0,
        },
    ))
}
