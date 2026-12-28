use std::path::PathBuf;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapInterpolationModeFant, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallpaperColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Default for WallpaperColor {
    fn default() -> Self {
        // Rich dark slate-crimson fallback if wallpaper cannot be read
        Self {
            r: 42,
            g: 48,
            b: 64,
        }
    }
}

pub struct WallpaperSampler {
    last_path: Option<PathBuf>,
    last_color: WallpaperColor,
}

impl WallpaperSampler {
    pub fn new() -> Self {
        Self {
            last_path: None,
            last_color: WallpaperColor::default(),
        }
    }

    pub fn current_color(&self) -> WallpaperColor {
        self.last_color
    }

    /// Reads the current Windows wallpaper path and recomputes dominant RGB if it changed.
    /// Returns Some(color) if sampled or updated.
    pub fn refresh(&mut self, force: bool) -> Option<WallpaperColor> {
        let path = get_wallpaper_path()?;
        if !force && self.last_path.as_ref() == Some(&path) {
            return None;
        }
        self.last_path = Some(path.clone());
        if let Some(color) = sample_image_dominant_rgb(&path) {
            self.last_color = color;
            return Some(color);
        }
        None
    }
}

fn get_wallpaper_path() -> Option<PathBuf> {
    let mut buf = [0u16; 520];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..len]);
    let p = PathBuf::from(s);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

fn sample_image_dominant_rgb(path: &PathBuf) -> Option<WallpaperColor> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;

        let wide = HSTRING::from(path.as_os_str());
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;

        let frame = decoder.GetFrame(0).ok()?;

        // Downscale to 32x32 for fast, low-memory average + saturation weighting
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, 32, 32, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                windows::Win32::Graphics::Imaging::WICBitmapDitherTypeNone,
                None,
                0.0,
                windows::Win32::Graphics::Imaging::WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = 32 * 4;
        let mut pixels = vec![0u8; (stride * 32) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;

        let mut sum_r = 0.0f64;
        let mut sum_g = 0.0f64;
        let mut sum_b = 0.0f64;
        let mut total_w = 0.0f64;

        for chunk in pixels.chunks_exact(4) {
            let b = chunk[0] as f64;
            let g = chunk[1] as f64;
            let r = chunk[2] as f64;

            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = if max_c > 1.0 {
                (max_c - min_c) / max_c
            } else {
                0.0
            };
            let luma = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;

            // Favor mildly colorful midtones over pure black/white pixels
            let midtone_w = 1.0 - (2.0 * (luma - 0.5)).abs().powf(1.8);
            let weight = 0.20 + sat * 1.4 + midtone_w * 0.5;

            sum_r += r * weight;
            sum_g += g * weight;
            sum_b += b * weight;
            total_w += weight;
        }

        if total_w <= 0.0 {
            return None;
        }

        Some(WallpaperColor {
            r: (sum_r / total_w).clamp(0.0, 255.0) as u8,
            g: (sum_g / total_w).clamp(0.0, 255.0) as u8,
            b: (sum_b / total_w).clamp(0.0, 255.0) as u8,
        })
    }
}
