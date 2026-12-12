//! Interactive glass for frame backends without native window transparency.
//! The layered window is separate from the swapchain and covers the frame center.
use eframe::egui;
use parking_lot::Mutex;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{CreateSolidBrush, HBRUSH},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetCursorPos,
                GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, LWA_ALPHA, RegisterClassW,
                SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
                SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW,
                WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::w,
};

#[derive(Clone, Copy)]
struct Drag {
    host: isize,
    cursor: POINT,
    origin: RECT,
    glass: POINT,
}
thread_local! { static DRAGS: RefCell<HashMap<isize, Drag>> = RefCell::new(HashMap::new()); }

unsafe fn move_drag(hwnd: HWND) {
    let drag = DRAGS.with(|drags| drags.borrow().get(&(hwnd.0 as isize)).copied());
    if let Some(drag) = drag {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_ok() {
            let dx = cursor.x - drag.cursor.x;
            let dy = cursor.y - drag.cursor.y;
            unsafe {
                let _ = SetWindowPos(
                    HWND(drag.host as *mut _),
                    None,
                    drag.origin.left + dx,
                    drag.origin.top + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    drag.glass.x + dx,
                    drag.glass.y + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}

unsafe extern "system" fn glass_wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_LBUTTONDOWN => {
                let host = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                let mut origin = RECT::default();
                let mut glass = RECT::default();
                if host != 0
                    && GetWindowRect(HWND(host as *mut _), &mut origin).is_ok()
                    && GetWindowRect(hwnd, &mut glass).is_ok()
                {
                    // Use the event's original coordinates: GetCursorPos may
                    // already have advanced by the time a fast drag is processed.
                    let cursor = POINT {
                        x: glass.left + (lparam.0 as u16 as i16 as i32),
                        y: glass.top + ((lparam.0 >> 16) as u16 as i16 as i32),
                    };
                    DRAGS.with(|drags| {
                        drags.borrow_mut().insert(
                            hwnd.0 as isize,
                            Drag {
                                host,
                                cursor,
                                origin,
                                glass: POINT {
                                    x: glass.left,
                                    y: glass.top,
                                },
                            },
                        );
                    });
                    SetCapture(hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                move_drag(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                move_drag(hwnd);
                DRAGS.with(|drags| {
                    drags.borrow_mut().remove(&(hwnd.0 as isize));
                });
                let _ = ReleaseCapture();
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                DRAGS.with(|drags| {
                    drags.borrow_mut().remove(&(hwnd.0 as isize));
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

struct GlassWindow {
    hwnd: isize,
    host: isize,
    bounds: Option<(i32, i32, i32, i32)>,
    alpha: Option<u8>,
    hide: Option<bool>,
    shown: bool,
}
impl Drop for GlassWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(HWND(self.hwnd as *mut _));
        }
    }
}
type Registry = Arc<Mutex<HashMap<egui::ViewportId, GlassWindow>>>;

fn registry(ctx: &egui::Context) -> Registry {
    let id = egui::Id::new("native_frame_glass_registry");
    ctx.data_mut(|data| {
        data.get_temp::<Registry>(id).unwrap_or_else(|| {
            let registry = Arc::new(Mutex::new(HashMap::new()));
            data.insert_temp(id, registry.clone());
            registry
        })
    })
}

fn create(host: isize) -> anyhow::Result<GlassWindow> {
    static CLASS: OnceLock<bool> = OnceLock::new();
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let registered = CLASS.get_or_init(|| {
            let brush: HBRUSH = CreateSolidBrush(COLORREF(0x00191919));
            !brush.0.is_null()
                && RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: w!("KTranslatorNativeFrameGlass"),
                    lpfnWndProc: Some(glass_wndproc),
                    hbrBackground: brush,
                    ..Default::default()
                }) != 0
        });
        anyhow::ensure!(*registered, "Cannot register native frame glass window");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("KTranslatorNativeFrameGlass"),
            w!("KTranslator Frame Glass"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, host);
        if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA) {
            let _ = DestroyWindow(hwnd);
            return Err(error.into());
        }
        Ok(GlassWindow {
            hwnd: hwnd.0 as isize,
            host,
            bounds: None,
            alpha: Some(1),
            hide: None,
            shown: false,
        })
    }
}

/// Called on the UI thread; the 1/255 idle alpha preserves body hit-testing.
pub fn sync(
    ctx: &egui::Context,
    viewport: egui::ViewportId,
    host: isize,
    border: i32,
    hide: bool,
    hovered: bool,
) -> anyhow::Result<()> {
    let registry = registry(ctx);
    let mut entries = registry.lock();
    if entries
        .get(&viewport)
        .is_none_or(|entry| entry.host != host)
    {
        entries.insert(viewport, create(host)?);
    }
    let entry = entries.get_mut(&viewport).expect("glass exists");
    let hwnd = HWND(entry.hwnd as *mut _);
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(HWND(host as *mut _), &mut rect)?;
        let width = (rect.right - rect.left - border * 2).max(1);
        let height = (rect.bottom - rect.top - border * 2).max(1);
        let bounds = (rect.left + border, rect.top + border, width, height);
        if entry.bounds != Some(bounds) {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.0,
                bounds.1,
                bounds.2,
                bounds.3,
                SWP_NOACTIVATE,
            )?;
            entry.bounds = Some(bounds);
        }
        let alpha = if hovered { 120 } else { 1 };
        if entry.alpha != Some(alpha) {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA)?;
            entry.alpha = Some(alpha);
        }
        if entry.hide != Some(hide)
            && crate::infrastructure::win32::set_window_capture_exclusion(entry.hwnd, hide)
        {
            entry.hide = Some(hide);
        }
        if !entry.shown {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            entry.shown = true;
        }
    }
    Ok(())
}

pub fn retain(ctx: &egui::Context, active: &HashSet<egui::ViewportId>) {
    registry(ctx)
        .lock()
        .retain(|viewport, _| active.contains(viewport));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn glass_tracks_frame_opacity_resize_and_removal() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, IsWindow, LAYERED_WINDOW_ATTRIBUTES_FLAGS, SWP_NOMOVE,
            WS_EX_LAYERED,
        };
        unsafe {
            let host = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KTranslator glass test"),
                WS_POPUP,
                -10000,
                -10000,
                100,
                80,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let ctx = egui::Context::default();
            let viewport = egui::ViewportId::from_hash_of("test_native_frame_glass");
            sync(&ctx, viewport, host.0 as isize, 8, false, false).unwrap();
            let glass = HWND(registry(&ctx).lock()[&viewport].hwnd as *mut _);
            let mut alpha = 0;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
            GetLayeredWindowAttributes(glass, None, Some(&mut alpha), Some(&mut flags)).unwrap();
            assert_eq!(alpha, 1);
            assert!(flags.contains(LWA_ALPHA));
            sync(&ctx, viewport, host.0 as isize, 8, false, true).unwrap();
            GetLayeredWindowAttributes(glass, None, Some(&mut alpha), Some(&mut flags)).unwrap();
            assert_eq!(alpha, 120);
            SetWindowPos(
                host,
                None,
                0,
                0,
                120,
                100,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            sync(&ctx, viewport, host.0 as isize, 8, false, false).unwrap();
            let mut bounds = RECT::default();
            GetWindowRect(glass, &mut bounds).unwrap();
            assert_eq!(
                (bounds.right - bounds.left, bounds.bottom - bounds.top),
                (104, 84)
            );
            retain(&ctx, &HashSet::new());
            assert!(!IsWindow(Some(glass)).as_bool());
            let _ = DestroyWindow(host);
        }
    }
}
