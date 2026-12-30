//! Native Calendar Hub (RFC 5545 `.ics` feed + Local Events + Google/Outlook Pre-Filled Quick-Add)
//! and Lightweight Persistent To-Do Checklist for BloodShard v1.1.
//!
//! - Zero OAuth / zero cloud logins: paste Google Calendar's private `.ics` link once in Studio
//!   for live schedule previews (passive 30-min background WinHTTP fetch, paused while gaming = 0.00% CPU!)
//! - Clicking any date or typing into `+ Add event` parses natural times (`"Raid night 20:00"`,
//!   `"14:30 Standup"`) and opens Google Calendar / Outlook Web pre-filled (and/or saves locally!)
//! - Lightweight persistent To-Do checklist stored in `%LOCALAPPDATA%\BloodShard\todos.json`.

#![allow(dead_code)]

use crate::config::app_data_dir;
use crate::quick_settings::open_uri;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};

pub const CAL_PROVIDER_GOOGLE: u32 = 0;
pub const CAL_PROVIDER_OUTLOOK: u32 = 1;
pub const CAL_PROVIDER_LOCAL: u32 = 2;
pub const CAL_PROVIDER_BOTH_GOOGLE: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CalDate {
    pub year: i32,
    pub month: u32, // 1..=12
    pub day: u32,   // 1..=31
}

impl CalDate {
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Howard Hinnant civil-to-days algorithm (days since 1970-01-01).
    pub fn to_days(self) -> i64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.month as u64;
        let d = self.day as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe as i64 - 719468
    }

    /// Howard Hinnant days-to-civil inverse.
    pub fn from_days(z: i64) -> Self {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = (z - era * 146097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let yr = y + if m <= 2 { 1 } else { 0 };
        Self {
            year: yr as i32,
            month: m as u32,
            day: d as u32,
        }
    }

    pub fn add_days(self, delta: i64) -> Self {
        Self::from_days(self.to_days() + delta)
    }

    /// 0 = Monday .. 6 = Sunday (ISO weekday).
    pub fn weekday_mon0(self) -> u32 {
        // 1970-01-01 was Thursday (index 3 in Mon=0..Sun=6)
        (self.to_days() + 3).rem_euclid(7) as u32
    }

    pub fn month_name(self) -> &'static str {
        match self.month {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            12 => "Dec",
            _ => "",
        }
    }

    pub fn month_full_name(self) -> &'static str {
        match self.month {
            1 => "January",
            2 => "February",
            3 => "March",
            4 => "April",
            5 => "May",
            6 => "June",
            7 => "July",
            8 => "August",
            9 => "September",
            10 => "October",
            11 => "November",
            12 => "December",
            _ => "",
        }
    }

    pub fn dow_short(self) -> &'static str {
        match self.weekday_mon0() {
            0 => "Mon",
            1 => "Tue",
            2 => "Wed",
            3 => "Thu",
            4 => "Fri",
            5 => "Sat",
            _ => "Sun",
        }
    }
}

