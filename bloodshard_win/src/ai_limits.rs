use crate::config::default_ai_limits_path;
use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};

#[derive(Debug, Clone)]
pub struct AiLimitsData {
    pub active: bool,
    pub used_fraction: f32, // 0.0 .. 1.0
    pub label: String,
    pub detail: String,
}

impl Default for AiLimitsData {
    fn default() -> Self {
        Self {
            active: false,
            used_fraction: 0.0,
            label: "AI".to_string(),
            detail: String::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawAiJson {
    #[serde(alias = "used_pct", alias = "percent", alias = "usage_percent")]
    used_percent: Option<f32>,
    #[serde(alias = "remaining_pct")]
    remaining_percent: Option<f32>,
    used: Option<f32>,
    limit: Option<f32>,
    #[serde(alias = "provider", alias = "name")]
    label: Option<String>,
    #[serde(alias = "reset", alias = "reset_in")]
    detail: Option<String>,
}

pub struct AiLimitsMonitor {
    source: String,
    default_label: String,
    poll_interval: Duration,
    demo_mode: bool,
    last_poll: Option<Instant>,
    shared: Arc<Mutex<AiLimitsData>>,
    in_flight: Arc<Mutex<bool>>,
}

impl AiLimitsMonitor {
    pub fn new(source: String, default_label: String, poll_secs: u64, demo_mode: bool) -> Self {
        let initial = if demo_mode {
            AiLimitsData {
                active: true,
                used_fraction: 0.64,
                label: if default_label.is_empty() || default_label == "AI" {
                    "Claude".to_string()
                } else {
                    default_label.clone()
                },
                detail: "2h left".to_string(),
            }
        } else {
            AiLimitsData {
                active: false,
                used_fraction: 0.0,
                label: if default_label.is_empty() {
                    "AI".to_string()
                } else {
                    default_label.clone()
                },
                detail: String::new(),
            }
        };

        let mut mon = Self {
            source,
            default_label,
            poll_interval: Duration::from_secs(poll_secs.max(5)),
            demo_mode,
            last_poll: None,
            shared: Arc::new(Mutex::new(initial)),
            in_flight: Arc::new(Mutex::new(false)),
        };
        if !demo_mode {
            mon.poll_if_due(true);
        }
        mon
    }

    pub fn update_settings(&mut self, source: String, default_label: String, poll_secs: u64) {
        let changed = self.source != source || self.default_label != default_label;
        self.source = source;
        self.default_label = default_label;
        self.poll_interval = Duration::from_secs(poll_secs.max(5));
        if changed && !self.demo_mode {
            self.poll_if_due(true);
        }
    }

    pub fn snapshot(&self) -> AiLimitsData {
        self.shared.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn poll_if_due(&mut self, force: bool) {
        if self.demo_mode {
            return;
        }
        if !force {
            if let Some(last) = self.last_poll {
                if last.elapsed() < self.poll_interval {
                    return;
                }
            }
        }
        self.last_poll = Some(Instant::now());

        let source = self.source.trim().to_string();
        let fallback_label = self.default_label.clone();

        if source.starts_with("https://") {
            // Fetch asynchronously on a short-lived worker thread so UI never stalls
            if let Ok(mut busy) = self.in_flight.lock() {
                if *busy {
                    return;
                }
                *busy = true;
            }
            let shared = Arc::clone(&self.shared);
            let in_flight = Arc::clone(&self.in_flight);
            let _ = thread::Builder::new()
                .name("bs-ai-http".to_string())
                .spawn(move || {
                    if let Some(body) = fetch_https_json(&source) {
                        if let Some(parsed) = parse_ai_json(&body, &fallback_label) {
                            if let Ok(mut g) = shared.lock() {
                                *g = parsed;
                            }
                        }
                    }
                    if let Ok(mut busy) = in_flight.lock() {
                        *busy = false;
                    }
                });
        } else {
            let path = if source.is_empty() {
                default_ai_limits_path()
            } else {
                PathBuf::from(&source)
            };
            if let Ok(body) = fs::read_to_string(&path) {
                if let Some(parsed) = parse_ai_json(&body, &fallback_label) {
                    if let Ok(mut g) = self.shared.lock() {
                        *g = parsed;
                    }
                    return;
                }
            }
            // File missing or invalid: keep clean idle state (0% ready)
            if let Ok(mut g) = self.shared.lock() {
                g.active = false;
                g.used_fraction = 0.0;
                g.label = if fallback_label.is_empty() {
                    "AI".to_string()
                } else {
                    fallback_label
                };
                g.detail.clear();
            }
        }
    }
}

fn parse_ai_json(body: &str, default_label: &str) -> Option<AiLimitsData> {
    let raw: RawAiJson = serde_json::from_str(body).ok()?;
    let fraction = if let Some(pct) = raw.used_percent {
        (pct / 100.0).clamp(0.0, 1.0)
    } else if let Some(rem) = raw.remaining_percent {
        (1.0 - rem / 100.0).clamp(0.0, 1.0)
    } else if let (Some(u), Some(l)) = (raw.used, raw.limit) {
        if l > 0.0 {
            (u / l).clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else {
        0.0
    };

    let label = raw
        .label
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if default_label.is_empty() {
                "AI".to_string()
            } else {
                default_label.to_string()
            }
        });

    Some(AiLimitsData {
        active: true,
        used_fraction: fraction,
        label,
        detail: raw.detail.unwrap_or_default(),
    })
}

fn fetch_https_json(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(443)),
        None => (host_port, 443u16),
    };

    unsafe {
        let ua = HSTRING::from("BloodShard/0.0.1");
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }

        let host_w = HSTRING::from(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let verb = HSTRING::from("GET");
        let path_w = HSTRING::from(path);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let mut body = Vec::new();
        let sent = WinHttpSendRequest(h_request, None, None, 0, 0, 0).is_ok();
        if sent && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok() {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(16 * 1024);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, to_read, &mut read)
                    .is_err()
                    || read == 0
                {
                    break;
                }
                chunk.truncate(read as usize);
                body.extend_from_slice(&chunk);
                if body.len() > 256 * 1024 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        String::from_utf8(body).ok()
    }
}
