#[cfg(target_os = "windows")]
use std::ptr;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{COLORREF, HWND};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_EXSTYLE, GetWindowLongW, LWA_ALPHA, LWA_COLORKEY, SetLayeredWindowAttributes,
    SetWindowLongW, WS_EX_LAYERED,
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

/// Keep WGPU's swapchain invisible and present its captured pixels in a
/// separate layered window. Presenting both to one HWND can flash opaque frames.
#[cfg(target_os = "windows")]
pub fn prepare_alpha_overlay(hwnd_raw: isize, hide_from_capture: bool) -> anyhow::Result<isize> {
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, RegisterClassW,
        WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::core::w;
    unsafe extern "system" fn overlay_wndproc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match message {
                // This HWND is painted exclusively by UpdateLayeredWindow. Never
                // let the default control background flash during a resize/show.
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let _ = BeginPaint(hwnd, &mut paint);
                    let _ = EndPaint(hwnd, &paint);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, message, wparam, lparam),
            }
        }
    }
    static CLASS_REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let renderer = HWND(hwnd_raw as *mut _);
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let registered = CLASS_REGISTERED.get_or_init(|| {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: w!("KTranslatorAlphaSurface"),
                lpfnWndProc: Some(overlay_wndproc),
                ..Default::default() // No background brush.
            }) != 0
        });
        anyhow::ensure!(*registered, "Could not register alpha overlay window class");
        let mut rect = RECT::default();
        GetWindowRect(renderer, &mut rect)?;
        let display = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("KTranslatorAlphaSurface"),
            w!("KTranslator Alpha Overlay"),
            WS_POPUP,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(instance),
            None,
        )?;
        let style = GetWindowLongW(renderer, GWL_EXSTYLE);
        let _ = SetWindowLongW(renderer, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as i32);
        if let Err(error) = SetLayeredWindowAttributes(renderer, COLORREF(0), 0, LWA_ALPHA) {
            let _ = DestroyWindow(display);
            return Err(error.into());
        }
        let affinity = if hide_from_capture {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        if let Err(error) = SetWindowDisplayAffinity(display, affinity) {
            tracing::warn!(?error, "Could not set overlay capture exclusion");
        }
        Ok(display.0 as isize)
    }
}