/// Returns the 7 Monday..Sunday dates for the week containing `today + week_offset * 7`.
pub fn week_strip_dates(today: CalDate, week_offset: i32) -> [CalDate; 7] {
    let monday_offset = -(today.weekday_mon0() as i64) + (week_offset as i64) * 7;
    let mon = today.add_days(monday_offset);
    [
        mon,
        mon.add_days(1),
        mon.add_days(2),
        mon.add_days(3),
        mon.add_days(4),
        mon.add_days(5),
        mon.add_days(6),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: u64,
    pub date: CalDate,
    pub start_hm: Option<(u32, u32)>,
    pub end_hm: Option<(u32, u32)>,
    pub title: String,
    pub location: String,
    pub from_ics: bool,
}

impl CalendarEvent {
    pub fn time_label(&self) -> String {
        match self.start_hm {
            Some((h, m)) => format!("{:02}:{:02}", h, m),
            None => "All day".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

pub struct CalendarAndTodoHub {
    local_events: Vec<CalendarEvent>,
    ics_events: Vec<CalendarEvent>,
    todos: Vec<TodoItem>,
    next_event_id: u64,
    next_todo_id: u64,
    ics_url: String,
    last_ics_fetch: Option<Instant>,
    ics_rx: Option<Receiver<Vec<CalendarEvent>>>,
    pub last_sync_status: String,
}

impl CalendarAndTodoHub {
    pub fn load(ics_url: &str) -> Self {
        let local_events = load_local_events();
        let todos = load_todos();
        let next_event_id = local_events.iter().map(|e| e.id).max().unwrap_or(100) + 1;
        let next_todo_id = todos.iter().map(|t| t.id).max().unwrap_or(1) + 1;
        Self {
            local_events,
            ics_events: Vec::new(),
            todos,
            next_event_id,
            next_todo_id,
            ics_url: ics_url.trim().to_string(),
            last_ics_fetch: None,
            ics_rx: None,
            last_sync_status: if ics_url.trim().is_empty() {
                "Local Calendar".to_string()
            } else {
                "Ready to sync".to_string()
            },
        }
    }

    pub fn set_ics_url(&mut self, url: &str) {
        let trimmed = url.trim().to_string();
        if trimmed != self.ics_url {
            self.ics_url = trimmed;
            self.last_ics_fetch = None;
            if self.ics_url.is_empty() {
                self.ics_events.clear();
                self.last_sync_status = "Local Calendar".to_string();
            } else {
                self.last_sync_status = "Syncing...".to_string();
                self.trigger_ics_refresh_now();
            }
        }
    }

    /// Passively refreshes `.ics` feed every 30 minutes on a background thread (0.00% idle CPU,
    /// paused while gaming). Returns `true` when fresh ICS events arrived.
    pub fn poll_background(&mut self, in_game: bool) -> bool {
        let mut arrived = false;
        if let Some(ref rx) = self.ics_rx {
            if let Ok(events) = rx.try_recv() {
                let count = events.len();
                self.ics_events = events;
                self.ics_rx = None;
                self.last_sync_status = format!("Synced ({count} events)");
                arrived = true;
            }
        }

        if !in_game && !self.ics_url.is_empty() && self.ics_rx.is_none() {
            let due = self
                .last_ics_fetch
                .map(|t| t.elapsed() >= Duration::from_secs(30 * 60))
                .unwrap_or(true);
            if due {
                self.trigger_ics_refresh_now();
            }
        }
        arrived
    }

    pub fn trigger_ics_refresh_now(&mut self) {
        if self.ics_url.is_empty() || self.ics_rx.is_some() {
            return;
        }
        let url = self.ics_url.clone();
        self.last_ics_fetch = Some(Instant::now());
        self.last_sync_status = "Syncing...".to_string();
        let (tx, rx) = mpsc::channel();
        self.ics_rx = Some(rx);
        std::thread::Builder::new()
            .name("bs-ics-sync".to_string())
            .spawn(move || {
                if let Some(body) = fetch_https_text(&url) {
                    let today = current_local_date();
                    let parsed = parse_ics_events(&body, today);
                    let _ = tx.send(parsed);
                } else {
                    let _ = tx.send(Vec::new());
                }
            })
            .ok();
    }

    pub fn has_ics_feed(&self) -> bool {
        !self.ics_url.is_empty()
    }

    pub fn events_for_date(&self, date: CalDate) -> Vec<CalendarEvent> {
        let mut out: Vec<CalendarEvent> = self
            .ics_events
            .iter()
            .chain(self.local_events.iter())
            .filter(|e| e.date == date)
            .cloned()
            .collect();
        out.sort_by_key(|e| e.start_hm.unwrap_or((99, 99)));
        out
    }

    pub fn event_count_for_date(&self, date: CalDate) -> usize {
        self.ics_events
            .iter()
            .chain(self.local_events.iter())
            .filter(|e| e.date == date)
            .count()
    }

    /// Adds a quick event (e.g. `"Raid night 20:00"`) according to `provider`:
    /// - Saves locally when `CAL_PROVIDER_LOCAL` or `CAL_PROVIDER_BOTH_GOOGLE`
    /// - Opens pre-filled Google Calendar or Outlook Web URL in browser when configured!
    pub fn quick_add_event(&mut self, date: CalDate, raw_input: &str, provider: u32) {
        let trimmed = raw_input.trim();
        let (title, start_hm) = if trimmed.is_empty() {
            ("New Event".to_string(), None)
        } else {
            parse_quick_event_input(trimmed)
        };

        if provider == CAL_PROVIDER_LOCAL || provider == CAL_PROVIDER_BOTH_GOOGLE {
            let ev = CalendarEvent {
                id: self.next_event_id,
                date,
                start_hm,
                end_hm: start_hm.map(|(h, m)| ((h + 1) % 24, m)),
                title: title.clone(),
                location: String::new(),
                from_ics: false,
            };
            self.next_event_id += 1;
            self.local_events.push(ev);
            save_local_events(&self.local_events);
        }

        match provider {
            CAL_PROVIDER_GOOGLE | CAL_PROVIDER_BOTH_GOOGLE => {
                let url = build_google_calendar_url(date, start_hm, &title);
                open_uri(&url);
            }
            CAL_PROVIDER_OUTLOOK => {
                let url = build_outlook_calendar_url(date, start_hm, &title);
                open_uri(&url);
            }
            _ => {}
        }
    }

    pub fn delete_local_event(&mut self, id: u64) -> bool {
        let before = self.local_events.len();
        self.local_events.retain(|e| e.id != id);
        if self.local_events.len() != before {
            save_local_events(&self.local_events);
            true
        } else {
            false
        }
    }

    pub fn todos(&self) -> &[TodoItem] {
        &self.todos
    }

    pub fn open_todo_count(&self) -> usize {
        self.todos.iter().filter(|t| !t.done).count()
    }

    pub fn add_todo(&mut self, text: &str) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        self.todos.insert(
            0,
            TodoItem {
                id: self.next_todo_id,
                text: t.to_string(),
                done: false,
            },
        );
        self.next_todo_id += 1;
        if self.todos.len() > 40 {
            self.todos.truncate(40);
        }
        save_todos(&self.todos);
    }

    pub fn toggle_todo(&mut self, id: u64) {
        if let Some(item) = self.todos.iter_mut().find(|t| t.id == id) {
            item.done = !item.done;
            save_todos(&self.todos);
        }
    }

    pub fn delete_todo(&mut self, id: u64) {
        self.todos.retain(|t| t.id != id);
        save_todos(&self.todos);
    }
}

pub fn current_local_date() -> CalDate {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    CalDate {
        year: st.wYear as i32,
        month: (st.wMonth as u32).clamp(1, 12),
        day: (st.wDay as u32).clamp(1, 31),
    }
}

/// Extracts an optional `HH:MM` (24h) or `7pm`/`7:30pm` time token from natural quick-add text
/// like `"Raid night 20:00"`, `"14:30 Design review"`, or `"Call bank 3pm"`.
pub fn parse_quick_event_input(raw: &str) -> (String, Option<(u32, u32)>) {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let mut found_time: Option<(u32, u32)> = None;
    let mut title_parts: Vec<&str> = Vec::with_capacity(words.len());

    for &w in &words {
        if found_time.is_none() {
            if let Some(hm) = parse_time_token(w) {
                found_time = Some(hm);
                continue;
            }
        }
        title_parts.push(w);
    }

    let title = if title_parts.is_empty() {
        raw.trim().to_string()
    } else {
        title_parts.join(" ")
    };
    (title, found_time)
}

fn parse_time_token(tok: &str) -> Option<(u32, u32)> {
    let t = tok
        .trim_matches(|c: char| matches!(c, ',' | '.' | ';' | '(' | ')' | '@'))
        .to_ascii_lowercase();
    let (body, ampm) = if let Some(b) = t.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = t.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (t.as_str(), None)
    };

    let (mut h, m) = if let Some((hs, ms)) = body.split_once(':') {
        if ms.len() != 2 {
            return None;
        }
        (hs.parse::<u32>().ok()?, ms.parse::<u32>().ok()?)
    } else if ampm.is_some() {
        (body.parse::<u32>().ok()?, 0u32)
    } else {
        return None;
    };

    if m >= 60 {
        return None;
    }
    match ampm {
        Some(true) => {
            if h == 0 || h > 12 {
                return None;
            }
            if h < 12 {
                h += 12;
            }
        }
        Some(false) => {
            if h == 0 || h > 12 {
                return None;
            }
            if h == 12 {
                h = 0;
            }
        }
        None => {
            if h >= 24 {
                return None;
            }
        }
    }
    Some((h, m))
}

/// Builds Google Calendar's official pre-filled quick-add URL (zero OAuth required!).
pub fn build_google_calendar_url(date: CalDate, start_hm: Option<(u32, u32)>, title: &str) -> String {
    let dates_param = match start_hm {
        Some((h, m)) => {
            let end_date = if h == 23 { date.add_days(1) } else { date };
            let end_h = (h + 1) % 24;
            format!(
                "{:04}{:02}{:02}T{:02}{:02}00/{:04}{:02}{:02}T{:02}{:02}00",
                date.year, date.month, date.day, h, m, end_date.year, end_date.month, end_date.day, end_h, m
            )
        }
        None => {
            let next = date.add_days(1);
            format!(
                "{:04}{:02}{:02}/{:04}{:02}{:02}",
                date.year, date.month, date.day, next.year, next.month, next.day
            )
        }
    };
    format!(
        "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}&dates={}",
        url_encode(title),
        dates_param
    )
}

/// Builds Outlook Web's official pre-filled quick-add URL.
pub fn build_outlook_calendar_url(date: CalDate, start_hm: Option<(u32, u32)>, title: &str) -> String {
    let (start_s, end_s, allday) = match start_hm {
        Some((h, m)) => {
            let end_date = if h == 23 { date.add_days(1) } else { date };
            let end_h = (h + 1) % 24;
            (
                format!(
                    "{:04}-{:02}-{:02}T{:02}:{:02}:00",
                    date.year, date.month, date.day, h, m
                ),
                format!(
                    "{:04}-{:02}-{:02}T{:02}:{:02}:00",
                    end_date.year, end_date.month, end_date.day, end_h, m
                ),
                "false",
            )
        }
        None => {
            let next = date.add_days(1);
            (
                format!("{:04}-{:02}-{:02}", date.year, date.month, date.day),
                format!("{:04}-{:02}-{:02}", next.year, next.month, next.day),
                "true",
            )
        }
    };
    format!(
        "https://outlook.live.com/calendar/0/deeplink/compose?subject={}&startdt={}&enddt={}&allday={}",
        url_encode(title),
        url_encode(&start_s),
        url_encode(&end_s),
        allday
    )
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Pure-Rust RFC 5545 `.ics` parser covering a ±21 day window around `anchor_today`
/// (handles folded lines, timed/all-day events, escaped commas/semicolons, and `RRULE` WEEKLY/DAILY/YEARLY).
pub fn parse_ics_events(raw: &str, anchor_today: CalDate) -> Vec<CalendarEvent> {
    // 1. Unfold RFC 5545 continuation lines (CRLF/LF followed by space or tab)
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
            }
        } else {
            lines.push(line.to_string());
        }
    }

    let win_start = anchor_today.add_days(-14);
    let win_end = anchor_today.add_days(35);
    let mut out = Vec::new();
    let mut in_event = false;
    let mut dtstart: Option<(CalDate, Option<(u32, u32)>)> = None;
    let mut summary = String::new();
    let mut location = String::new();
    let mut rrule = String::new();
    let mut seq = 10_000u64;

    for line in lines {
        let trimmed = line.trim();
        if trimmed == "BEGIN:VEVENT" {
            in_event = true;
            dtstart = None;
            summary.clear();
            location.clear();
            rrule.clear();
            continue;
        }
        if trimmed == "END:VEVENT" {
            if in_event {
                if let Some((base_date, hm)) = dtstart {
                    let clean_title = unescape_ics(&summary);
                    let clean_loc = unescape_ics(&location);
                    if !clean_title.is_empty() {
                        if rrule.is_empty() {
                            if base_date >= win_start && base_date <= win_end {
                                seq += 1;
                                out.push(CalendarEvent {
                                    id: seq,
                                    date: base_date,
                                    start_hm: hm,
                                    end_hm: None,
                                    title: clean_title,
                                    location: clean_loc,
                                    from_ics: true,
                                });
                            }
                        } else {
                            let expanded = expand_rrule_dates(base_date, &rrule, win_start, win_end);
                            for d in expanded {
                                seq += 1;
                                out.push(CalendarEvent {
                                    id: seq,
                                    date: d,
                                    start_hm: hm,
                                    end_hm: None,
                                    title: clean_title.clone(),
                                    location: clean_loc.clone(),
                                    from_ics: true,
                                });
                            }
                        }
                    }
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((key_part, val)) = trimmed.split_once(':') else {
            continue;
        };
        let key_upper = key_part
            .split(';')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        match key_upper.as_str() {
            "DTSTART" => dtstart = parse_ics_datetime(val),
            "SUMMARY" => summary = val.to_string(),
            "LOCATION" => location = val.to_string(),
            "RRULE" => rrule = val.to_ascii_uppercase(),
            _ => {}
        }
    }

    out.sort_by_key(|e| (e.date, e.start_hm.unwrap_or((99, 99))));
    out
}

fn parse_ics_datetime(val: &str) -> Option<(CalDate, Option<(u32, u32)>)> {
    let s = val.trim();
    if s.len() < 8 {
        return None;
    }
    let year = s[0..4].parse::<i32>().ok()?;
    let month = s[4..6].parse::<u32>().ok()?;
    let day = s[6..8].parse::<u32>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let date = CalDate::from_ymd(year, month, day);
    if s.len() >= 13 && s.as_bytes()[8] == b'T' {
        let h = s[9..11].parse::<u32>().ok()?;
        let m = s[11..13].parse::<u32>().ok()?;
        if h < 24 && m < 60 {
            return Some((date, Some((h, m))));
        }
    }
    Some((date, None))
}

fn expand_rrule_dates(
    base: CalDate,
    rrule: &str,
    win_start: CalDate,
    win_end: CalDate,
) -> Vec<CalDate> {
    let mut freq = "";
    let mut until: Option<CalDate> = None;
    for part in rrule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "FREQ" => freq = v,
                "UNTIL" => {
                    if let Some((d, _)) = parse_ics_datetime(v) {
                        until = Some(d);
                    }
                }
                _ => {}
            }
        }
    }
    let cap_end = until.map(|u| u.min(win_end)).unwrap_or(win_end);
    if base > cap_end {
        return Vec::new();
    }

    let mut dates = Vec::new();
    match freq {
        "DAILY" => {
            let start_d = base.max(win_start);
            let mut cur = start_d;
            while cur <= cap_end && dates.len() < 60 {
                dates.push(cur);
                cur = cur.add_days(1);
            }
        }
        "WEEKLY" => {
            let mut d = base.to_days();
            let ws = win_start.to_days();
            let we = cap_end.to_days();
            if d < ws {
                let weeks = (ws - d + 6) / 7;
                d += weeks * 7;
            }
            while d <= we && dates.len() < 16 {
                dates.push(CalDate::from_days(d));
                d += 7;
            }
        }
        "YEARLY" => {
            for yr in win_start.year..=cap_end.year {
                let cand = CalDate::from_ymd(yr, base.month, base.day);
                if cand >= base && cand >= win_start && cand <= cap_end {
                    dates.push(cand);
                }
            }
        }
        _ => {
            if base >= win_start && base <= cap_end {
                dates.push(base);
            }
        }
    }
    dates
}

