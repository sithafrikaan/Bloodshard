use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::core::Interface;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{Buffer, InputStreamOptions};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::WinRT::IBufferByteAccess;

#[derive(Debug, Clone, Default)]
pub struct MediaState {
    pub has_session: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub position_secs: f32,
    pub duration_secs: f32,
    pub art_rev: u64,
    pub art_w: u32,
    pub art_h: u32,
    pub art_pbgra: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
    Shutdown,
}

pub struct MediaController {
    state: Arc<Mutex<MediaState>>,
    tx: Sender<MediaCommand>,
}

impl MediaController {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(MediaState::default()));
        let state_bg = Arc::clone(&state);
        let (tx, rx) = mpsc::channel();

        let _ = thread::Builder::new()
            .name("bs-media".to_string())
            .spawn(move || {
                media_worker_loop(state_bg, rx);
            });

        Self { state, tx }
    }

    pub fn snapshot(&self) -> MediaState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn toggle_play_pause(&self) {
        let _ = self.tx.send(MediaCommand::TogglePlayPause);
    }

    pub fn next(&self) {
        let _ = self.tx.send(MediaCommand::Next);
    }

    pub fn previous(&self) {
        let _ = self.tx.send(MediaCommand::Previous);
    }
}

impl Drop for MediaController {
    fn drop(&mut self) {
        let _ = self.tx.send(MediaCommand::Shutdown);
    }
}

fn media_worker_loop(state: Arc<Mutex<MediaState>>, rx: Receiver<MediaCommand>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()
        .and_then(|op| op.get().ok());

    let mut last_track_key = String::new();
    let mut cached_art: (u64, u32, u32, Vec<u8>) = (0, 0, 0, Vec::new());
    let mut rev_counter = 1u64;

    loop {
        if let Some(ref mgr) = manager {
            let new_state =
                poll_media_state(mgr, &mut last_track_key, &mut cached_art, &mut rev_counter);
            if let Ok(mut guard) = state.lock() {
                *guard = new_state;
            }
        }

        // Wait up to 1.5s for a command; process immediately if one arrives.
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(MediaCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(cmd) => {
                if let Some(ref mgr) = manager {
                    execute_media_command(mgr, cmd);
                    thread::sleep(Duration::from_millis(90));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }

    unsafe {
        CoUninitialize();
    }
}

fn poll_media_state(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    last_track_key: &mut String,
    cached_art: &mut (u64, u32, u32, Vec<u8>),
    rev_counter: &mut u64,
) -> MediaState {
    let Ok(session) = mgr.GetCurrentSession() else {
        if !last_track_key.is_empty() {
            last_track_key.clear();
            *cached_art = (0, 0, 0, Vec::new());
        }
        return MediaState::default();
    };

    let is_playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (position_secs, duration_secs) = query_timeline(&session);

    let props_opt = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok());

    let (title, artist) = props_opt
        .as_ref()
        .map(|props| {
            let t = props.Title().map(|s| s.to_string()).unwrap_or_default();
            let a = props.Artist().map(|s| s.to_string()).unwrap_or_default();
            (t, a)
        })
        .unwrap_or_default();

    let track_key = format!("{title}|{artist}");
    if track_key != *last_track_key {
        *last_track_key = track_key;
        *rev_counter = rev_counter.wrapping_add(1);
        let decoded = props_opt
            .as_ref()
            .and_then(|props| props.Thumbnail().ok())
            .and_then(|thumb_ref| read_thumbnail_pbgra(&thumb_ref, 72));
        if let Some((w, h, px)) = decoded {
            *cached_art = (*rev_counter, w, h, px);
        } else {
            *cached_art = (*rev_counter, 0, 0, Vec::new());
        }
    }

    MediaState {
        has_session: !title.is_empty() || is_playing,
        is_playing,
        title,
        artist,
        position_secs,
        duration_secs,
        art_rev: cached_art.0,
        art_w: cached_art.1,
        art_h: cached_art.2,
        art_pbgra: cached_art.3.clone(),
    }
}

fn query_timeline(session: &GlobalSystemMediaTransportControlsSession) -> (f32, f32) {
    let Ok(tl) = session.GetTimelineProperties() else {
        return (0.0, 0.0);
    };
    let start_100ns = tl.StartTime().map(|d| d.Duration).unwrap_or(0);
    let end_100ns = tl.EndTime().map(|d| d.Duration).unwrap_or(0);
    let pos_100ns = tl.Position().map(|d| d.Duration).unwrap_or(0);
    let dur = ((end_100ns - start_100ns).max(0) as f64) / 10_000_000.0;
    let pos = ((pos_100ns - start_100ns).max(0) as f64) / 10_000_000.0;
    if dur > 0.5 && dur < 36000.0 {
        (pos.clamp(0.0, dur) as f32, dur as f32)
    } else {
        (0.0, 0.0)
    }
}

fn read_thumbnail_pbgra(
    thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
    target_px: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let buf = Buffer::Create(size as u32).ok()?;
    let read_buf = stream
        .ReadAsync(&buf, size as u32, InputStreamOptions::None)
        .ok()?
        .get()
        .ok()?;
    let len = read_buf.Length().ok()? as usize;
    if len == 0 {
        return None;
    }
    let byte_access: IBufferByteAccess = read_buf.cast().ok()?;
    let raw_bytes = unsafe {
        let ptr = byte_access.Buffer().ok()?;
        std::slice::from_raw_parts(ptr, len).to_vec()
    };
    decode_image_bytes_to_pbgra(&raw_bytes, target_px)
}

fn decode_image_bytes_to_pbgra(bytes: &[u8], target_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let scaler = factory.CreateBitmapScaler().ok()?;
        let sz = target_px.max(16);
        scaler
            .Initialize(&frame, sz, sz, WICBitmapInterpolationModeFant)
            .ok()?;
        let conv = factory.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let stride = sz * 4;
        let mut out = vec![0u8; (stride * sz) as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut out).ok()?;
        Some((sz, sz, out))
    }
}

fn execute_media_command(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    cmd: MediaCommand,
) {
    let Ok(session) = mgr.GetCurrentSession() else {
        return;
    };
    match cmd {
        MediaCommand::TogglePlayPause => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.get();
            }
        }
        MediaCommand::Next => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.get();
            }
        }
        MediaCommand::Previous => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.get();
            }
        }
        MediaCommand::Shutdown => {}
    }
}
