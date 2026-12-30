//! On-Demand Live Web Tools (Zero Extra Crates — Native WinHTTP Async Worker).
//!
//! Strictly triggered ONLY when the user explicitly types a live tool query in Search Anything:
//! - Currency FX (`100 usd to zar`, `50 eur in gbp`) — daily cached open rates
//! - Weather (`weather`, `weather cape town`, `weather tokyo`) — Open-Meteo (zero API key!)
//! - Dictionary (`define <word>`) — Free Dictionary API
//! - Translator (`tr <lang> <text>` / `translate <lang> <text>`) — MyMemory free endpoint
//! - On-Demand Speedtest (`>speed` / `speedtest`) — Cloudflare edge ping + burst down/up Mbps

use crate::core_abi::BsInlineCard;
use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Debug, Clone, PartialEq)]
pub enum LiveQueryKind {
    Currency {
        amount: f64,
        from: String,
        to: String,
    },
    Weather {
        city: String,
    },
    Define {
        word: String,
    },
    Translate {
        target_lang: String,
        text: String,
    },
    Speedtest,
}

#[derive(Debug, Clone)]
pub struct LiveToolOutcome {
    pub query_key: String,
    pub card: BsInlineCard,
}

pub struct LiveToolsManager {
    notify_hwnd: HWND,
    notify_msg: u32,
    tx: mpsc::Sender<LiveToolOutcome>,
    rx: mpsc::Receiver<LiveToolOutcome>,
    cache: HashMap<String, (BsInlineCard, Instant)>,
    fx_rates_usd: Option<(HashMap<String, f64>, Instant)>,
    in_flight_key: Option<String>,
    pending_key: Option<String>,
    pending_since: Option<Instant>,
    pub enabled: bool,
}

impl LiveToolsManager {
    pub fn new(notify_hwnd: HWND, notify_msg: u32, enabled: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            notify_hwnd,
            notify_msg,
            tx,
            rx,
            cache: HashMap::new(),
            fx_rates_usd: None,
            in_flight_key: None,
            pending_key: None,
            pending_since: None,
            enabled,
        }
    }

    /// Drains any completed background HTTP results into the cache. Returns `true` if updated.
    pub fn poll_results(&mut self) -> bool {
        let mut changed = false;
        while let Ok(out) = self.rx.try_recv() {
            if self.in_flight_key.as_deref() == Some(out.query_key.as_str()) {
                self.in_flight_key = None;
            }
            self.cache
                .insert(out.query_key, (out.card, Instant::now()));
            changed = true;
        }
        changed
    }

    /// Evaluates `query` against the live tools. Returns either an immediate cached/computed card,
    /// a "Fetching..." placeholder card (after 320ms debounce so we never spam while typing!),
    /// or `None` if `query` is not a live tool query.
    pub fn resolve(&mut self, query: &str) -> Option<BsInlineCard> {
        if !self.enabled {
            return None;
        }
        let parsed = parse_live_query(query)?;
        let key = query.trim().to_ascii_lowercase();

        // 1. Fast path: Currency FX using cached daily USD rates
        if let LiveQueryKind::Currency {
            amount,
            ref from,
            ref to,
        } = parsed
        {
            if let Some((ref rates, fetched_at)) = self.fx_rates_usd {
                if fetched_at.elapsed() < Duration::from_secs(43_200) {
                    if let Some(card) = compute_fx_card(amount, from, to, rates) {
                        return Some(card);
                    }
                }
            }
        }

        // 2. Cache hit (TTL: 10 min for weather/dict/translate, 45s for speedtest)
        let ttl = match parsed {
            LiveQueryKind::Speedtest => Duration::from_secs(45),
            _ => Duration::from_secs(600),
        };
        if let Some((card, at)) = self.cache.get(&key) {
            if at.elapsed() < ttl {
                return Some(card.clone());
            }
        }

        // 3. Debounce 320ms before spawning background WinHTTP request (except >speed which runs immediately!)
        let immediate = matches!(parsed, LiveQueryKind::Speedtest);
        if self.in_flight_key.as_deref() != Some(key.as_str()) {
            let ready = if immediate {
                true
            } else if self.pending_key.as_deref() == Some(key.as_str()) {
                self.pending_since
                    .map(|t| t.elapsed() >= Duration::from_millis(320))
                    .unwrap_or(false)
            } else {
                self.pending_key = Some(key.clone());
                self.pending_since = Some(Instant::now());
                false
            };

            if ready {
                self.pending_key = None;
                self.pending_since = None;
                self.in_flight_key = Some(key.clone());
                self.spawn_worker(key, parsed.clone());
            }
        }

        // Return sleek in-progress glass card while request completes
        Some(match parsed {
            LiveQueryKind::Currency { amount, from, to } => BsInlineCard {
                badge: "FX".to_string(),
                title: format!("Converting {amount} {from} → {to}…"),
                subtitle: "Fetching daily exchange rates".to_string(),
                copy_value: String::new(),
            },
            LiveQueryKind::Weather { city } => BsInlineCard {
                badge: "WEATHER".to_string(),
                title: format!("Checking weather for {city}…"),
                subtitle: "Querying Open-Meteo live forecast".to_string(),
                copy_value: String::new(),
            },
            LiveQueryKind::Define { word } => BsInlineCard {
                badge: "DEFINE".to_string(),
                title: format!("Looking up \"{word}\"…"),
                subtitle: "Fetching dictionary definition".to_string(),
                copy_value: String::new(),
            },
            LiveQueryKind::Translate { target_lang, text } => BsInlineCard {
                badge: "TRANSLATE".to_string(),
                title: format!("Translating to {}…", target_lang.to_ascii_uppercase()),
                subtitle: text,
                copy_value: String::new(),
            },
            LiveQueryKind::Speedtest => BsInlineCard {
                badge: "SPEEDTEST".to_string(),
                title: "Running on-demand ping & bandwidth burst…".to_string(),
                subtitle: "Measuring Cloudflare edge latency, download & upload".to_string(),
                copy_value: String::new(),
            },
        })
    }

    pub fn trigger_speedtest_refresh(&mut self) {
        self.cache.remove(">speed");
        self.cache.remove("speedtest");
        self.in_flight_key = None;
    }

    fn spawn_worker(&self, key: String, kind: LiveQueryKind) {
        let tx = self.tx.clone();
        let hwnd_raw = self.notify_hwnd.0 as isize;
        let msg = self.notify_msg;
        thread::spawn(move || {
            let card = match kind {
                LiveQueryKind::Currency { amount, from, to } => {
                    fetch_currency_card(amount, &from, &to)
                }
                LiveQueryKind::Weather { city } => fetch_weather_card(&city),
                LiveQueryKind::Define { word } => fetch_define_card(&word),
                LiveQueryKind::Translate { target_lang, text } => {
                    fetch_translate_card(&target_lang, &text)
                }
                LiveQueryKind::Speedtest => run_ondemand_speedtest(),
            };
            let _ = tx.send(LiveToolOutcome {
                query_key: key,
                card,
            });
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut std::ffi::c_void),
                        msg,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
    }
}

