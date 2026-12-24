//! Raw video from the scanner's cameras, through Windows Media Foundation.
//!
//! Frames are passed on exactly as the scanner sent them. A dedicated thread
//! receives them, so slow processing drops frames instead of blocking capture.

#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded};
use thiserror::Error;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{GUID, PWSTR};

use crate::UsbId;
use crate::programs::running_program;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Two seconds at full speed, or 680 MB when full. Pauses of the disk can last
/// most of a second.
const QUEUE_FRAMES: usize = 176;
const STOP_PATIENCE: Duration = Duration::from_millis(500);

#[derive(Debug, Error)]
pub enum VideoError {
    #[error("the scanner's camera was not found; check the USB cable")]
    NotFound,
    #[error("the scanner is in use by {0}; close it and try again")]
    InUse(String),
    #[error("the camera does not offer the requested format")]
    UnsupportedFormat,
    #[error("no video arrived for {0:?}")]
    Stalled(Duration),
    #[error("the video stopped; was the scanner disconnected?")]
    Ended,
    #[error("an image arrived incomplete; check the USB cable")]
    Incomplete,
    #[error("Windows camera error: {0}")]
    Windows(#[from] windows::core::Error),
}

/// Which camera of which device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoCamera {
    /// For the user.
    pub name: &'static str,
    pub usb_id: UsbId,
    /// The camera's USB interface in the device.
    pub interface: u8,
    /// Other programs that may be using it, by the start of their name in small
    /// letters.
    pub rivals: &'static [&'static str],
}

