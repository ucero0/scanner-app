//! Raw video from the scanner's cameras, through Windows Media Foundation.
//!
//! Frames are passed on exactly as the scanner sent them. A dedicated thread
//! receives them, so slow processing drops frames instead of blocking capture.
//!
//! Windows reports each frame through a callback, so nothing hangs while a
//! camera is silent, as Full-field HD is between shots. Closing follows the
//! order of Revo Scan's SDK, see [`close`].

#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{
    Receiver, RecvTimeoutError, SendTimeoutError, Sender, TrySendError, bounded, unbounded,
};
use device_api::{RawFrame, UsbId, VideoCamera, VideoError, VideoFormat};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{GUID, HRESULT, PWSTR, Ref, implement};

use crate::programs::running_program;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Two seconds at full speed, or 680 MB when full. Pauses of the disk can last
/// most of a second.
const QUEUE_FRAMES: usize = 176;
/// How soon the capture thread notices that it should stop.
const STOP_CHECK: Duration = Duration::from_millis(20);
/// For Windows to cancel the reads that wait for a frame.
const FLUSH_PATIENCE: Duration = Duration::from_secs(1);
/// For the whole camera to close. Leaving it half closed is worse than waiting.
const CLOSE_PATIENCE: Duration = Duration::from_secs(5);

/// An error inside this module. It takes over those of Windows, which the
/// general [`VideoError`] must not know.
struct Failure(VideoError);

impl From<VideoError> for Failure {
    fn from(error: VideoError) -> Self {
        Self(error)
    }
}

impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        Self(VideoError::System(error.to_string()))
    }
}

/// Part of the Windows device path that identifies this camera.
fn path_marker(camera: VideoCamera) -> String {
    let UsbId { vendor, product } = camera.usb_id;
    format!(
        "vid_{vendor:04x}&pid_{product:04x}&mi_{:02x}",
        camera.interface
    )
}

/// Lists the formats a camera offers, without starting its video.
pub fn video_formats(camera: VideoCamera) -> Result<Vec<VideoFormat>, VideoError> {
    // A separate thread keeps COM settings away from the caller's thread.
    thread::spawn(move || {
        let _session = Session::start()?;
        let source = open_source(camera)?;
        let reader = open_reader(&source, None)?;
        let types = native_types(&reader)?;
        Ok(types.into_iter().map(|(format, _)| format).collect())
    })
    .join()
    .unwrap_or(Err(Failure(VideoError::Ended)))
    .map_err(|failure| failure.0)
}

/// A running video stream. Dropping it stops the camera.
pub struct VideoStream {
    frames: Receiver<Result<RawFrame, VideoError>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl VideoStream {
    pub fn start(camera: VideoCamera, format: &VideoFormat) -> Result<Self, VideoError> {
        let running = running_program(camera.rivals).map_err(|e| Failure::from(e).0)?;
        if let Some(program) = running {
            return Err(VideoError::InUse(program));
        }
        let format = format.clone();
        Self::receive(VIDEO, move |callback| {
            let source = open_source(camera)?;
            let reader = open_reader(&source, Some(callback))?;
            let (_, media_type) = native_types(&reader)?
                .into_iter()
                .find(|(f, _)| *f == format)
                .ok_or(VideoError::UnsupportedFormat)?;
            // Selecting one of the camera's own types avoids any conversion.
            // SAFETY: the reader and media type are valid.
            unsafe { reader.SetCurrentMediaType(VIDEO, None, &media_type)? };
            Ok(Opened { reader, source })
        })
    }

    /// `open` runs on the thread that receives the frames.
    fn receive(
        stream: u32,
        open: impl FnOnce(IMFSourceReaderCallback) -> Result<Opened, Failure> + Send + 'static,
    ) -> Result<Self, VideoError> {
        let (frames_in, frames) = bounded(QUEUE_FRAMES);
        let (ready_in, ready) = bounded(1);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let stop = stop.clone();
            move || capture(stream, open, &ready_in, &frames_in, &stop)
        });
        ready.recv().unwrap_or(Err(VideoError::Ended))?;
        Ok(Self {
            frames,
            stop,
            thread: Some(thread),
        })
    }

    /// Waits for the next frame, up to `timeout`.
    pub fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        match self.frames.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(VideoError::Stalled(timeout)),
            Err(RecvTimeoutError::Disconnected) => Err(VideoError::Ended),
        }
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if !finishes_within(&thread, CLOSE_PATIENCE) {
            tracing::warn!("the camera did not stop in time");
            return;
        }
        let _ = thread.join();
    }
}