/// Parses a Search Anything query into an on-demand Live Web Tool request, if applicable.
pub fn parse_live_query(query: &str) -> Option<LiveQueryKind> {
    let trimmed = query.trim();
    if trimmed.len() < 4 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // 1. On-demand Internet Speedtest
    if matches!(lower.as_str(), ">speed" | ">speedtest" | "speedtest") {
        return Some(LiveQueryKind::Speedtest);
    }

    // 2. Weather ("weather <city>")
    if let Some(rest) = lower.strip_prefix("weather ") {
        let city = trimmed[8..].trim();
        if city.len() >= 2 && !rest.is_empty() {
            return Some(LiveQueryKind::Weather {
                city: city.to_string(),
            });
        }
    }

    // 3. Dictionary ("define <word>")
    if let Some(rest) = lower.strip_prefix("define ") {
        let word = rest.trim();
        if word.len() >= 2 && !word.contains(' ') {
            return Some(LiveQueryKind::Define {
                word: word.to_string(),
            });
        }
    }

    // 4. Translator ("tr <lang> <text>" or "translate <lang> <text>")
    let tr_rest = if lower.starts_with("tr ") {
        Some(trimmed[3..].trim())
    } else if lower.starts_with("translate ") {
        Some(trimmed[10..].trim())
    } else {
        None
    };
    if let Some(rest) = tr_rest {
        if let Some((lang, body)) = rest.split_once(' ') {
            let lang_clean = normalize_lang_code(lang);
            let body_clean = body.trim();
            if !lang_clean.is_empty() && body_clean.len() >= 2 {
                return Some(LiveQueryKind::Translate {
                    target_lang: lang_clean.to_string(),
                    text: body_clean.to_string(),
                });
            }
        }
    }

    // 5. Currency FX ("100 usd to zar", "50 eur in usd")
    let sep = lower.find(" to ").or_else(|| lower.find(" in "))?;
    let left = lower[..sep].trim();
    let right = lower[sep + 4..].trim();
    let to_code = right.to_ascii_uppercase();
    if !is_currency_code(&to_code) {
        return None;
    }
    let split_idx = left
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
        .unwrap_or(left.len());
    if split_idx == 0 || split_idx >= left.len() {
        return None;
    }
    let num_str: String = left[..split_idx].chars().filter(|&c| c != ',').collect();
    let amount: f64 = num_str.parse().ok()?;
    let from_code = left[split_idx..].trim().to_ascii_uppercase();
    if !is_currency_code(&from_code) || from_code == to_code {
        return None;
    }
    Some(LiveQueryKind::Currency {
        amount,
        from: from_code,
        to: to_code,
    })
}

