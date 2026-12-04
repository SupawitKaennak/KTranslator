#[cfg(target_os = "windows")]
use std::ptr;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{COLORREF, HWND};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::SetWindowRgn;
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{
    GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetLayeredWindowAttributes, LWA_ALPHA, LWA_COLORKEY,
    GetWindowLongW, SetWindowLongW, GWL_EXSTYLE, WS_EX_LAYERED,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

/// Finds a window by its title.
pub fn find_window(window_title: &str) -> Option<isize> {
    #[cfg(target_os = "windows")]
    unsafe {
        let title_w: Vec<u16> = format!("{}\0", window_title).encode_utf16().collect();
        if let Ok(hwnd) = FindWindowW(
            windows::core::PCWSTR(ptr::null()),
            windows::core::PCWSTR(title_w.as_ptr()),
        ) {
            let raw = hwnd.0 as isize;
            if raw != 0 {
                return Some(raw);
            }
        }
    }
    let _ = window_title;
    None
}

/// Prepare a WGPU viewport for per-pixel alpha. Clearing and restoring the
/// layered style removes any previous SetLayeredWindowAttributes state, which
/// would otherwise make UpdateLayeredWindow fail.
#[cfg(target_os = "windows")]
pub fn prepare_alpha_overlay(hwnd_raw: isize, hide_from_capture: bool) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{GetLastError, SetLastError, ERROR_SUCCESS};
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        for next in [style & !(WS_EX_LAYERED.0 as i32), style | WS_EX_LAYERED.0 as i32] {
            SetLastError(ERROR_SUCCESS);
            let previous = SetWindowLongW(hwnd, GWL_EXSTYLE, next);
            if previous == 0 && GetLastError() != ERROR_SUCCESS {
                return Err(anyhow::anyhow!("Failed to configure alpha overlay: {:?}", GetLastError()));
            }
        }
        let affinity = if hide_from_capture { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        if let Err(error) = SetWindowDisplayAffinity(hwnd, affinity) {
            tracing::warn!(?error, "Could not set overlay capture exclusion");
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod alpha_surface {
    use std::{cell::RefCell, collections::HashMap};
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, IsWindow, UpdateLayeredWindow, ULW_ALPHA};

    struct Surface {
        dc: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
        bits: *mut u8,
        size: [usize; 2],
    }

    impl Surface {
        fn new(size: [usize; 2]) -> anyhow::Result<Self> {
            let width = i32::try_from(size[0])?;
            let height = i32::try_from(size[1])?;
            anyhow::ensure!(width > 0 && height > 0, "invalid overlay size");
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32,
                    biCompression: BI_RGB.0, ..Default::default()
                }, ..Default::default()
            };
            unsafe {
                let dc = CreateCompatibleDC(None);
                anyhow::ensure!(!dc.0.is_null(), "CreateCompatibleDC failed");
                let mut bits = std::ptr::null_mut();
                let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(bitmap) => bitmap,
                    Err(error) => { let _ = DeleteDC(dc); return Err(error.into()); }
                };
                let previous = SelectObject(dc, HGDIOBJ(bitmap.0));
                if bits.is_null() || previous.0.is_null() || previous.0 as isize == -1 {
                    if !previous.0.is_null() && previous.0 as isize != -1 {
                        let _ = SelectObject(dc, previous);
                    }
                    let _ = DeleteObject(HGDIOBJ(bitmap.0));
                    let _ = DeleteDC(dc);
                    anyhow::bail!("Unable to initialize overlay bitmap");
                }
                Ok(Self { dc, bitmap, previous, bits: bits.cast(), size })
            }
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                let _ = SelectObject(self.dc, self.previous);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.dc);
            }
        }
    }

    thread_local! {
        static SURFACES: RefCell<HashMap<isize, Surface>> = RefCell::new(HashMap::new());
    }

    pub fn release(hwnd: isize) { SURFACES.with(|surfaces| { surfaces.borrow_mut().remove(&hwnd); }); }

    /// Returns false for a stale image captured before a resize or window close.
    pub fn present(hwnd_raw: isize, image: &egui::ColorImage) -> anyhow::Result<bool> {
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() { return Ok(false); }
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            if (client.right - client.left) as usize != image.size[0]
                || (client.bottom - client.top) as usize != image.size[1] { return Ok(false); }
        }
        let pixel_count = image.size[0].checked_mul(image.size[1]).ok_or_else(|| anyhow::anyhow!("overlay size overflow"))?;
        anyhow::ensure!(pixel_count == image.pixels.len(), "invalid overlay pixel count");
        let byte_count = pixel_count.checked_mul(4).ok_or_else(|| anyhow::anyhow!("overlay size overflow"))?;
        SURFACES.with(|surfaces| -> anyhow::Result<bool> {
            let mut surfaces = surfaces.borrow_mut();
            if surfaces.get(&hwnd_raw).is_none_or(|surface| surface.size != image.size) {
                surfaces.insert(hwnd_raw, Surface::new(image.size)?);
            }
            let surface = surfaces.get_mut(&hwnd_raw).expect("surface was inserted");
            unsafe {
                let dst = std::slice::from_raw_parts_mut(surface.bits, byte_count);
                for (pixel, out) in image.pixels.iter().zip(dst.chunks_exact_mut(4)) {
                    let [r, g, b, a] = pixel.to_array();
                    out.copy_from_slice(&[b, g, r, a]);
                }
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8, BlendFlags: 0,
                    SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(hwnd, None, None,
                    Some(&SIZE { cx: image.size[0] as i32, cy: image.size[1] as i32 }),
                    Some(surface.dc), Some(&POINT { x: 0, y: 0 }), COLORREF(0), Some(&blend), ULW_ALPHA)?;
            }
            Ok(true)
        })
    }
}

