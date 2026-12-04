use crate::core::ports::FrameSource;
use crate::infrastructure::settings::CaptureMethod;
use std::sync::Arc;

use super::screenshots_crate_adapter::ScreenshotsCapture;

pub struct CaptureAdapterFactory;

impl CaptureAdapterFactory {
    pub fn create(method: CaptureMethod) -> Arc<dyn FrameSource> {
        match method {
            CaptureMethod::Gdi => {
                tracing::info!("Initializing GDI (BitBlt) screen capture adapter");
                Arc::new(ScreenshotsCapture::new())
            }
            CaptureMethod::Wgc => {
                tracing::info!(
                    "Initializing WGC (Windows.Graphics.Capture) screen capture adapter"
                );
                #[cfg(target_os = "windows")]
                {
                    Arc::new(super::wgc_capture_adapter::WgcCapture::new())
                }
                #[cfg(not(target_os = "windows"))]
                {
                    Arc::new(ScreenshotsCapture::new())
                }
            }
            CaptureMethod::Dxgi => {
                tracing::info!("Initializing DXGI Desktop Duplication capture adapter");
                #[cfg(target_os = "windows")]
                {
                    Arc::new(super::dxgi_capture_adapter::DxgiCapture::new())
                }
                #[cfg(not(target_os = "windows"))]
                {
                    Arc::new(ScreenshotsCapture::new())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capture_factory_gdi() {
        let adapter = CaptureAdapterFactory::create(CaptureMethod::Gdi);
        assert!(Arc::strong_count(&adapter) >= 1);
    }

    #[test]
    fn test_capture_factory_wgc() {
        let adapter = CaptureAdapterFactory::create(CaptureMethod::Wgc);
        assert!(Arc::strong_count(&adapter) >= 1);
    }

    #[test]
    fn test_capture_factory_dxgi() {
        let adapter = CaptureAdapterFactory::create(CaptureMethod::Dxgi);
        assert!(Arc::strong_count(&adapter) >= 1);
    }

    /// Uses a small window painted by the test itself; no desktop content is
    /// saved or sent anywhere. Run manually on an interactive Windows desktop.
    #[cfg(target_os = "windows")]
    fn exercise_native_capture(method: CaptureMethod) {
        let screens = screenshots::Screen::all().unwrap();
        assert!(!screens.is_empty());
        eprintln!("{method:?}: testing {} display(s)", screens.len());
        for screen in screens {
            exercise_native_capture_on_screen(method, screen);
        }
    }

    #[cfg(target_os = "windows")]
    fn exercise_native_capture_on_screen(method: CaptureMethod, screen: screenshots::Screen) {
        use std::time::{Duration, Instant};
        use windows::{
            core::w,
            Win32::{
                Foundation::{COLORREF, HWND, RECT},
                Graphics::Gdi::{
                    CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC, UpdateWindow,
                    HGDIOBJ,
                },
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, SetLayeredWindowAttributes, LWA_ALPHA,
                    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
                    WS_VISIBLE,
                },
            },
        };
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let info = screen.display_info;
        let (x, y) = (info.x + 80, info.y + 80);
        let window = TestWindow(unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("KTranslator native capture test"),
                WS_POPUP | WS_VISIBLE,
                x,
                y,
                64,
                64,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        });
        unsafe {
            let _ = UpdateWindow(window.0);
        }
        let paint = |hwnd: HWND, rgb: [u8; 3]| unsafe {
            let brush = CreateSolidBrush(COLORREF(
                u32::from(rgb[0]) | (u32::from(rgb[1]) << 8) | (u32::from(rgb[2]) << 16),
            ));
            let dc = GetDC(Some(hwnd));
            assert!(!dc.0.is_null());
            assert_ne!(
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: 64,
                        bottom: 64
                    },
                    brush
                ),
                0
            );
            let _ = ReleaseDC(Some(hwnd), dc);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        };
        let rect = crate::core::types::Rect {
            x: (x + 8) as f32,
            y: (y + 8) as f32,
            w: 24.0,
            h: 24.0,
        };
        let capture = CaptureAdapterFactory::create(method);
        for expected in [[230, 30, 70], [25, 110, 220]] {
            paint(window.0, expected);
            std::thread::sleep(Duration::from_millis(150));
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                let frame = capture
                    .capture_rect(rect, info.id)
                    .unwrap_or_else(|error| panic!("{method:?}: {error:#}"));
                assert_eq!((frame.width, frame.height), (24, 24));
                let pixel = &frame.data[(12 * 24 + 12) * 4..][..4];
                if pixel == [expected[0], expected[1], expected[2], 255] {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "{method:?}: expected {expected:?}, got {pixel:?}"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // A second region must work even when the desktop has not changed.
        let nearby = crate::core::types::Rect {
            x: rect.x + 4.0,
            y: rect.y + 4.0,
            ..rect
        };
        let frame = capture.capture_rect(nearby, info.id).unwrap();
        assert_eq!(&frame.data[(12 * 24 + 12) * 4..][..4], &[25, 110, 220, 255]);
        if method != CaptureMethod::Gdi {
            let overlay = TestWindow(unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    w!("KTranslator capture exclusion test"),
                    WS_POPUP | WS_VISIBLE,
                    x,
                    y,
                    64,
                    64,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            });
            unsafe {
                SetLayeredWindowAttributes(overlay.0, COLORREF(0), 255, LWA_ALPHA).unwrap();
                let _ = UpdateWindow(overlay.0);
            }
            paint(overlay.0, [230, 30, 70]);
            for (hide, expected) in [(false, [230, 30, 70]), (true, [25, 110, 220])] {
                assert!(crate::infrastructure::win32::set_window_capture_exclusion(
                    overlay.0 .0 as isize,
                    hide
                ));
                let deadline = Instant::now() + Duration::from_secs(4);
                loop {
                    let frame = capture.capture_rect(rect, info.id).unwrap();
                    let pixel = &frame.data[(12 * 24 + 12) * 4..][..4];
                    if pixel == [expected[0], expected[1], expected[2], 255] {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{method:?}: hide={hide}, expected {expected:?}, got {pixel:?}"
                    );
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        capture.set_active(false);
        if method != CaptureMethod::Gdi {
            assert!(capture.capture_rect(rect, info.id).is_err());
            capture.set_active(true);
            let deadline = Instant::now() + Duration::from_secs(4);
            loop {
                let resumed = capture
                    .capture_rect(rect, info.id)
                    .unwrap_or_else(|error| panic!("{method:?} resume: {error:#}"));
                let pixel = &resumed.data[(12 * 24 + 12) * 4..][..4];
                if pixel == [25, 110, 220, 255] {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "{method:?} resume: expected [25, 110, 220], got {pixel:?}"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
            capture.set_active(false);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_gdi_captures_a_known_window() {
        exercise_native_capture(CaptureMethod::Gdi);
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires an interactive Windows desktop with DXGI support"]
    fn native_dxgi_captures_a_known_window() {
        exercise_native_capture(CaptureMethod::Dxgi);
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires an interactive Windows desktop with WGC support"]
    fn native_wgc_captures_a_known_window() {
        exercise_native_capture(CaptureMethod::Wgc);
    }
}