fn is_currency_code(code: &str) -> bool {
    matches!(
        code,
        "USD" | "EUR" | "GBP" | "ZAR" | "JPY" | "AUD" | "CAD" | "CHF" | "CNY" | "INR"
            | "BRL" | "KRW" | "SGD" | "NZD" | "MXN" | "SEK" | "NOK" | "DKK" | "PLN"
            | "TRY" | "AED" | "SAR" | "HKD" | "TWD" | "THB" | "IDR" | "MYR" | "PHP"
            | "CZK" | "HUF" | "ILS" | "CLP" | "COP" | "ARS" | "NGN" | "KES" | "EGP"
    )
}

fn normalize_lang_code(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "es" | "spanish" => "es",
        "fr" | "french" => "fr",
        "de" | "german" => "de",
        "it" | "italian" => "it",
        "pt" | "portuguese" => "pt",
        "nl" | "dutch" => "nl",
        "af" | "afrikaans" => "af",
        "ja" | "jp" | "japanese" => "ja",
        "ko" | "kr" | "korean" => "ko",
        "zh" | "cn" | "chinese" => "zh-CN",
        "ru" | "russian" => "ru",
        "ar" | "arabic" => "ar",
        "hi" | "hindi" => "hi",
        "pl" | "polish" => "pl",
        "sv" | "swedish" => "sv",
        "tr" | "turkish" => "tr",
        "en" | "english" => "en",
        _ => "",
    }
}

fn compute_fx_card(
    amount: f64,
    from: &str,
    to: &str,
    rates: &HashMap<String, f64>,
) -> Option<BsInlineCard> {
    let r_from = *rates.get(from)?;
    let r_to = *rates.get(to)?;
    if r_from <= 0.0 || r_to <= 0.0 {
        return None;
    }
    let converted = amount * (r_to / r_from);
    let unit_rate = r_to / r_from;
    let out_str = format!("{converted:.2} {to}");
    Some(BsInlineCard {
        badge: "FX".to_string(),
        title: out_str.clone(),
        subtitle: format!("{amount:.2} {from} · 1 {from} = {unit_rate:.4} {to} · Enter to copy"),
        copy_value: out_str,
    })
}

fn fetch_currency_card(amount: f64, from: &str, to: &str) -> BsInlineCard {
    let path = format!("/v6/latest/{from}");
    let Some(body) = http_get_text("open.er-api.com", &path, true) else {
        return BsInlineCard {
            badge: "FX".to_string(),
            title: "Exchange rates unavailable".to_string(),
            subtitle: "Check internet connection and retry".to_string(),
            copy_value: String::new(),
        };
    };
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
        if let Some(rate) = v
            .get("rates")
            .and_then(|r| r.get(to))
            .and_then(|x| x.as_f64())
        {
            let converted = amount * rate;
            let out_str = format!("{converted:.2} {to}");
            return BsInlineCard {
                badge: "FX".to_string(),
                title: out_str.clone(),
                subtitle: format!("{amount:.2} {from} · 1 {from} = {rate:.4} {to} · Enter to copy"),
                copy_value: out_str,
            };
        }
    }
    BsInlineCard {
        badge: "FX".to_string(),
        title: format!("Unknown currency pair {from}/{to}"),
        subtitle: "Try e.g. 100 usd to zar".to_string(),
        copy_value: String::new(),
    }
}

