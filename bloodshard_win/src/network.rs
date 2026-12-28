//! Casual low-overhead Network Ping & Router Throughput monitor for BloodShard v0.03.
//!
//! Design invariants:
//! - Polls at most once every **3 seconds** (never spams ICMP pings).
//! - Accepts `paused: bool` so it does **ZERO** work while a fullscreen game is focused.
//! - Runs ICMP echo (`IcmpCreateFile` + `IcmpSendEcho` to `1.1.1.1`, fallback `8.8.8.8`)
//!   on a single parked background thread woken only on demand — never stalls the UI thread
//!   and consumes 0% CPU when paused or idle.
//! - Computes live `down_mbps` / `up_mbps` from 64-bit `GetIfTable2` non-loopback active
//!   interface byte deltas.

#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY,
    IP_SUCCESS, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

pub const MIN_POLL_INTERVAL: Duration = Duration::from_secs(3);
const ICMP_TIMEOUT_MS: u32 = 1000;
const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetworkSnapshot {
    pub ping_ms: f32,
    pub down_mbps: f32,
    pub up_mbps: f32,
    pub online: bool,
}

impl Default for NetworkSnapshot {
    fn default() -> Self {
        Self {
            ping_ms: -1.0,
            down_mbps: 0.0,
            up_mbps: 0.0,
            online: false,
        }
    }
}

struct SharedState {
    latest: NetworkSnapshot,
    poll_requested: bool,
    in_flight: bool,
    shutdown: bool,
}

pub struct NetworkMonitor {
    cached: NetworkSnapshot,
    last_trigger: Option<Instant>,
    prev_rx: Option<u64>,
    prev_tx: Option<u64>,
    prev_if_time: Option<Instant>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    worker_spawned: bool,
}