impl VideoCamera {
    /// Part of the Windows device path that identifies this camera.
    fn path_marker(&self) -> String {
        let UsbId { vendor, product } = self.usb_id;
        format!(
            "vid_{vendor:04x}&pid_{product:04x}&mi_{:02x}",
            self.interface
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoFormat {
    /// Four-letter code, such as YUY2 or MJPG.
    pub encoding: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f64,
}

/// One frame, byte for byte as the scanner sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    /// Counts every frame received, so gaps show where frames were dropped.
    pub number: u64,
    /// Time given by Windows, relative to an arbitrary start.
    pub time: Duration,
    pub data: Vec<u8>,
}

/// Lists the formats a camera offers, without starting its video.
pub fn video_formats(camera: VideoCamera) -> Result<Vec<VideoFormat>, VideoError> {
    // A separate thread keeps COM settings away from the caller's thread.
    thread::spawn(move || {
        let _session = Session::start()?;
        let source = open_source(camera)?;
        let result = open_reader(&source).and_then(|reader| {
            let types = native_types(&reader)?;
            Ok(types.into_iter().map(|(format, _)| format).collect())
        });
        // Releasing the reader normally closes the source already; this covers
        // the case where no reader could be made.
        // SAFETY: the source is valid; shutting down twice only returns an error.
        let _ = unsafe { source.Shutdown() };
        result
    })
    .join()
    .unwrap_or(Err(VideoError::Ended))
}

/// A running video stream. Dropping it stops the camera.
pub struct VideoStream {
    frames: Receiver<Result<RawFrame, VideoError>>,
    stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    source: SharedSource,
    thread: Option<JoinHandle<()>>,
}

impl VideoStream {
    pub fn start(camera: VideoCamera, format: &VideoFormat) -> Result<Self, VideoError> {
        if let Some(program) = running_program(camera.rivals)? {
            return Err(VideoError::InUse(program));
        }
        let (frames_in, frames) = bounded(QUEUE_FRAMES);
        let (ready_in, ready) = bounded(1);
        let stop = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicU64::new(0));
        let thread = thread::spawn({
            let (format, stop, dropped) = (format.clone(), stop.clone(), dropped.clone());
            move || capture(camera, &format, &ready_in, &frames_in, &stop, &dropped)
        });
        let source = ready.recv().unwrap_or(Err(VideoError::Ended))?;
        Ok(Self {
            frames,
            stop,
            dropped,
            source,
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

    /// Frames lost because processing was too slow.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if !finishes_within(&thread, STOP_PATIENCE) {
            // The thread is waiting for a frame that never comes. Closing the
            // camera makes Windows give up on it.
            // SAFETY: Media Foundation sources may be shut down from any thread.
            let _ = unsafe { self.source.0.Shutdown() };
            if !finishes_within(&thread, STOP_PATIENCE) {
                tracing::warn!("the camera did not stop in time");
                return;
            }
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

/// Lets the owner of a stream close a camera that its thread is waiting on.
struct SharedSource(IMFMediaSource);

// SAFETY: Media Foundation objects are free-threaded, and this one is created
// in the multithreaded apartment.
unsafe impl Send for SharedSource {}
// SAFETY: as above; the only shared use is `Shutdown`.
unsafe impl Sync for SharedSource {}

fn capture(
    camera: VideoCamera,
    format: &VideoFormat,
    ready: &Sender<Result<SharedSource, VideoError>>,
    frames: &Sender<Result<RawFrame, VideoError>>,
    stop: &AtomicBool,
    dropped: &AtomicU64,
) {
    let opened = Session::start().and_then(|session| {
        let source = open_source(camera)?;
        let reader = open_reader(&source)?;
        let (_, media_type) = native_types(&reader)?
            .into_iter()
            .find(|(f, _)| f == format)
            .ok_or(VideoError::UnsupportedFormat)?;
        // Selecting one of the camera's own types avoids any conversion.
        // SAFETY: the reader and media type are valid.
        unsafe { reader.SetCurrentMediaType(VIDEO, None, &media_type)? };
        Ok((session, source, reader))
    });
    let (_session, source, reader) = match opened {
        Ok(parts) => parts,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(SharedSource(source.clone())));

    let mut number = 0;
    while !stop.load(Ordering::Relaxed) {
        let item = match read_frame(&reader, number) {
            Ok(None) => continue,
            Ok(Some(frame)) => Ok(frame),
            Err(error) => Err(error),
        };
        number += 1;
        let failed = item.is_err();
        if failed {
            // Errors must arrive even when the queue is full.
            if !stop.load(Ordering::Relaxed) {
                let _ = frames.send_timeout(item, STOP_PATIENCE);
            }
            break;
        }
        match frames.try_send(item) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => break,
        }
    }
    // SAFETY: the source is valid; shutting down twice only returns an error.
    let _ = unsafe { source.Shutdown() };
}

/// Returns `None` when Windows reports an event without an image.
fn read_frame(reader: &IMFSourceReader, number: u64) -> Result<Option<RawFrame>, VideoError> {
    let mut flags = 0;
    let mut time = 0;
    let mut sample = None;
    // SAFETY: every pointer refers to a local variable that outlives the call.
    unsafe {
        reader.ReadSample(
            VIDEO,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )?;
    }
    let ended = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
    if flags & ended as u32 != 0 {
        return Err(VideoError::Ended);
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
    Ok(Some(RawFrame {
        number,
        time: Duration::from_nanos(time.max(0) as u64 * 100),
        data,
    }))
}

/// Keeps COM and Media Foundation running on the current thread.
struct Session;

impl Session {
    fn start() -> Result<Self, VideoError> {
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

fn open_source(camera: VideoCamera) -> Result<IMFMediaSource, VideoError> {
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
        let marker = camera.path_marker();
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
        Ok(found.ok_or(VideoError::NotFound)?.ActivateObject()?)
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

fn open_reader(source: &IMFMediaSource) -> Result<IMFSourceReader, VideoError> {
    // SAFETY: the source is valid.
    Ok(unsafe { MFCreateSourceReaderFromMediaSource(source, None)? })
}

fn native_types(reader: &IMFSourceReader) -> Result<Vec<(VideoFormat, IMFMediaType)>, VideoError> {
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

    #[test]
    fn names_known_encodings() {
        assert_eq!(encoding_name(&MFVideoFormat_YUY2), "YUY2");
        assert_eq!(encoding_name(&MFVideoFormat_MJPG), "MJPG");
    }
}