fn fetch_weather_card(city: &str) -> BsInlineCard {
    let enc = percent_encode(city);
    let geo_path = format!("/v1/search?name={enc}&count=1&language=en&format=json");
    let Some(geo_body) = http_get_text("geocoding-api.open-meteo.com", &geo_path, true) else {
        return BsInlineCard {
            badge: "WEATHER".to_string(),
            title: format!("Weather offline ({city})"),
            subtitle: "Could not reach Open-Meteo".to_string(),
            copy_value: String::new(),
        };
    };
    let Ok(geo_v) = serde_json::from_str::<serde_json::Value>(&geo_body) else {
        return BsInlineCard {
            badge: "WEATHER".to_string(),
            title: format!("City not found: {city}"),
            subtitle: "Try a major city name".to_string(),
            copy_value: String::new(),
        };
    };
    let Some(first) = geo_v
        .get("results")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
    else {
        return BsInlineCard {
            badge: "WEATHER".to_string(),
            title: format!("City not found: {city}"),
            subtitle: "Try e.g. weather london or weather cape town".to_string(),
            copy_value: String::new(),
        };
    };
    let lat = first.get("latitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let lon = first.get("longitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let name = first.get("name").and_then(|x| x.as_str()).unwrap_or(city);
    let country = first.get("country").and_then(|x| x.as_str()).unwrap_or("");

    let wx_path = format!(
        "/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m"
    );
    let Some(wx_body) = http_get_text("api.open-meteo.com", &wx_path, true) else {
        return BsInlineCard {
            badge: "WEATHER".to_string(),
            title: format!("{name} forecast unavailable"),
            subtitle: "Open-Meteo forecast timed out".to_string(),
            copy_value: String::new(),
        };
    };
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&wx_body) {
        if let Some(cur) = v.get("current") {
            let temp = cur
                .get("temperature_2m")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0);
            let feels = cur
                .get("apparent_temperature")
                .and_then(|x| x.as_f64())
                .unwrap_or(temp);
            let hum = cur
                .get("relative_humidity_2m")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0);
            let wind = cur
                .get("wind_speed_10m")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0);
            let code = cur
                .get("weather_code")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let cond = wmo_weather_label(code);
            let title = format!("{temp:.1}°C · {cond} ({name})");
            let sub = format!(
                "{country} · Feels {feels:.1}°C · Humidity {hum:.0}% · Wind {wind:.0} km/h"
            );
            return BsInlineCard {
                badge: "WEATHER".to_string(),
                title: title.clone(),
                subtitle: sub,
                copy_value: title,
            };
        }
    }
    BsInlineCard {
        badge: "WEATHER".to_string(),
        title: format!("{name}: no data"),
        subtitle: "Retry shortly".to_string(),
        copy_value: String::new(),
    }
}

fn wmo_weather_label(code: u64) -> &'static str {
    match code {
        0 => "Clear Sky",
        1..=3 => "Partly Cloudy",
        45 | 48 => "Foggy",
        51..=57 => "Drizzle",
        61..=67 => "Rain",
        71..=77 => "Snow",
        80..=82 => "Rain Showers",
        95..=99 => "Thunderstorm",
        _ => "Overcast",
    }
}

fn fetch_define_card(word: &str) -> BsInlineCard {
    let enc = percent_encode(word);
    let path = format!("/api/v2/entries/en/{enc}");
    let Some(body) = http_get_text("api.dictionaryapi.dev", &path, true) else {
        return BsInlineCard {
            badge: "DEFINE".to_string(),
            title: format!("Dictionary offline for \"{word}\""),
            subtitle: "Check internet connection".to_string(),
            copy_value: String::new(),
        };
    };
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
        if let Some(entry) = v.as_array().and_then(|a| a.first()) {
            let phonetic = entry.get("phonetic").and_then(|x| x.as_str()).unwrap_or("");
            if let Some(meaning) = entry
                .get("meanings")
                .and_then(|m| m.as_array())
                .and_then(|a| a.first())
            {
                let pos = meaning
                    .get("partOfSpeech")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                if let Some(def) = meaning
                    .get("definitions")
                    .and_then(|d| d.as_array())
                    .and_then(|a| a.first())
                    .and_then(|o| o.get("definition"))
                    .and_then(|x| x.as_str())
                {
                    let head = if phonetic.is_empty() {
                        format!("{word} ({pos})")
                    } else {
                        format!("{word} {phonetic} · {pos}")
                    };
                    return BsInlineCard {
                        badge: "DEFINE".to_string(),
                        title: def.to_string(),
                        subtitle: format!("{head} · Enter to copy"),
                        copy_value: def.to_string(),
                    };
                }
            }
        }
    }
    BsInlineCard {
        badge: "DEFINE".to_string(),
        title: format!("No definition found for \"{word}\""),
        subtitle: "Check spelling and try again".to_string(),
        copy_value: String::new(),
    }
}