#[cfg(target_os = "windows")]
pub use alpha_surface::{present as present_alpha_overlay, release as release_alpha_overlay};




/// Applies transparency color-key and capture exclusion to a window.
pub fn apply_overlay_attributes(hwnd_raw: isize, hide_from_capture: bool) {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex_style & WS_EX_LAYERED.0 as i32) == 0 {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED.0 as i32);
        }

        // Exclude from capture if requested to prevent OCR feedback loops.
        // NOTE: WDA_EXCLUDEFROMCAPTURE has a known Windows bug where it turns the transparent background completely black.
        // To work around this, we MUST use LWA_COLORKEY with Black (0) so Windows punches holes in the black background.
        if hide_from_capture {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_COLORKEY | LWA_ALPHA);
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        } else {
            // When capture exclusion is off, we don't need the color key workaround.
            // We use LWA_ALPHA to disable the color key, allowing standard DWM per-pixel alpha composition to work flawlessly.
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }
    }
    let _ = hwnd_raw;
    let _ = hide_from_capture;
}

/// Excludes the window from screen capture without making it color-keyed transparent.
pub fn set_window_capture_exclusion(hwnd_raw: isize, hide_from_capture: bool) {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        if hide_from_capture {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        } else {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
    }
    let _ = hwnd_raw;
    let _ = hide_from_capture;
}

/// Sets the global window alpha transparency, preserving the color key if needed.
pub fn set_window_alpha(hwnd_raw: isize, alpha: u8, hide_from_capture: bool) {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex_style & WS_EX_LAYERED.0 as i32) == 0 {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED.0 as i32);
        }
        if hide_from_capture {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_COLORKEY | LWA_ALPHA);
        } else {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
    let _ = hwnd_raw;
    let _ = alpha;
    let _ = hide_from_capture;
}

/// Clears the custom window region, restoring the window to solid (no holes).
pub fn clear_window_region(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let _ = SetWindowRgn(hwnd, None, true);
    }
    let _ = hwnd_raw;
}

/// Boosts the current process priority to Above Normal to ensure
/// background threads (OCR/Translation) get enough CPU cycles during gaming.
pub fn boost_process_priority() {
    #[cfg(target_os = "windows")]
    unsafe {
        let handle = GetCurrentProcess();
        let _ = SetPriorityClass(handle, ABOVE_NORMAL_PRIORITY_CLASS);
    }
}