fn finishes_within(thread: &JoinHandle<()>, limit: Duration) -> bool {
    let start = Instant::now();
    while !thread.is_finished() {
        if start.elapsed() > limit {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// A camera. Dropping it closes the connection, but doesn't stop its video.
struct Source(IMFMediaSource);

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: the source is valid; shutting down twice only returns an error.
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// The reader is dropped first, because it uses the source.
struct Opened {
    reader: IMFSourceReader,
    source: Source,
}

/// What Windows reports about a stream.
enum Report {
    /// The answer to one request. `None` is an event without an image.
    Read(Result<Option<Image>, VideoError>),
    /// All open requests are cancelled.
    Flushed,
}

struct Image {
    time: Duration,
    data: Vec<u8>,
}

/// Windows calls it on threads of its own.
#[implement(IMFSourceReaderCallback)]
struct Callback(Sender<Report>);

impl IMFSourceReaderCallback_Impl for Callback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _: u32,
        flags: u32,
        time: i64,
        sample: Ref<IMFSample>,
    ) -> windows::core::Result<()> {
        let image = read_image(status, flags, time, sample.as_ref());
        // Nobody listens any more once the camera is closed.
        let _ = self.0.send(Report::Read(image.map_err(|f| f.0)));
        Ok(())
    }

    fn OnFlush(&self, _: u32) -> windows::core::Result<()> {
        let _ = self.0.send(Report::Flushed);
        Ok(())
    }

    fn OnEvent(&self, _: u32, _: Ref<IMFMediaEvent>) -> windows::core::Result<()> {
        Ok(())
    }
}

fn capture(
    stream: u32,
    open: impl FnOnce(IMFSourceReaderCallback) -> Result<Opened, Failure>,
    ready: &Sender<Result<(), VideoError>>,
    frames: &Sender<Result<RawFrame, VideoError>>,
    stop: &AtomicBool,
) {
    let (reports_in, reports) = unbounded();
    let opened =
        Session::start().and_then(|session| Ok((open(Callback(reports_in).into())?, session)));
    // The session is dropped last.
    let (opened, _session) = match opened {
        Ok(parts) => parts,
        Err(Failure(error)) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    if let Err(Failure(error)) = pass_on(&opened.reader, stream, &reports, frames, stop) {
        // Errors must arrive even when the queue is full.
        let mut item = Err(error);
        while !stop.load(Ordering::Relaxed) {
            match frames.send_timeout(item, STOP_CHECK) {
                Err(SendTimeoutError::Timeout(unsent)) => item = unsent,
                Ok(()) | Err(SendTimeoutError::Disconnected(_)) => break,
            }
        }
    }
    close(opened, stream, &reports);
}

/// Returns without an error when it was stopped.
fn pass_on(
    reader: &IMFSourceReader,
    stream: u32,
    reports: &Receiver<Report>,
    frames: &Sender<Result<RawFrame, VideoError>>,
    stop: &AtomicBool,
) -> Result<(), Failure> {
    let mut number = 0;
    request(reader, stream)?;
    while !stop.load(Ordering::Relaxed) {
        let image = match reports.recv_timeout(STOP_CHECK) {
            Ok(Report::Read(image)) => image?,
            Ok(Report::Flushed) | Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(VideoError::Ended.into()),
        };
        request(reader, stream)?;
        let Some(Image { time, data }) = image else {
            continue;
        };
        let frame = RawFrame { number, time, data };
        number += 1;
        match frames.try_send(Ok(frame)) {
            // A frame lost because processing was too slow leaves a gap in the
            // numbers.
            Ok(()) | Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => return Ok(()),
        }
    }
    Ok(())
}

/// Asks for one frame, which arrives at the callback.
fn request(reader: &IMFSourceReader, stream: u32) -> Result<(), Failure> {
    // SAFETY: the reader is valid. With a callback, all results must be left out.
    unsafe { reader.ReadSample(stream, 0, None, None, None, None)? };
    Ok(())
}

/// Cancels the open requests, lets go of the reader, stops the camera and closes
/// it. Revo Scan's SDK uses the same order. Our app once left out the first and
/// third step, and the computer's USB controller failed at the next start (story
/// D-06).
fn close(Opened { reader, source }: Opened, stream: u32, reports: &Receiver<Report>) {
    // SAFETY: the reader is valid.
    match unsafe { reader.Flush(stream) } {
        Ok(()) => {
            let end = Instant::now() + FLUSH_PATIENCE;
            // Frames that came in the meantime are dropped.
            while let Ok(Report::Read(_)) = reports.recv_deadline(end) {}
        }
        Err(error) => tracing::warn!(%error, "could not cancel the video"),
    }
    drop(reader);
    // SAFETY: the source is valid.
    if let Err(error) = unsafe { source.0.Stop() } {
        tracing::warn!(%error, "could not stop the video");
    }
    drop(source);
    tracing::info!("the video was stopped");
}

/// Returns `None` when Windows reports an event without an image.
fn read_image(
    status: HRESULT,
    flags: u32,
    time: i64,
    sample: Option<&IMFSample>,
) -> Result<Option<Image>, Failure> {
    status.ok()?;
    let ended = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
    if flags & ended as u32 != 0 {
        return Err(VideoError::Ended.into());
    }
    let Some(sample) = sample else {
        return Ok(None);
    };
    // SAFETY: between Lock and Unlock, `start` points to `length` readable bytes.
    let data = unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut start = std::ptr::null_mut();
        let mut length = 0;
        buffer.Lock(&mut start, None, Some(&mut length))?;
        let data = std::slice::from_raw_parts(start, length as usize).to_vec();
        buffer.Unlock()?;
        data
    };
    Ok(Some(Image {
        time: Duration::from_nanos(time.max(0) as u64 * 100),
        data,
    }))
}

/// Keeps COM and Media Foundation running on the current thread.
struct Session;

impl Session {
    fn start() -> Result<Self, Failure> {
        // SAFETY: both calls are paired with the ones in `drop`.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: paired with the calls in `start`, on the same thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn open_source(camera: VideoCamera) -> Result<Source, Failure> {
    // SAFETY: Windows returns an array of `count` entries that we take over and
    // free, and strings that we free after copying them.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or(VideoError::NotFound)?;
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut list = std::ptr::null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
        let marker = path_marker(camera);
        let mut found = None;
        for i in 0..count as usize {
            let Some(device) = list.add(i).read() else {
                continue;
            };
            if found.is_none() && device_path(&device).contains(&marker) {
                found = Some(device);
            }
        }
        CoTaskMemFree(Some(list.cast()));
        let found = found.ok_or(VideoError::NotFound)?;
        Ok(Source(found.ActivateObject()?))
    }
}

fn device_path(device: &IMFActivate) -> String {
    let key = &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK;
    let mut text = PWSTR::null();
    let mut length = 0;
    // SAFETY: on success `text` is a valid string that we must free.
    unsafe {
        if device
            .GetAllocatedString(key, &mut text, &mut length)
            .is_err()
        {
            return String::new();
        }
        let path = text.to_string().unwrap_or_default().to_ascii_lowercase();
        CoTaskMemFree(Some(text.0.cast()));
        path
    }
}

/// The reader leaves the source open when it is dropped, so that [`close`] can
/// stop it in between.
fn open_reader(
    source: &Source,
    callback: Option<IMFSourceReaderCallback>,
) -> Result<IMFSourceReader, Failure> {
    // SAFETY: the source, the attributes and the callback are valid.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 2)?;
        let attributes = attributes.ok_or(VideoError::Ended)?;
        attributes.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)?;
        if let Some(callback) = callback {
            attributes.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &callback)?;
        }
        Ok(MFCreateSourceReaderFromMediaSource(&source.0, &attributes)?)
    }
}

