use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

#[derive(Debug, Clone, Default)]
pub struct MediaState {
    pub has_session: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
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

    loop {
        if let Some(ref mgr) = manager {
            let new_state = poll_media_state(mgr);
            if let Ok(mut guard) = state.lock() {
                *guard = new_state;
            }
        }

        // Wait up to 2s for a command; process immediately if one arrives.
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(MediaCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(cmd) => {
                if let Some(ref mgr) = manager {
                    execute_media_command(mgr, cmd);
                    // Short delay then re-poll immediately for snappy UI feedback
                    thread::sleep(Duration::from_millis(80));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }

    unsafe {
        CoUninitialize();
    }
}

fn poll_media_state(mgr: &GlobalSystemMediaTransportControlsSessionManager) -> MediaState {
    let Ok(session) = mgr.GetCurrentSession() else {
        return MediaState::default();
    };

    let is_playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (title, artist) = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .map(|props| {
            let t = props.Title().map(|s| s.to_string()).unwrap_or_default();
            let a = props.Artist().map(|s| s.to_string()).unwrap_or_default();
            (t, a)
        })
        .unwrap_or_default();

    MediaState {
        has_session: !title.is_empty() || is_playing,
        is_playing,
        title,
        artist,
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