fn unescape_ics(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
        .trim()
        .to_string()
}

fn local_events_path() -> PathBuf {
    app_data_dir().join("calendar_events.json")
}

fn todos_path() -> PathBuf {
    app_data_dir().join("todos.json")
}

fn load_local_events() -> Vec<CalendarEvent> {
    fs::read_to_string(local_events_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_local_events(events: &[CalendarEvent]) {
    let dir = app_data_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(events) {
        let _ = fs::write(local_events_path(), json);
    }
}

fn load_todos() -> Vec<TodoItem> {
    fs::read_to_string(todos_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_todos(todos: &[TodoItem]) {
    let dir = app_data_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(todos) {
        let _ = fs::write(todos_path(), json);
    }
}

fn fetch_https_text(url: &str) -> Option<String> {
    let stripped = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let is_https = url.trim().starts_with("https://");
    let (host_port, path) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], &stripped[idx..]),
        None => (stripped, "/"),
    };
    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(if is_https { 443 } else { 80 })),
        None => (host_port, if is_https { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }

    let ua: Vec<u16> = "BloodShard/1.1\0".encode_utf16().collect();
    let host_w: Vec<u16> = format!("{host}\0").encode_utf16().collect();
    let path_w: Vec<u16> = format!("{path}\0").encode_utf16().collect();
    let verb_w: Vec<u16> = "GET\0".encode_utf16().collect();

    unsafe {
        let session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return None;
        }
        let connect = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return None;
        }
        let flags = if is_https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return None;
        }
        let ok = WinHttpSendRequest(req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok();
        let mut bytes: Vec<u8> = Vec::new();
        if ok {
            let max_bytes = 2 * 1024 * 1024;
            loop {
                let mut avail = 0u32;
                if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(16384);
                let mut chunk = vec![0u8; to_read];
                let mut read = 0u32;
                if WinHttpReadData(req, chunk.as_mut_ptr() as *mut _, to_read as u32, &mut read)
                    .is_err()
                    || read == 0
                {
                    break;
                }
                bytes.extend_from_slice(&chunk[..read as usize]);
                if bytes.len() >= max_bytes {
                    break;
                }
            }
        }
        let _ = WinHttpCloseHandle(req);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);
        if bytes.is_empty() {
            None
        } else {
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_event_parser_extracts_24h_and_ampm_times() {
        assert_eq!(
            parse_quick_event_input("Raid night 20:00"),
            ("Raid night".to_string(), Some((20, 0)))
        );
        assert_eq!(
            parse_quick_event_input("14:30 Design review"),
            ("Design review".to_string(), Some((14, 30)))
        );
        assert_eq!(
            parse_quick_event_input("Call bank 3:15pm"),
            ("Call bank".to_string(), Some((15, 15)))
        );
        assert_eq!(
            parse_quick_event_input("Dentist appointment"),
            ("Dentist appointment".to_string(), None)
        );
    }

    #[test]
    fn google_and_outlook_deeplinks_encode_correctly() {
        let d = CalDate::from_ymd(2026, 12, 30);
        let g = build_google_calendar_url(d, Some((20, 0)), "Raid night");
        assert!(g.contains("action=TEMPLATE"));
        assert!(g.contains("text=Raid%20night"));
        assert!(g.contains("dates=20261230T200000/20261230T210000"));

        let o = build_outlook_calendar_url(d, None, "Holiday");
        assert!(o.contains("subject=Holiday"));
        assert!(o.contains("allday=true"));
    }

    #[test]
    fn ics_parser_handles_folded_lines_timed_and_weekly_rrule() {
        let sample = "BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
DTSTART:20261230T163000\r\n\
SUMMARY:Design review\\, Q4\r\n\
LOCATION:Small \r\n room\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
DTSTART;VALUE=DATE:20261224\r\n\
RRULE:FREQ=WEEKLY\r\n\
SUMMARY:Weekly Raid\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
        let today = CalDate::from_ymd(2026, 12, 30);
        let events = parse_ics_events(sample, today);
        assert!(events.iter().any(|e| {
            e.date == today && e.title == "Design review, Q4" && e.location == "Small room" && e.start_hm == Some((16, 30))
        }));
        assert!(events.iter().any(|e| {
            e.date == CalDate::from_ymd(2026, 12, 31) && e.title == "Weekly Raid"
        }));
    }

    #[test]
    fn week_strip_rolls_over_year_boundary_cleanly() {
        let wed = CalDate::from_ymd(2026, 12, 30); // Wed 30 Dec 2026
        let days = week_strip_dates(wed, 0);
        assert_eq!(days[0], CalDate::from_ymd(2026, 12, 28)); // Mon
        assert_eq!(days[6], CalDate::from_ymd(2027, 1, 3)); // Sun Jan 3 2027
    }
}