#[cfg(target_os = "windows")]
pub fn sync_alpha_overlay(renderer_raw: isize, display_raw: isize) -> anyhow::Result<()> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
    };
    unsafe {
        let mut source = RECT::default();
        let mut target = RECT::default();
        GetWindowRect(HWND(renderer_raw as *mut _), &mut source)?;
        GetWindowRect(HWND(display_raw as *mut _), &mut target)?;
        if source != target {
            SetWindowPos(
                HWND(display_raw as *mut _),
                None,
                source.left,
                source.top,
                source.right - source.left,
                source.bottom - source.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
    }
    Ok(())
}

/// Winit can reapply Win32 window styles on visibility or state changes.
/// Reassert global alpha zero only if those changes removed it.
#[cfg(target_os = "windows")]
pub fn keep_alpha_renderer_hidden(hwnd_raw: isize) -> anyhow::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
    };
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (style & WS_EX_LAYERED.0 as i32) == 0 {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as i32);
        }
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        let current = GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags));
        if current.is_err() || alpha != 0 || !flags.contains(LWA_ALPHA) {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn show_alpha_overlay(hwnd_raw: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
    unsafe {
        let _ = ShowWindow(HWND(hwnd_raw as *mut _), SW_SHOWNOACTIVATE);
    }
}

#[cfg(target_os = "windows")]
pub fn destroy_alpha_overlay(hwnd_raw: isize) {
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
    release_alpha_overlay(hwnd_raw);
    unsafe {
        let _ = DestroyWindow(HWND(hwnd_raw as *mut _));
    }
}

#[cfg(target_os = "windows")]
mod alpha_surface {
    use std::{cell::RefCell, collections::HashMap};
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
        HGDIOBJ, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, IsWindow, ULW_ALPHA, UpdateLayeredWindow,
    };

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
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            unsafe {
                let dc = CreateCompatibleDC(None);
                anyhow::ensure!(!dc.0.is_null(), "CreateCompatibleDC failed");
                let mut bits = std::ptr::null_mut();
                let bitmap =
                    match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                        Ok(bitmap) => bitmap,
                        Err(error) => {
                            let _ = DeleteDC(dc);
                            return Err(error.into());
                        }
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
                Ok(Self {
                    dc,
                    bitmap,
                    previous,
                    bits: bits.cast(),
                    size,
                })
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

    pub fn release(hwnd: isize) {
        SURFACES.with(|surfaces| {
            surfaces.borrow_mut().remove(&hwnd);
        });
    }

    fn copy_premultiplied_bgra(pixels: &[egui::Color32], dst: &mut [u8]) {
        for (pixel, out) in pixels.iter().zip(dst.chunks_exact_mut(4)) {
            let [r, g, b, a] = pixel.to_array();
            out.copy_from_slice(&[b, g, r, a]);
        }
    }

    /// Returns false for a stale image captured before a resize or window close.
    pub fn present(hwnd_raw: isize, image: &egui::ColorImage) -> anyhow::Result<bool> {
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return Ok(false);
            }
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            if (client.right - client.left) as usize != image.size[0]
                || (client.bottom - client.top) as usize != image.size[1]
            {
                return Ok(false);
            }
        }
        let pixel_count = image.size[0]
            .checked_mul(image.size[1])
            .ok_or_else(|| anyhow::anyhow!("overlay size overflow"))?;
        anyhow::ensure!(
            pixel_count == image.pixels.len(),
            "invalid overlay pixel count"
        );
        let byte_count = pixel_count
            .checked_mul(4)
            .ok_or_else(|| anyhow::anyhow!("overlay size overflow"))?;
        SURFACES.with(|surfaces| -> anyhow::Result<bool> {
            let mut surfaces = surfaces.borrow_mut();
            if surfaces
                .get(&hwnd_raw)
                .is_none_or(|surface| surface.size != image.size)
            {
                surfaces.insert(hwnd_raw, Surface::new(image.size)?);
            }
            let surface = surfaces.get_mut(&hwnd_raw).expect("surface was inserted");
            unsafe {
                let dst = std::slice::from_raw_parts_mut(surface.bits, byte_count);
                copy_premultiplied_bgra(&image.pixels, dst);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(
                    hwnd,
                    None,
                    None,
                    Some(&SIZE {
                        cx: image.size[0] as i32,
                        cy: image.size[1] as i32,
                    }),
                    Some(surface.dc),
                    Some(&POINT { x: 0, y: 0 }),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )?;
            }
            Ok(true)
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn black_pixels_keep_their_alpha_in_the_windows_surface() {
            let pixels = [
                egui::Color32::BLACK,
                egui::Color32::from_black_alpha(128),
                egui::Color32::TRANSPARENT,
                egui::Color32::from_rgb(255, 128, 64),
            ];
            let mut bytes = [0; 16];
            copy_premultiplied_bgra(&pixels, &mut bytes);
            assert_eq!(
                bytes,
                [0, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 0, 64, 128, 255, 255]
            );
        }
    }
}

#[cfg(target_os = "windows")]
pub use alpha_surface::{present as present_alpha_overlay, release as release_alpha_overlay};

/// Applies transparency color-key and capture exclusion to a window.
pub fn apply_overlay_attributes(hwnd_raw: isize, hide_from_capture: bool) -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex_style & WS_EX_LAYERED.0 as i32) == 0 {
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_LAYERED.0 as i32);
        }

        // Live frames and legacy overlay fallbacks render transparent pixels as
        // black on opaque DX12/OpenGL swapchains. A Windows color key makes the
        // background transparent independently of swapchain alpha support.
        let style_result =
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_COLORKEY | LWA_ALPHA);
        if let Err(error) = style_result {
            tracing::debug!(?error, "Could not apply frame transparency");
            return false;
        }
        return set_window_capture_exclusion(hwnd_raw, hide_from_capture);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, hide_from_capture);
        true
    }
}

/// Restrict the native frame window to its visible border. Opaque swapchains
/// may otherwise cover the entire capture area with black.
#[cfg(target_os = "windows")]
pub fn apply_live_frame_border_region(
    hwnd_raw: isize,
    border_pixels: i32,
    previous: Option<(isize, i32, i32, i32)>,
) -> anyhow::Result<(isize, i32, i32, i32)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, HGDIOBJ, RGN_DIFF, RGN_ERROR, SetWindowRgn,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect)?;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        anyhow::ensure!(width > 0 && height > 0, "Invalid live-frame window size");
        let border = border_pixels.max(1).min(width.min(height) / 2);
        anyhow::ensure!(border > 0, "Invalid live-frame border size");
        let key = (hwnd_raw, width, height, border);
        if previous == Some(key) {
            return Ok(key);
        }
        let outer = CreateRectRgn(0, 0, width, height);
        anyhow::ensure!(!outer.0.is_null(), "Cannot create live-frame outer region");
        let inner = CreateRectRgn(border, border, width - border, height - border);
        if inner.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(outer.0));
            anyhow::bail!("Cannot create live-frame inner region");
        }
        let combined = CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
        let _ = DeleteObject(HGDIOBJ(inner.0));
        if combined == RGN_ERROR {
            let _ = DeleteObject(HGDIOBJ(outer.0));
            anyhow::bail!("Cannot combine live-frame regions");
        }
        // Windows owns the region after a successful SetWindowRgn call.
        if SetWindowRgn(hwnd, Some(outer), true) == 0 {
            let _ = DeleteObject(HGDIOBJ(outer.0));
            anyhow::bail!("Cannot apply live-frame border region");
        }
        Ok(key)
    }
}

