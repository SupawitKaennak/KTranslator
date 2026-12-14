//! Select a region on the live desktop without capturing or freezing it.

use crate::core::types::{MIN_REGION_HEIGHT_PX, MIN_REGION_WIDTH_PX, Rect};
use parking_lot::Mutex;
use screenshots::Screen;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicIsize, Ordering},
};

pub enum RegionOutcome {
    Cancelled,
    Done { slot: usize, rect: Rect },
    Error(String),
}

#[derive(Clone, Copy)]
struct DisplayBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

fn selected_rect(bounds: DisplayBounds, start: (i32, i32), end: (i32, i32)) -> Option<Rect> {
    let clamp = |(x, y): (i32, i32)| {
        (
            x.clamp(0, bounds.width as i32),
            y.clamp(0, bounds.height as i32),
        )
    };
    let (ax, ay) = clamp(start);
    let (bx, by) = clamp(end);
    let width = (ax - bx).unsigned_abs() as f32;
    let height = (ay - by).unsigned_abs() as f32;
    if width < MIN_REGION_WIDTH_PX || height < MIN_REGION_HEIGHT_PX {
        return None;
    }
    Some(Rect {
        x: (bounds.x + ax.min(bx)) as f32,
        y: (bounds.y + ay.min(by)) as f32,
        w: width,
        h: height,
    })
}

/// Owns the temporary native picker. Dropping it closes an active picker.
pub struct RegionPicker {
    hwnd: Arc<AtomicIsize>,
    cancelled: Arc<AtomicBool>,
}