impl Default for NetworkMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkMonitor {
    /// Lazy constructor — zero threads spawned and zero network calls on startup.
    pub fn new() -> Self {
        Self {
            cached: NetworkSnapshot::default(),
            last_trigger: None,
            prev_rx: None,
            prev_tx: None,
            prev_if_time: None,
            shared: Arc::new((
                Mutex::new(SharedState {
                    latest: NetworkSnapshot::default(),
                    poll_requested: false,
                    in_flight: false,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            worker_spawned: false,
        }
    }

    pub fn snapshot(&self) -> NetworkSnapshot {
        self.cached
    }

    /// Polls network stats if unpaused and at least 3 seconds have elapsed since the last poll.
    /// When `paused == true` (e.g. fullscreen game focused), performs ZERO work and returns
    /// the last cached snapshot immediately.
    pub fn poll_if_due(&mut self, paused: bool) -> NetworkSnapshot {
        if paused {
            return self.cached;
        }

        // Pull latest ICMP result from worker without blocking.
        if let Ok(state) = self.shared.0.try_lock() {
            self.cached.ping_ms = state.latest.ping_ms;
            self.cached.online = state.latest.online;
        }

        let now = Instant::now();
        if !should_trigger_poll(paused, self.last_trigger, now, MIN_POLL_INTERVAL) {
            return self.cached;
        }

        self.last_trigger = Some(now);

        // 1. Lightweight router throughput via GetIfTable2 byte deltas (microseconds, non-blocking).
        if let Some((rx, tx)) = read_interface_octets() {
            if let (Some(prev_rx), Some(prev_tx), Some(prev_t)) =
                (self.prev_rx, self.prev_tx, self.prev_if_time)
            {
                let dt = now.saturating_duration_since(prev_t).as_secs_f64();
                self.cached.down_mbps = compute_mbps(prev_rx, rx, dt);
                self.cached.up_mbps = compute_mbps(prev_tx, tx, dt);
            }
            self.prev_rx = Some(rx);
            self.prev_tx = Some(tx);
            self.prev_if_time = Some(now);
        }

        // 2. Wake parked ICMP worker thread (lazily created on first unpaused poll).
        self.ensure_worker_started();
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            if !state.in_flight {
                state.poll_requested = true;
                cvar.notify_one();
            }
        }

        self.cached
    }

    fn ensure_worker_started(&mut self) {
        if self.worker_spawned {
            return;
        }
        self.worker_spawned = true;
        let shared = Arc::clone(&self.shared);
        let _ = thread::Builder::new()
            .name("bloodshard-net-ping".to_string())
            .stack_size(64 * 1024)
            .spawn(move || icmp_worker_loop(shared));
    }
}

impl Drop for NetworkMonitor {
    fn drop(&mut self) {
        if self.worker_spawned {
            let (lock, cvar) = &*self.shared;
            if let Ok(mut state) = lock.lock() {
                state.shutdown = true;
                cvar.notify_one();
            }
        }
    }
}

/// Pure gate function determining whether a new poll should fire (unit-tested).
pub fn should_trigger_poll(
    paused: bool,
    last_trigger: Option<Instant>,
    now: Instant,
    min_interval: Duration,
) -> bool {
    if paused {
        return false;
    }
    match last_trigger {
        None => true,
        Some(prev) => now.saturating_duration_since(prev) >= min_interval,
    }
}

/// Pure throughput math converting a byte counter delta over `elapsed_secs` into Mbps.
/// Safely handles counter wraps/resets (`curr < prev`) and zero/tiny time intervals.
pub fn compute_mbps(prev_bytes: u64, curr_bytes: u64, elapsed_secs: f64) -> f32 {
    if elapsed_secs <= 0.001 || curr_bytes < prev_bytes {
        return 0.0;
    }
    let delta = curr_bytes - prev_bytes;
    let mbps = (delta as f64) * 8.0 / elapsed_secs / 1_000_000.0;
    if mbps.is_finite() && mbps >= 0.0 {
        mbps as f32
    } else {
        0.0
    }
}

fn icmp_worker_loop(shared: Arc<(Mutex<SharedState>, Condvar)>) {
    let (lock, cvar) = &*shared;
    loop {
        {
            let mut state = match lock.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while !state.poll_requested && !state.shutdown {
                state = match cvar.wait(state) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if state.shutdown {
                return;
            }
            state.poll_requested = false;
            state.in_flight = true;
        }

        // Perform single lightweight ICMP ping to 1.1.1.1 (fallback 8.8.8.8)
        let ping = send_icmp_ping([1, 1, 1, 1]).or_else(|| send_icmp_ping([8, 8, 8, 8]));

        if let Ok(mut state) = lock.lock() {
            match ping {
                Some(ms) => {
                    state.latest.ping_ms = ms;
                    state.latest.online = true;
                }
                None => {
                    state.latest.ping_ms = -1.0;
                    state.latest.online = false;
                }
            }
            state.in_flight = false;
        }
    }
}

fn send_icmp_ping(ipv4: [u8; 4]) -> Option<f32> {
    unsafe {
        let handle: HANDLE = IcmpCreateFile().ok()?;
        if handle.is_invalid() {
            return None;
        }

        let payload: [u8; 16] = *b"BloodShardPing03";
        let mut reply_buf = [0u8; 128];
        let dest_addr = u32::from_ne_bytes(ipv4);

        let reply_count = IcmpSendEcho(
            handle,
            dest_addr,
            payload.as_ptr() as *const c_void,
            payload.len() as u16,
            None,
            reply_buf.as_mut_ptr() as *mut c_void,
            reply_buf.len() as u32,
            ICMP_TIMEOUT_MS,
        );

        let _ = IcmpCloseHandle(handle);

        if reply_count == 0 {
            return None;
        }

        let reply = &*(reply_buf.as_ptr() as *const ICMP_ECHO_REPLY);
        if reply.Status == IP_SUCCESS {
            Some(reply.RoundTripTime as f32)
        } else {
            None
        }
    }
}

/// Sums `(InOctets, OutOctets)` across active non-loopback hardware network interfaces
/// via `GetIfTable2`. Falls back to active Ethernet/Wi-Fi rows if no hardware bit is set.
fn read_interface_octets() -> Option<(u64, u64)> {
    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table_ptr) != NO_ERROR || table_ptr.is_null() {
            return None;
        }

        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);

        let mut hw_rx: u64 = 0;
        let mut hw_tx: u64 = 0;
        let mut hw_found = false;

        let mut fallback_rx: u64 = 0;
        let mut fallback_tx: u64 = 0;

        for row in rows {
            if row.OperStatus != IfOperStatusUp {
                continue;
            }
            if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
                continue;
            }

            // Bit 0 of InterfaceAndOperStatusFlags is `HardwareInterface`
            let is_hardware = (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0;
            if is_hardware {
                hw_rx = hw_rx.saturating_add(row.InOctets);
                hw_tx = hw_tx.saturating_add(row.OutOctets);
                hw_found = true;
            } else if row.Type == IF_TYPE_ETHERNET_CSMACD || row.Type == IF_TYPE_IEEE80211 {
                fallback_rx = fallback_rx.saturating_add(row.InOctets);
                fallback_tx = fallback_tx.saturating_add(row.OutOctets);
            }
        }

        FreeMibTable(table_ptr as *const c_void);

        if hw_found {
            Some((hw_rx, hw_tx))
        } else {
            Some((fallback_rx, fallback_tx))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mbps_delta_math_is_accurate_and_handles_edge_cases() {
        // 1,250,000 bytes/s * 8 bits = 10,000,000 bits/s = 10.0 Mbps
        let ten_mbps = compute_mbps(1_000_000, 2_250_000, 1.0);
        assert!((ten_mbps - 10.0).abs() < 0.001, "got {ten_mbps}");

        // Over a 3-second polling window: 37,500,000 bytes = 100.0 Mbps
        let hundred_mbps = compute_mbps(0, 37_500_000, 3.0);
        assert!((hundred_mbps - 100.0).abs() < 0.001, "got {hundred_mbps}");

        // Counter wrap / reset returns 0.0 safely
        assert_eq!(compute_mbps(5_000_000, 1_000, 3.0), 0.0);

        // Zero or tiny elapsed time returns 0.0 safely
        assert_eq!(compute_mbps(0, 1_000_000, 0.0), 0.0);
        assert_eq!(compute_mbps(0, 1_000_000, 0.0001), 0.0);
    }

    #[test]
    fn pause_gating_and_three_second_throttle() {
        let t0 = Instant::now();

        // Paused ALWAYS blocks polling, even on first call or after 10 seconds
        assert!(!should_trigger_poll(true, None, t0, MIN_POLL_INTERVAL));
        assert!(!should_trigger_poll(
            true,
            Some(t0),
            t0 + Duration::from_secs(10),
            MIN_POLL_INTERVAL
        ));

        // Unpaused first call triggers immediately
        assert!(should_trigger_poll(false, None, t0, MIN_POLL_INTERVAL));

        // Within 3s window -> throttled
        assert!(!should_trigger_poll(
            false,
            Some(t0),
            t0 + Duration::from_millis(2999),
            MIN_POLL_INTERVAL
        ));

        // At or after 3s -> allowed
        assert!(should_trigger_poll(
            false,
            Some(t0),
            t0 + Duration::from_secs(3),
            MIN_POLL_INTERVAL
        ));
    }

    #[test]
    fn monitor_paused_poll_does_zero_work_and_spawns_no_worker() {
        let mut mon = NetworkMonitor::new();
        let snap = mon.poll_if_due(true);
        assert!(!mon.worker_spawned);
        assert!(mon.last_trigger.is_none());
        assert_eq!(snap.ping_ms, -1.0);
        assert!(!snap.online);
    }
}
