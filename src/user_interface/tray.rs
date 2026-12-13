//! Windows notification-area integration. The tray is optional: if Windows
//! cannot create the icon, the main window keeps its normal minimize behavior.
use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CALLBACK: u32 = WM_APP + 17;
const OPEN: u8 = 1;
const EXIT: u8 = 2;

struct State {
    ctx: egui::Context,
    action: AtomicU8,
    thai: AtomicBool,
    available: AtomicBool,
    taskbar_created: u32,
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        ..Default::default()
    };
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0));
        data.hIcon = LoadIconW(instance, PCWSTR(1usize as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
    }
    for (dst, ch) in data.szTip.iter_mut().zip("KTranslator".encode_utf16()) {
        *dst = ch;
    }
    data
}

unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if let Some(state) = ptr.as_ref() {
            if state.taskbar_created != 0 && message == state.taskbar_created {
                state.available.store(
                    Shell_NotifyIconW(NIM_ADD, &notify_data(hwnd)).as_bool(),
                    Ordering::Relaxed,
                );
                state.ctx.request_repaint_of(egui::ViewportId::ROOT);
                return LRESULT(0);
            }
            if message == CALLBACK {
                let event = lparam.0 as u32;
                let action = match event {
                    WM_LBUTTONUP => OPEN,
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let Ok(menu) = CreatePopupMenu() else {
                            return LRESULT(0);
                        };
                        let thai = state.thai.load(Ordering::Relaxed);
                        let open = if thai {
                            "เปิด KTranslator\0"
                        } else {
                            "Open KTranslator\0"
                        };
                        let exit = if thai {
                            "ออกจากโปรแกรม\0"
                        } else {
                            "Exit\0"
                        };
                        let open: Vec<u16> = open.encode_utf16().collect();
                        let exit: Vec<u16> = exit.encode_utf16().collect();
                        let _ = AppendMenuW(menu, MF_STRING, OPEN as usize, PCWSTR(open.as_ptr()));
                        let _ = AppendMenuW(menu, MF_STRING, EXIT as usize, PCWSTR(exit.as_ptr()));
                        let mut point = POINT::default();
                        let _ = GetCursorPos(&mut point);
                        let _ = SetForegroundWindow(hwnd);
                        let selected = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON,
                            point.x,
                            point.y,
                            None,
                            hwnd,
                            None,
                        )
                        .0 as u8;
                        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                        let _ = DestroyMenu(menu);
                        selected
                    }
                    _ => 0,
                };
                if action != 0 {
                    state.action.store(action, Ordering::Relaxed);
                    state.ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                return LRESULT(0);
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

pub struct Tray {
    hwnd: HWND,
    root: HWND,
    state: Box<State>,
    hidden: bool,
    restoring: bool,
    original_taskbar_style: isize,
}

impl Tray {
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> anyhow::Result<Self> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            anyhow::bail!("A Windows root window is required for the system tray");
        };
        let root = HWND(handle.hwnd.get() as *mut _);
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            static CLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            anyhow::ensure!(
                *CLASS.get_or_init(|| RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: w!("KTranslatorTrayWindow"),
                    lpfnWndProc: Some(tray_proc),
                    ..Default::default()
                }) != 0),
                "Could not register system tray window"
            );
            let mut state = Box::new(State {
                ctx: cc.egui_ctx.clone(),
                action: AtomicU8::new(0),
                thai: AtomicBool::new(false),
                available: AtomicBool::new(false),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("KTranslatorTrayWindow"),
                w!("KTranslator Tray"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut State) as isize);
            if !Shell_NotifyIconW(NIM_ADD, &notify_data(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
                anyhow::bail!("Could not add system tray icon");
            }
            state.available.store(true, Ordering::Relaxed);
            let original_taskbar_style = GetWindowLongPtrW(root, GWL_EXSTYLE)
                & (WS_EX_TOOLWINDOW.0 | WS_EX_APPWINDOW.0) as isize;
            Ok(Self {
                hwnd,
                root,
                state,
                hidden: false,
                restoring: false,
                original_taskbar_style,
            })
        }
    }

    /// Changing only the taskbar style keeps the root window minimized and
    /// renderable. Hiding it entirely stops eframe's background update loop.
    fn set_taskbar_hidden(&self, hidden: bool) -> anyhow::Result<()> {
        unsafe {
            let old = GetWindowLongPtrW(self.root, GWL_EXSTYLE);
            let new = taskbar_style(old, self.original_taskbar_style, hidden);
            let _ = ShowWindow(self.root, SW_HIDE);
            windows::Win32::Foundation::SetLastError(windows::Win32::Foundation::ERROR_SUCCESS);
            let previous = SetWindowLongPtrW(self.root, GWL_EXSTYLE, new);
            let error = windows::Win32::Foundation::GetLastError();
            if previous == 0 && error != windows::Win32::Foundation::ERROR_SUCCESS {
                let _ = ShowWindow(self.root, SW_SHOWMINNOACTIVE);
                anyhow::bail!("Could not change taskbar window style: {error:?}");
            }
            let result = SetWindowPos(
                self.root,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let _ = ShowWindow(self.root, SW_SHOWMINNOACTIVE);
            result?;
            Ok(())
        }
    }

    pub fn update(&mut self, ctx: &egui::Context, thai: bool) {
        self.state.thai.store(thai, Ordering::Relaxed);
        let action = self.state.action.swap(0, Ordering::Relaxed);
        if action == EXIT {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if action == OPEN || (self.hidden && !self.state.available.load(Ordering::Relaxed)) {
            if self.hidden {
                if let Err(error) = self.set_taskbar_hidden(false) {
                    tracing::warn!(?error, "Could not restore the taskbar button");
                }
            }
            self.hidden = false;
            self.restoring = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let minimized = ctx.input(|i| i.viewport().minimized);
        if self.restoring && minimized == Some(false) {
            self.restoring = false;
        }
        if !self.hidden
            && !self.restoring
            && minimized == Some(true)
            && self.state.available.load(Ordering::Relaxed)
        {
            match self.set_taskbar_hidden(true) {
                Ok(()) => self.hidden = true,
                Err(error) => {
                    tracing::warn!(?error, "Could not hide the taskbar button");
                    let _ = self.set_taskbar_hidden(false);
                    self.state.available.store(false, Ordering::Relaxed);
                }
            }
        }
    }
}

fn taskbar_style(old: isize, original: isize, hidden: bool) -> isize {
    let mask = (WS_EX_TOOLWINDOW.0 | WS_EX_APPWINDOW.0) as isize;
    (old & !mask)
        | if hidden {
            WS_EX_TOOLWINDOW.0 as isize
        } else {
            original & mask
        }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(self.hwnd));
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_contains_the_tray_icon_resource() {
        unsafe {
            let module = GetModuleHandleW(None).expect("Cannot find the running module");
            LoadIconW(Some(HINSTANCE(module.0)), PCWSTR(1usize as *const u16))
                .expect("Application icon resource 1 is missing");
        }
    }

    #[test]
    fn tray_style_restores_taskbar_flags_without_changing_other_flags() {
        let original = (WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0) as isize;
        let hidden = taskbar_style(original, original, true);
        assert_eq!(
            hidden & WS_EX_TOOLWINDOW.0 as isize,
            WS_EX_TOOLWINDOW.0 as isize
        );
        assert_eq!(hidden & WS_EX_APPWINDOW.0 as isize, 0);
        assert_ne!(hidden & WS_EX_TOPMOST.0 as isize, 0);
        assert_eq!(taskbar_style(hidden, original, false), original);
    }
}