impl RegionPicker {
    pub fn start(
        slot: usize,
        display_id: u32,
        ctx: egui::Context,
        outcome: Arc<Mutex<Option<RegionOutcome>>>,
    ) -> anyhow::Result<Self> {
        let screens = Screen::all()?;
        let screen = screens
            .iter()
            .find(|s| s.display_info.id == display_id)
            .or_else(|| {
                if display_id == 0 {
                    screens.iter().find(|s| s.display_info.is_primary)
                } else {
                    None
                }
            })
            .ok_or_else(|| anyhow::anyhow!("Selected display is no longer available"))?;
        let info = screen.display_info;
        let bounds = DisplayBounds {
            x: info.x,
            y: info.y,
            width: info.width,
            height: info.height,
        };
        anyhow::ensure!(
            bounds.width > 0
                && bounds.height > 0
                && bounds.width <= i32::MAX as u32
                && bounds.height <= i32::MAX as u32,
            "Invalid display size"
        );
        let hwnd = Arc::new(AtomicIsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_hwnd = hwnd.clone();
        let worker_cancelled = cancelled.clone();
        std::thread::Builder::new()
            .name("region-picker".into())
            .spawn(move || {
                if let Err(error) = native::run(
                    slot,
                    bounds,
                    &worker_hwnd,
                    &worker_cancelled,
                    &ctx,
                    &outcome,
                ) {
                    if !worker_cancelled.load(Ordering::Acquire) {
                        *outcome.lock() = Some(RegionOutcome::Error(format!("{error:#}")));
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                }
            })?;
        Ok(Self { hwnd, cancelled })
    }
}

impl Drop for RegionPicker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        native::close(self.hwnd.swap(0, Ordering::AcqRel));
    }
}

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HGDIOBJ, InvalidateRect,
        PAINTSTRUCT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    struct WindowData {
        slot: usize,
        bounds: DisplayBounds,
        start: Option<(i32, i32)>,
        current: Option<(i32, i32)>,
        ctx: egui::Context,
        outcome: Arc<Mutex<Option<RegionOutcome>>>,
        cancelled: Arc<AtomicBool>,
        shared_hwnd: Arc<AtomicIsize>,
        finished: bool,
    }

    impl WindowData {
        fn finish(&mut self, result: RegionOutcome) {
            if !self.finished {
                self.finished = true;
                let mut outcome = self.outcome.lock();
                if !self.cancelled.load(Ordering::Acquire) {
                    *outcome = Some(result);
                    drop(outcome);
                    self.ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }
        }
    }

    fn point(lparam: LPARAM) -> (i32, i32) {
        (
            lparam.0 as u16 as i16 as i32,
            ((lparam.0 >> 16) as u16 as i16) as i32,
        )
    }

    unsafe fn invalidate_border(hwnd: HWND, a: (i32, i32), b: (i32, i32), bounds: DisplayBounds) {
        unsafe {
            let left = a.0.min(b.0).clamp(0, bounds.width as i32);
            let right = a.0.max(b.0).clamp(0, bounds.width as i32);
            let top = a.1.min(b.1).clamp(0, bounds.height as i32);
            let bottom = a.1.max(b.1).clamp(0, bounds.height as i32);
            for edge in [
                RECT {
                    left: left - 4,
                    top: top - 4,
                    right: right + 4,
                    bottom: top + 4,
                },
                RECT {
                    left: left - 4,
                    top: bottom - 4,
                    right: right + 4,
                    bottom: bottom + 4,
                },
                RECT {
                    left: left - 4,
                    top: top - 4,
                    right: left + 4,
                    bottom: bottom + 4,
                },
                RECT {
                    left: right - 4,
                    top: top - 4,
                    right: right + 4,
                    bottom: bottom + 4,
                },
            ] {
                let _ = InvalidateRect(Some(hwnd), Some(&edge), false);
            }
        }
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            if msg == WM_NCCREATE {
                let create = &*(lparam.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            }
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowData;
            if ptr.is_null() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            match msg {
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let data = &*ptr;
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    let background = CreateSolidBrush(COLORREF(0));
                    FillRect(dc, &paint.rcPaint, background);
                    let _ = DeleteObject(HGDIOBJ(background.0));
                    if let (Some(a), Some(b)) = (data.start, data.current) {
                        let left = a.0.min(b.0).clamp(0, data.bounds.width as i32);
                        let right = a.0.max(b.0).clamp(0, data.bounds.width as i32);
                        let top = a.1.min(b.1).clamp(0, data.bounds.height as i32);
                        let bottom = a.1.max(b.1).clamp(0, data.bounds.height as i32);
                        let brush = CreateSolidBrush(COLORREF(0x0080ff00));
                        for edge in [
                            RECT {
                                left,
                                top,
                                right,
                                bottom: top + 3,
                            },
                            RECT {
                                left,
                                top: bottom - 3,
                                right,
                                bottom,
                            },
                            RECT {
                                left,
                                top,
                                right: left + 3,
                                bottom,
                            },
                            RECT {
                                left: right - 3,
                                top,
                                right,
                                bottom,
                            },
                        ] {
                            FillRect(dc, &edge, brush);
                        }
                        let _ = DeleteObject(HGDIOBJ(brush.0));
                    }
                    let _ = EndPaint(hwnd, &paint);
                    LRESULT(0)
                }
                WM_LBUTTONDOWN => {
                    {
                        let data = &mut *ptr;
                        data.start = Some(point(lparam));
                        data.current = data.start;
                    }
                    let _ = SetCapture(hwnd);
                    LRESULT(0)
                }
                WM_MOUSEMOVE => {
                    let update = {
                        let data = &mut *ptr;
                        if let Some(start) = data.start {
                            let old = data.current.unwrap_or(start);
                            let new = point(lparam);
                            data.current = Some(new);
                            Some((start, old, new, data.bounds))
                        } else {
                            None
                        }
                    };
                    if let Some((start, old, new, bounds)) = update {
                        invalidate_border(hwnd, start, old, bounds);
                        invalidate_border(hwnd, start, new, bounds);
                    }
                    LRESULT(0)
                }
                WM_LBUTTONUP => {
                    let completed = {
                        let data = &mut *ptr;
                        let start = data.start.take();
                        data.current = None;
                        start.and_then(|start| selected_rect(data.bounds, start, point(lparam)))
                    };
                    let _ = ReleaseCapture();
                    if let Some(rect) = completed {
                        {
                            let data = &mut *ptr;
                            data.finish(RegionOutcome::Done {
                                slot: data.slot,
                                rect,
                            });
                        }
                        let _ = DestroyWindow(hwnd);
                    } else {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    LRESULT(0)
                }
                WM_KEYDOWN if wparam.0 == 0x1b => {
                    {
                        let data = &mut *ptr;
                        data.finish(RegionOutcome::Cancelled);
                    }
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_CLOSE => {
                    {
                        let data = &mut *ptr;
                        data.finish(RegionOutcome::Cancelled);
                    }
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    (&*ptr).shared_hwnd.store(0, Ordering::Release);
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    pub fn run(
        slot: usize,
        bounds: DisplayBounds,
        shared_hwnd: &Arc<AtomicIsize>,
        cancelled: &Arc<AtomicBool>,
        ctx: &egui::Context,
        outcome: &Arc<Mutex<Option<RegionOutcome>>>,
    ) -> anyhow::Result<()> {
        static REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let instance = unsafe { HINSTANCE(GetModuleHandleW(None)?.0) };
        let registered = REGISTERED.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: w!("KTranslatorLiveRegionPicker"),
                lpfnWndProc: Some(wndproc),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                ..Default::default()
            }) != 0
        });
        anyhow::ensure!(*registered, "Could not register region picker window");
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut data = Box::new(WindowData {
            slot,
            bounds,
            start: None,
            current: None,
            ctx: ctx.clone(),
            outcome: outcome.clone(),
            cancelled: cancelled.clone(),
            shared_hwnd: shared_hwnd.clone(),
            finished: false,
        });
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("KTranslatorLiveRegionPicker"),
                w!("KTranslator Select Area"),
                WS_POPUP,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                None,
                None,
                Some(instance),
                Some((&mut *data as *mut WindowData).cast()),
            )?;
            if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), 96, LWA_ALPHA) {
                let _ = DestroyWindow(hwnd);
                return Err(error.into());
            }
            shared_hwnd.store(hwnd.0 as isize, Ordering::Release);
            if cancelled.load(Ordering::Acquire) {
                let _ = DestroyWindow(hwnd);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(Some(hwnd));
            }
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            shared_hwnd.store(0, Ordering::Release);
        }
        Ok(())
    }

    pub fn close(raw: isize) {
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod native {
    use super::*;
    pub fn run(
        _: usize,
        _: DisplayBounds,
        _: &Arc<AtomicIsize>,
        _: &Arc<AtomicBool>,
        _: &egui::Context,
        _: &Arc<Mutex<Option<RegionOutcome>>>,
    ) -> anyhow::Result<()> {
        anyhow::bail!("Live area selection is currently available on Windows")
    }
    pub fn close(_: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_uses_physical_coordinates_on_negative_origin_monitor() {
        let bounds = DisplayBounds {
            x: -1920,
            y: -100,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            selected_rect(bounds, (200, 160), (400, 280)),
            Some(Rect {
                x: -1720.0,
                y: 60.0,
                w: 200.0,
                h: 120.0
            })
        );
        assert_eq!(
            selected_rect(bounds, (400, 280), (200, 160)),
            Some(Rect {
                x: -1720.0,
                y: 60.0,
                w: 200.0,
                h: 120.0
            })
        );
    }

    #[test]
    fn selection_clamps_to_monitor_and_respects_minimum() {
        let bounds = DisplayBounds {
            x: 100,
            y: 200,
            width: 800,
            height: 600,
        };
        assert_eq!(
            selected_rect(bounds, (-10, -20), (32, 24)),
            Some(Rect {
                x: 100.0,
                y: 200.0,
                w: 32.0,
                h: 24.0
            })
        );
        assert!(selected_rect(bounds, (0, 0), (31, 24)).is_none());
        assert!(selected_rect(bounds, (0, 0), (32, 23)).is_none());
        assert_eq!(
            selected_rect(bounds, (750, 550), (900, 700)),
            Some(Rect {
                x: 850.0,
                y: 750.0,
                w: 50.0,
                h: 50.0
            })
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_picker_accepts_a_drag_and_uses_translucent_layering() {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
            LWA_ALPHA, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        };
        let outcome = Arc::new(Mutex::new(None));
        let picker = RegionPicker::start(0, 0, egui::Context::default(), outcome.clone()).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let raw = loop {
            let raw = picker.hwnd.load(Ordering::Acquire);
            if raw != 0 && unsafe { IsWindowVisible(HWND(raw as *mut _)).as_bool() } {
                break raw;
            }
            assert!(std::time::Instant::now() < until, "picker did not appear");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        unsafe {
            let hwnd = HWND(raw as *mut _);
            let mut alpha = 255;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
            GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).unwrap();
            assert_eq!(alpha, 96);
            assert!(flags.contains(LWA_ALPHA));
            let pos = |x: i32, y: i32| LPARAM(((y << 16) | x) as isize);
            // A selection below the minimum must leave the picker open.
            SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos(30, 40)));
            SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(pos(40, 45)));
            assert!(outcome.lock().is_none());
            assert!(IsWindowVisible(hwnd).as_bool());
            SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos(30, 40)));
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), Some(pos(180, 140)));
            SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(pos(180, 140)));
        }
        match outcome.lock().take() {
            Some(RegionOutcome::Done { slot, rect }) => {
                assert_eq!(slot, 0);
                assert_eq!((rect.w, rect.h), (150.0, 100.0));
            }
            _ => panic!("native drag did not produce a selection"),
        };
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_picker_escape_cancels() {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SendMessageW, WM_KEYDOWN};
        let outcome = Arc::new(Mutex::new(None));
        let picker = RegionPicker::start(0, 0, egui::Context::default(), outcome.clone()).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let raw = loop {
            let raw = picker.hwnd.load(Ordering::Acquire);
            if raw != 0 && unsafe { IsWindowVisible(HWND(raw as *mut _)).as_bool() } {
                break raw;
            }
            assert!(std::time::Instant::now() < until, "picker did not appear");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        unsafe {
            SendMessageW(
                HWND(raw as *mut _),
                WM_KEYDOWN,
                Some(WPARAM(0x1b)),
                Some(LPARAM(0)),
            );
        }
        assert!(matches!(
            outcome.lock().take(),
            Some(RegionOutcome::Cancelled)
        ));
    }
}
