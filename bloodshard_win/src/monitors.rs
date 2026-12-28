use std::ffi::c_void;
use windows::Win32::Foundation::{BOOL, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
    MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};

const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: u32,
    pub name: String,
    pub device_name: String,
    pub rc_monitor: RECT,
    pub rc_work: RECT,
    pub dpi: f32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn dpi_scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5)
    }

    pub fn work_width_px(&self) -> i32 {
        (self.rc_work.right - self.rc_work.left).max(320)
    }

    pub fn work_height_px(&self) -> i32 {
        (self.rc_work.bottom - self.rc_work.top).max(200)
    }

    pub fn work_width_dip(&self) -> f32 {
        self.work_width_px() as f32 / self.dpi_scale()
    }

    pub fn work_height_dip(&self) -> f32 {
        self.work_height_px() as f32 / self.dpi_scale()
    }

    pub fn monitor_width_px(&self) -> i32 {
        (self.rc_monitor.right - self.rc_monitor.left).max(320)
    }

    pub fn monitor_height_px(&self) -> i32 {
        (self.rc_monitor.bottom - self.rc_monitor.top).max(200)
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut raw: Vec<(HMONITOR, MONITORINFOEXW)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_mon_proc),
            LPARAM(&mut raw as *mut Vec<(HMONITOR, MONITORINFOEXW)> as isize),
        );
    }

    // Sort primary first, then left-to-right, top-to-bottom for stable indices
    raw.sort_by(|a, b| {
        let a_pri = (a.1.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
        let b_pri = (b.1.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
        b_pri
            .cmp(&a_pri)
            .then_with(|| a.1.monitorInfo.rcMonitor.left.cmp(&b.1.monitorInfo.rcMonitor.left))
            .then_with(|| a.1.monitorInfo.rcMonitor.top.cmp(&b.1.monitorInfo.rcMonitor.top))
    });

    let mut result = Vec::with_capacity(raw.len());
    for (idx, (hmon, info)) in raw.into_iter().enumerate() {
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0;
        let dev_len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..dev_len]);

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        unsafe {
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        }
        let dpi = if dpi_x >= 48 { dpi_x as f32 } else { 96.0 };

        let rc_mon = info.monitorInfo.rcMonitor;
        let rc_work = info.monitorInfo.rcWork;
        let name = if is_primary {
            format!("Display {} (Primary)", idx + 1)
        } else {
            format!("Display {}", idx + 1)
        };

        result.push(MonitorInfo {
            index: idx as u32,
            name,
            device_name,
            rc_monitor: rc_mon,
            rc_work,
            dpi,
            is_primary,
        });
    }

    if result.is_empty() {
        result.push(MonitorInfo {
            index: 0,
            name: "Display 1 (Primary · 1920x1080)".to_string(),
            device_name: r"\\.\DISPLAY1".to_string(),
            rc_monitor: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            rc_work: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1032,
            },
            dpi: 96.0,
            is_primary: true,
        });
    }

    result
}

unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<(HMONITOR, MONITORINFOEXW)>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut _).as_bool() {
        list.push((hmon, info));
    }
    BOOL(1)
}

/// Returns the monitor containing the cursor (or foreground window, falling back to primary).
pub fn active_monitor<'a>(monitors: &'a [MonitorInfo]) -> &'a MonitorInfo {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
            if let Some(m) = match_hmonitor(hmon, monitors) {
                return m;
            }
        }
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
            if let Some(m) = match_hmonitor(hmon, monitors) {
                return m;
            }
        }
    }
    monitors
        .iter()
        .find(|m| m.is_primary)
        .unwrap_or(&monitors[0])
}

unsafe fn match_hmonitor<'a>(
    hmon: HMONITOR,
    monitors: &'a [MonitorInfo],
) -> Option<&'a MonitorInfo> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut c_void as *mut _).as_bool() {
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let dev = String::from_utf16_lossy(&info.szDevice[..len]);
        return monitors.iter().find(|m| m.device_name == dev);
    }
    None
}