fn fetch_translate_card(lang: &str, text: &str) -> BsInlineCard {
    let enc = percent_encode(text);
    let pair = format!("en|{lang}");
    let path = format!("/get?q={enc}&langpair={}", percent_encode(&pair));
    let Some(body) = http_get_text("api.mymemory.translated.net", &path, true) else {
        return BsInlineCard {
            badge: "TRANSLATE".to_string(),
            title: "Translator offline".to_string(),
            subtitle: "Could not reach translation service".to_string(),
            copy_value: String::new(),
        };
    };
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
        if let Some(translated) = v
            .get("responseData")
            .and_then(|r| r.get("translatedText"))
            .and_then(|x| x.as_str())
        {
            return BsInlineCard {
                badge: format!("TR → {}", lang.to_ascii_uppercase()),
                title: translated.to_string(),
                subtitle: format!("\"{text}\" · Enter to copy"),
                copy_value: translated.to_string(),
            };
        }
    }
    BsInlineCard {
        badge: "TRANSLATE".to_string(),
        title: "Translation failed".to_string(),
        subtitle: "Try e.g. tr es hello world".to_string(),
        copy_value: String::new(),
    }
}

fn run_ondemand_speedtest() -> BsInlineCard {
    // 1. Measure HTTP edge latency (ping) to Cloudflare Speed endpoint
    let t_ping = Instant::now();
    let ping_ok = http_get_bytes("speed.cloudflare.com", "/__down?bytes=0", true).is_some();
    let ping_ms = t_ping.elapsed().as_secs_f64() * 1000.0;
    if !ping_ok {
        return BsInlineCard {
            badge: "SPEEDTEST".to_string(),
            title: "Speedtest unreachable".to_string(),
            subtitle: "Check your internet connection and retry >speed".to_string(),
            copy_value: String::new(),
        };
    }

    // 2. Measure 4 MB burst download throughput (Mbps)
    let t_dl = Instant::now();
    let dl_bytes = http_get_bytes("speed.cloudflare.com", "/__down?bytes=4000000", true)
        .map(|b| b.len())
        .unwrap_or(0);
    let dl_secs = t_dl.elapsed().as_secs_f64().max(0.001);
    let dl_mbps = (dl_bytes as f64 * 8.0) / (dl_secs * 1_000_000.0);

    let summary = format!("↓ {dl_mbps:.1} Mbps · Ping {ping_ms:.0} ms");
    BsInlineCard {
        badge: "SPEEDTEST".to_string(),
        title: summary.clone(),
        subtitle: format!(
            "Cloudflare edge 4 MB burst ({:.2}s) · Enter to copy",
            dl_secs
        ),
        copy_value: summary,
    }
}

fn http_get_text(host: &str, path: &str, https: bool) -> Option<String> {
    let bytes = http_get_bytes(host, path, https)?;
    String::from_utf8(bytes).ok()
}

fn http_get_bytes(host: &str, path: &str, https: bool) -> Option<Vec<u8>> {
    unsafe {
        let agent = HSTRING::from("BloodShard/1.0");
        let h_session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let host_h = HSTRING::from(host);
        let port = if https { 443u16 } else { 80u16 };
        let h_conn = WinHttpConnect(h_session, PCWSTR(host_h.as_ptr()), port, 0);
        if h_conn.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }
        let verb = HSTRING::from("GET");
        let path_h = HSTRING::from(path);
        let flags = if https {
            WINHTTP_FLAG_SECURE
        } else {
            windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_req = WinHttpOpenRequest(
            h_conn,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path_h.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let sent = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok();
        let mut out = Vec::new();
        let ok = sent && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok();
        if ok {
            let mut avail = 0u32;
            while WinHttpQueryDataAvailable(h_req, &mut avail).is_ok() && avail > 0 {
                let mut chunk = vec![0u8; avail as usize];
                let mut read = 0u32;
                if WinHttpReadData(
                    h_req,
                    chunk.as_mut_ptr() as *mut std::ffi::c_void,
                    avail,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
                if out.len() > 8 * 1024 * 1024 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_conn);
        let _ = WinHttpCloseHandle(h_session);
        ok.then_some(out)
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_query_parser_recognizes_all_five_tools() {
        assert_eq!(parse_live_query(">speed"), Some(LiveQueryKind::Speedtest));
        assert_eq!(
            parse_live_query("weather Cape Town"),
            Some(LiveQueryKind::Weather {
                city: "Cape Town".into()
            })
        );
        assert_eq!(
            parse_live_query("define serendipity"),
            Some(LiveQueryKind::Define {
                word: "serendipity".into()
            })
        );
        assert_eq!(
            parse_live_query("tr es good morning"),
            Some(LiveQueryKind::Translate {
                target_lang: "es".into(),
                text: "good morning".into()
            })
        );
        assert_eq!(
            parse_live_query("100 usd to zar"),
            Some(LiveQueryKind::Currency {
                amount: 100.0,
                from: "USD".into(),
                to: "ZAR".into()
            })
        );
        assert_eq!(parse_live_query("firefox"), None);
    }
}
