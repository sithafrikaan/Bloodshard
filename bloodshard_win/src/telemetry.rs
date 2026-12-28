use libloading::Library;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::time::Instant;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub const PERF_HISTORY_LEN: usize = 60;

#[derive(Debug, Clone)]
pub struct PerfHistory {
    pub cpu: VecDeque<f32>,
    pub ram: VecDeque<f32>,
    pub gpu_util: VecDeque<f32>,
    pub gpu_temp: VecDeque<f32>,
    pub ping_ms: VecDeque<f32>,
    pub net_mbps: VecDeque<f32>,
}

impl Default for PerfHistory {
    fn default() -> Self {
        Self {
            cpu: VecDeque::with_capacity(PERF_HISTORY_LEN),
            ram: VecDeque::with_capacity(PERF_HISTORY_LEN),
            gpu_util: VecDeque::with_capacity(PERF_HISTORY_LEN),
            gpu_temp: VecDeque::with_capacity(PERF_HISTORY_LEN),
            ping_ms: VecDeque::with_capacity(PERF_HISTORY_LEN),
            net_mbps: VecDeque::with_capacity(PERF_HISTORY_LEN),
        }
    }
}

impl PerfHistory {
    fn push_ring(ring: &mut VecDeque<f32>, val: f32) {
        if ring.len() >= PERF_HISTORY_LEN {
            ring.pop_front();
        }
        ring.push_back(val);
    }

    pub fn push_rig(&mut self, t: &RigTelemetry) {
        Self::push_ring(&mut self.cpu, t.cpu_percent.clamp(0.0, 100.0));
        Self::push_ring(&mut self.ram, t.ram_percent.clamp(0.0, 100.0));
        Self::push_ring(&mut self.gpu_util, t.gpu_percent.clamp(0.0, 100.0));
        Self::push_ring(&mut self.gpu_temp, t.gpu_temp_c.clamp(0.0, 115.0));
    }

    pub fn push_net(&mut self, ping_ms: f32, total_mbps: f32) {
        Self::push_ring(&mut self.ping_ms, ping_ms.max(0.0));
        Self::push_ring(&mut self.net_mbps, total_mbps.max(0.0));
    }
}