fn native_types(reader: &IMFSourceReader) -> Result<Vec<(VideoFormat, IMFMediaType)>, Failure> {
    let mut types = Vec::new();
    for index in 0.. {
        // SAFETY: the reader is valid, and so is every type it returns.
        unsafe {
            let media_type = match reader.GetNativeMediaType(VIDEO, index) {
                Ok(t) => t,
                Err(e) if e.code() == MF_E_NO_MORE_TYPES => break,
                Err(e) => return Err(e.into()),
            };
            let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let rate = media_type.GetUINT64(&MF_MT_FRAME_RATE)?;
            let format = VideoFormat {
                encoding: encoding_name(&media_type.GetGUID(&MF_MT_SUBTYPE)?),
                width: (size >> 32) as u32,
                height: size as u32,
                frame_rate: (rate >> 32) as f64 / f64::from((rate as u32).max(1)),
            };
            types.push((format, media_type));
        }
    }
    Ok(types)
}

/// Video type identifiers start with their four-letter code.
fn encoding_name(id: &GUID) -> String {
    let code = id.data1.to_le_bytes();
    if code.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
        String::from_utf8_lossy(&code).trim_end().to_owned()
    } else {
        format!("{id:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

    /// A sound file stands in for a camera: Windows reads both the same way.
    fn sound(samples: u32) -> Vec<u8> {
        let size = samples * 2;
        let mut file = b"RIFF".to_vec();
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        // Plain samples, one channel.
        file.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
        file.extend([48_000u32, 96_000].iter().flat_map(|v| v.to_le_bytes()));
        file.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend((0..samples).flat_map(|i| (i as u16).to_le_bytes()));
        file
    }

    fn play(path: &std::path::Path) -> VideoStream {
        let url = windows::core::HSTRING::from(path);
        VideoStream::receive(AUDIO, move |callback| {
            // SAFETY: every pointer refers to a local variable that outlives the
            // call.
            let source = unsafe {
                let mut kind = MF_OBJECT_TYPE::default();
                let mut found = None;
                let resolver = MFCreateSourceResolver()?;
                let flags = MF_RESOLUTION_MEDIASOURCE.0 as u32;
                resolver.CreateObjectFromURL(&url, flags, None, &mut kind, &mut found)?;
                windows::core::Interface::cast(&found.ok_or(VideoError::NotFound)?)?
            };
            let source = Source(source);
            let reader = open_reader(&source, Some(callback))?;
            Ok(Opened { reader, source })
        })
        .unwrap()
    }

    #[test]
    fn frames_arrive_unchanged_until_the_end() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sound.wav");
        let file = sound(100_000);
        std::fs::write(&path, &file).unwrap();
        let stream = play(&path);
        let mut data = Vec::new();
        for number in 0.. {
            match stream.next_frame(Duration::from_secs(5)) {
                Ok(frame) => {
                    assert_eq!(frame.number, number);
                    data.extend(frame.data);
                }
                Err(VideoError::Ended) => break,
                Err(error) => panic!("{error}"),
            }
        }
        assert!(data == file[44..]);
    }

    #[test]
    fn a_stream_that_is_dropped_closes_at_once_and_completely() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sound.wav");
        std::fs::write(&path, sound(5_000_000)).unwrap();
        for _ in 0..3 {
            let stream = play(&path);
            stream.next_frame(Duration::from_secs(5)).unwrap();
            let start = Instant::now();
            drop(stream);
            assert!(start.elapsed() < FLUSH_PATIENCE, "{:?}", start.elapsed());
        }
        // Windows refuses this while anything still has the file open.
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn names_known_encodings() {
        assert_eq!(encoding_name(&MFVideoFormat_YUY2), "YUY2");
        assert_eq!(encoding_name(&MFVideoFormat_MJPG), "MJPG");
    }
}