/// Excludes the window from screen capture without making it color-keyed transparent.
pub fn set_window_capture_exclusion(hwnd_raw: isize, hide_from_capture: bool) -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let affinity = if hide_from_capture {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        return match SetWindowDisplayAffinity(hwnd, affinity) {
            Ok(()) => true,
            Err(error) => {
                tracing::debug!(
                    ?error,
                    hide_from_capture,
                    "Could not update capture visibility; will retry"
                );
                false
            }
        };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, hide_from_capture);
        true
    }
}

#[cfg(all(test, target_os = "windows"))]
mod capture_visibility_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowDisplayAffinity, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_POPUP,
    };
    use windows::core::w;

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn frame_and_alpha_display_toggle_capture_affinity() {
        unsafe {
            let frame = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KTranslator affinity test"),
                WS_POPUP,
                0,
                0,
                80,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let display = prepare_alpha_overlay(frame.0 as isize, true).unwrap();
            for hide in [true, false, true, false] {
                assert!(set_window_capture_exclusion(frame.0 as isize, hide));
                assert!(set_window_capture_exclusion(display, hide));
                let expected = if hide {
                    WDA_EXCLUDEFROMCAPTURE.0
                } else {
                    WDA_NONE.0
                };
                for hwnd in [frame, HWND(display as *mut _)] {
                    let mut actual = u32::MAX;
                    GetWindowDisplayAffinity(hwnd, &mut actual).unwrap();
                    assert_eq!(actual, expected);
                }
            }
            destroy_alpha_overlay(display);
            let _ = DestroyWindow(frame);
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn live_frame_keeps_color_key_when_capture_visibility_changes() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
        };
        unsafe {
            let frame = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KTranslator frame transparency test"),
                WS_POPUP,
                0,
                0,
                80,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            for hide in [false, true, false] {
                assert!(apply_overlay_attributes(frame.0 as isize, hide));
                let mut color = COLORREF(u32::MAX);
                let mut actual_alpha = 0;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
                GetLayeredWindowAttributes(
                    frame,
                    Some(&mut color),
                    Some(&mut actual_alpha),
                    Some(&mut flags),
                )
                .unwrap();
                assert_eq!(color, COLORREF(0));
                assert_eq!(actual_alpha, 255);
                assert!(flags.contains(LWA_COLORKEY | LWA_ALPHA));
            }
            let _ = DestroyWindow(frame);
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn dx12_live_frame_region_has_draggable_border_and_empty_center_after_resize() {
        use windows::Win32::Graphics::Gdi::{
            CreateRectRgn, DeleteObject, GetWindowRgn, HGDIOBJ, PtInRegion, RGN_ERROR,
        };
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOZORDER, SetWindowPos};
        unsafe {
            let frame = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KTranslator region test"),
                WS_POPUP,
                0,
                0,
                80,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let first = apply_live_frame_border_region(frame.0 as isize, 4, None).unwrap();
            let check = CreateRectRgn(0, 0, 1, 1);
            assert_ne!(GetWindowRgn(frame, check), RGN_ERROR);
            assert!(PtInRegion(check, 1, 25).as_bool());
            assert!(!PtInRegion(check, 40, 25).as_bool());
            SetWindowPos(frame, None, 0, 0, 120, 80, SWP_NOMOVE | SWP_NOZORDER).unwrap();
            let next = apply_live_frame_border_region(frame.0 as isize, 4, Some(first)).unwrap();
            assert_ne!(next, first);
            assert_ne!(GetWindowRgn(frame, check), RGN_ERROR);
            assert!(PtInRegion(check, 118, 40).as_bool());
            assert!(!PtInRegion(check, 60, 40).as_bool());
            let _ = DeleteObject(HGDIOBJ(check.0));
            let _ = DestroyWindow(frame);
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn alpha_overlay_has_no_background_brush_and_renderer_stays_invisible() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GCLP_HBRBACKGROUND, GetClassLongPtrW, GetLayeredWindowAttributes,
            LAYERED_WINDOW_ATTRIBUTES_FLAGS, SendMessageW, WM_ERASEBKGND,
        };
        unsafe {
            let renderer = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KTranslator renderer test"),
                WS_POPUP,
                0,
                0,
                80,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let display_raw = prepare_alpha_overlay(renderer.0 as isize, false).unwrap();
            let display = HWND(display_raw as *mut _);
            assert_eq!(GetClassLongPtrW(display, GCLP_HBRBACKGROUND), 0);
            assert_eq!(SendMessageW(display, WM_ERASEBKGND, None, None).0, 1);
            SetLayeredWindowAttributes(renderer, COLORREF(0), 255, LWA_ALPHA).unwrap();
            keep_alpha_renderer_hidden(renderer.0 as isize).unwrap();
            let mut alpha = 255;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
            GetLayeredWindowAttributes(renderer, None, Some(&mut alpha), Some(&mut flags)).unwrap();
            assert_eq!(alpha, 0);
            assert!(flags.contains(LWA_ALPHA));
            destroy_alpha_overlay(display_raw);
            let _ = DestroyWindow(renderer);
        }
    }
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