#[derive(Debug, Clone)]
pub struct TopResourceApp {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub ram_mb: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RigTelemetry {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub gpu_percent: f32,
    pub gpu_temp_c: f32,
    pub has_gpu: bool,
}

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlReturn = i32;
type NvmlDevice = *mut c_void;
const NVML_SUCCESS: NvmlReturn = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

struct NvmlReader {
    _lib: Library,
    device: NvmlDevice,
    get_util: unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn,
    get_temp: unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> NvmlReturn,
    shutdown: unsafe extern "C" fn() -> NvmlReturn,
}

impl NvmlReader {
    fn try_load() -> Option<Self> {
        unsafe {
            // Try standard system32 nvml.dll, then NVIDIA NVSMI fallback path
            let lib = Library::new("nvml.dll")
                .or_else(|_| {
                    Library::new(r"C:\Windows\System32\nvml.dll")
                })
                .or_else(|_| {
                    Library::new(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll")
                })
                .ok()?;

            let init_v2: libloading::Symbol<unsafe extern "C" fn() -> NvmlReturn> = lib
                .get(b"nvmlInit_v2\0")
                .or_else(|_| lib.get(b"nvmlInit\0"))
                .ok()?;

            if init_v2() != NVML_SUCCESS {
                return None;
            }

            let get_handle: libloading::Symbol<
                unsafe extern "C" fn(u32, *mut NvmlDevice) -> NvmlReturn,
            > = lib
                .get(b"nvmlDeviceGetHandleByIndex_v2\0")
                .or_else(|_| lib.get(b"nvmlDeviceGetHandleByIndex\0"))
                .ok()?;

            let mut device: NvmlDevice = std::ptr::null_mut();
            if get_handle(0, &mut device) != NVML_SUCCESS || device.is_null() {
                if let Ok(sd) = lib.get::<unsafe extern "C" fn() -> NvmlReturn>(b"nvmlShutdown\0") {
                    sd();
                }
                return None;
            }

            let get_util: unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn =
                *lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?;
            let get_temp: unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> NvmlReturn =
                *lib.get(b"nvmlDeviceGetTemperature\0").ok()?;
            let shutdown: unsafe extern "C" fn() -> NvmlReturn =
                *lib.get(b"nvmlShutdown\0").ok()?;

            Some(Self {
                _lib: lib,
                device,
                get_util,
                get_temp,
                shutdown,
            })
        }
    }

    fn read(&self) -> Option<(f32, f32)> {
        unsafe {
            let mut util = NvmlUtilization { gpu: 0, memory: 0 };
            let mut temp: u32 = 0;
            let u_ok = (self.get_util)(self.device, &mut util) == NVML_SUCCESS;
            let t_ok =
                (self.get_temp)(self.device, NVML_TEMPERATURE_GPU, &mut temp) == NVML_SUCCESS;
            if u_ok || t_ok {
                Some((
                    if u_ok { util.gpu as f32 } else { 0.0 },
                    if t_ok { temp as f32 } else { 0.0 },
                ))
            } else {
                None
            }
        }
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}

pub struct TelemetryMonitor {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    initialized_cpu: bool,
    nvml_tried: bool,
    nvml: Option<NvmlReader>,
    pub latest: RigTelemetry,
    pub history: PerfHistory,
    logical_cpus: f64,
    prev_proc_times: HashMap<u32, u64>,
    prev_proc_sample_at: Option<Instant>,
}

impl TelemetryMonitor {
    pub fn new() -> Self {
        let logical_cpus = unsafe {
            let mut si = SYSTEM_INFO::default();
            GetSystemInfo(&mut si);
            (si.dwNumberOfProcessors.max(1)) as f64
        };
        let mut mon = Self {
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            initialized_cpu: false,
            nvml_tried: false,
            nvml: None,
            latest: RigTelemetry::default(),
            history: PerfHistory::default(),
            logical_cpus,
            prev_proc_times: HashMap::new(),
            prev_proc_sample_at: None,
        };
        mon.sample();
        mon
    }

    /// Loads nvml.dll dynamically on demand (deferred past initial window show for <150ms startup).
    pub fn ensure_gpu_init(&mut self) {
        if !self.nvml_tried {
            self.nvml_tried = true;
            self.nvml = NvmlReader::try_load();
        }
    }

    pub fn sample(&mut self) -> RigTelemetry {
        let cpu = self.sample_cpu();
        let (ram_pct, ram_used_gb, ram_total_gb) = sample_memory();
        let (gpu_pct, gpu_temp, has_gpu) = match &self.nvml {
            Some(nvml) => match nvml.read() {
                Some((u, t)) => (u, t, true),
                None => (0.0, 0.0, false),
            },
            None => (0.0, 0.0, false),
        };

        self.latest = RigTelemetry {
            cpu_percent: cpu,
            ram_percent: ram_pct,
            ram_used_gb,
            ram_total_gb,
            gpu_percent: gpu_pct,
            gpu_temp_c: gpu_temp,
            has_gpu,
        };
        self.history.push_rig(&self.latest);
        self.latest
    }

    pub fn push_network_sample(&mut self, ping_ms: f32, down_mbps: f32, up_mbps: f32) {
        self.history
            .push_net(ping_ms.max(0.0), (down_mbps + up_mbps).max(0.0));
    }

    /// Samples top resource-consuming user apps (grouped by executable name so multi-process apps
    /// like Firefox/Discord show their true combined RAM & CPU%). Only invoked while the
    /// Performance Popover is open (zero background cost at rest).
    pub fn sample_top_resource_apps(
        &mut self,
        sort_by_cpu: bool,
        limit: usize,
    ) -> Vec<TopResourceApp> {
        let now = Instant::now();
        let elapsed_100ns = self
            .prev_proc_sample_at
            .map(|t| (now.duration_since(t).as_secs_f64() * 10_000_000.0).max(1.0))
            .unwrap_or(0.0);
        let has_prev = elapsed_100ns > 50_000.0;

        let mut next_times: HashMap<u32, u64> = HashMap::new();
        // key: lowercase exe name -> (display_name, primary_pid, max_pid_ram_mb, total_ram_mb, total_cpu_pct)
        let mut grouped: HashMap<String, (String, u32, f32, f32, f32)> = HashMap::new();

        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Vec::new();
            };
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid > 4 {
                        let raw_len = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        let exe_name = String::from_utf16_lossy(&pe.szExeFile[..raw_len]);
                        let low = exe_name.to_ascii_lowercase();
                        if !low.is_empty()
                            && low != "system"
                            && low != "system idle process"
                            && low != "registry"
                            && low != "memory compression"
                            && low != "svchost.exe"
                        {
                            if let Ok(handle) =
                                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                            {
                                let mut pmc = PROCESS_MEMORY_COUNTERS {
                                    cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                    ..Default::default()
                                };
                                let ram_mb = if GetProcessMemoryInfo(
                                    handle,
                                    &mut pmc,
                                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                )
                                .is_ok()
                                {
                                    pmc.WorkingSetSize as f32 / (1024.0 * 1024.0)
                                } else {
                                    0.0
                                };

                                let mut cr = FILETIME::default();
                                let mut ex = FILETIME::default();
                                let mut kt = FILETIME::default();
                                let mut ut = FILETIME::default();
                                let cpu_pct = if GetProcessTimes(
                                    handle, &mut cr, &mut ex, &mut kt, &mut ut,
                                )
                                .is_ok()
                                {
                                    let cur_total = filetime_to_u64(kt)
                                        .saturating_add(filetime_to_u64(ut));
                                    next_times.insert(pid, cur_total);
                                    if has_prev {
                                        if let Some(&prev_total) = self.prev_proc_times.get(&pid) {
                                            let delta = cur_total.saturating_sub(prev_total) as f64;
                                            ((delta / (elapsed_100ns * self.logical_cpus)) * 100.0)
                                                .clamp(0.0, 100.0)
                                                as f32
                                        } else {
                                            0.0
                                        }
                                    } else {
                                        0.0
                                    }
                                } else {
                                    0.0
                                };

                                let _ = CloseHandle(handle);

                                if ram_mb >= 4.0 || cpu_pct >= 0.2 {
                                    let pretty = pretty_process_name(&exe_name);
                                    let entry = grouped.entry(low).or_insert((
                                        pretty, pid, ram_mb, 0.0, 0.0,
                                    ));
                                    if ram_mb > entry.2 {
                                        entry.1 = pid;
                                        entry.2 = ram_mb;
                                    }
                                    entry.3 += ram_mb;
                                    entry.4 = (entry.4 + cpu_pct).clamp(0.0, 100.0);
                                }
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }

        self.prev_proc_times = next_times;
        self.prev_proc_sample_at = Some(now);

        let mut list: Vec<TopResourceApp> = grouped
            .into_values()
            .map(|(name, pid, _max_r, ram_mb, cpu_pct)| TopResourceApp {
                pid,
                name,
                cpu_pct,
                ram_mb,
            })
            .collect();

        if sort_by_cpu && has_prev {
            list.sort_by(|a, b| {
                b.cpu_pct
                    .partial_cmp(&a.cpu_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        b.ram_mb
                            .partial_cmp(&a.ram_mb)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });
        } else {
            list.sort_by(|a, b| {
                b.ram_mb
                    .partial_cmp(&a.ram_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        list.truncate(limit);
        list
    }

    fn sample_cpu(&mut self) -> f32 {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
                return self.latest.cpu_percent;
            }
        }
        let idle_u = filetime_to_u64(idle);
        let kernel_u = filetime_to_u64(kernel);
        let user_u = filetime_to_u64(user);

        if !self.initialized_cpu {
            self.prev_idle = idle_u;
            self.prev_kernel = kernel_u;
            self.prev_user = user_u;
            self.initialized_cpu = true;
            return 0.0;
        }

        let d_idle = idle_u.saturating_sub(self.prev_idle);
        let d_kernel = kernel_u.saturating_sub(self.prev_kernel);
        let d_user = user_u.saturating_sub(self.prev_user);
        let total = d_kernel.saturating_add(d_user);

        self.prev_idle = idle_u;
        self.prev_kernel = kernel_u;
        self.prev_user = user_u;

        if total == 0 {
            return self.latest.cpu_percent;
        }
        let busy = total.saturating_sub(d_idle);
        ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

fn pretty_process_name(exe: &str) -> String {
    let stem = exe
        .strip_suffix(".exe")
        .or_else(|| exe.strip_suffix(".EXE"))
        .unwrap_or(exe);
    match stem.to_ascii_lowercase().as_str() {
        "firefox" => "Firefox".to_string(),
        "chrome" => "Chrome".to_string(),
        "msedge" => "Edge".to_string(),
        "discord" => "Discord".to_string(),
        "code" => "VS Code".to_string(),
        "steam" | "steamwebhelper" => "Steam".to_string(),
        "spotify" => "Spotify".to_string(),
        "explorer" => "File Explorer".to_string(),
        "antigravity" => "Antigravity".to_string(),
        "bloodshard" => "BloodShard".to_string(),
        "dwm" => "Windows DWM".to_string(),
        "windowsterminal" => "Terminal".to_string(),
        _ => {
            let mut ch = stem.chars();
            match ch.next() {
                Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
                None => exe.to_string(),
            }
        }
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn sample_memory() -> (f32, f32, f32) {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut status).is_ok() && status.ullTotalPhys > 0 {
            let total_gb = status.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let avail_gb = status.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let used_gb = (total_gb - avail_gb).max(0.0);
            let pct = status.dwMemoryLoad as f32;
            return (pct, used_gb as f32, total_gb as f32);
        }
    }
    (0.0, 0.0, 0.0)
}
