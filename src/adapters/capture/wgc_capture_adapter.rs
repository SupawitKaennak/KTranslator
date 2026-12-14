//! Windows Graphics Capture. Frames remain on the GPU until a region is read.
use super::windows_capture_common::{Display, DisplayCache, GpuFrame, Rotation, validate_crop};
use crate::core::{
    ports::{FrameRgba, FrameSource},
    types::Rect,
};
use anyhow::{Context, bail};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use windows_capture::{
    capture::{
        CaptureControl, Context as CaptureContext, GraphicsCaptureApiError,
        GraphicsCaptureApiHandler,
    },
    frame::Frame,
    graphics_capture_api::{Error as GraphicsError, InternalCaptureControl},
    monitor::Monitor,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
};

#[derive(Default)]
struct FrameState {
    latest: Option<GpuFrame>,
    error: Option<String>,
    closed: bool,
}
#[derive(Default)]
struct Shared {
    state: Mutex<FrameState>,
    ready: Condvar,
}

struct WgcHandler {
    shared: Arc<Shared>,
}
impl GraphicsCaptureApiHandler for WgcHandler {
    type Flags = Arc<Shared>;
    type Error = anyhow::Error;

    fn new(ctx: CaptureContext<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { shared: ctx.flags })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let mut state = self.shared.state.lock();
        let result = if let Some(latest) = &mut state.latest {
            latest.update(frame.as_raw_texture())
        } else {
            GpuFrame::new(
                frame.device().clone(),
                frame.device_context().clone(),
                frame.as_raw_texture(),
            )
            .map(|cache| {
                state.latest = Some(cache);
            })
        };
        if let Err(error) = &result {
            state.error = Some(format!("{error:#}"));
        }
        self.shared.ready.notify_all();
        result
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.shared.state.lock().closed = true;
        self.shared.ready.notify_all();
        Ok(())
    }
}

struct WgcSession {
    shared: Arc<Shared>,
    control: Option<CaptureControl<WgcHandler, anyhow::Error>>,
}
impl WgcSession {
    fn new(display: Display) -> anyhow::Result<Self> {
        let shared = Arc::new(Shared::default());
        let monitor = Monitor::from_raw_hmonitor(display.monitor as *mut std::ffi::c_void);
        let settings = |cursor| {
            Settings::new(
                monitor,
                cursor,
                DrawBorderSettings::Default,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Bgra8,
                shared.clone(),
            )
        };
        let control =
            match WgcHandler::start_free_threaded(settings(CursorCaptureSettings::WithoutCursor)) {
                Ok(control) => control,
                Err(GraphicsCaptureApiError::GraphicsCaptureApiError(
                    GraphicsError::CursorConfigUnsupported,
                )) => {
                    tracing::info!("WGC cursor control is unavailable; using the Windows default");
                    WgcHandler::start_free_threaded(settings(CursorCaptureSettings::Default))
                        .context("Could not start Windows Graphics Capture")?
                }
                Err(error) => {
                    return Err(error).context("Could not start Windows Graphics Capture");
                }
            };
        let display_id = display.id;
        tracing::info!(display_id, "Windows Graphics Capture session started");
        Ok(Self {
            shared,
            control: Some(control),
        })
    }

    fn capture(&self, crop: super::windows_capture_common::Crop) -> anyhow::Result<FrameRgba> {
        let mut state = self.shared.state.lock();
        let deadline = Instant::now() + Duration::from_secs(3);
        while state.latest.is_none() && state.error.is_none() && !state.closed {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("Windows Graphics Capture did not provide a frame");
            }
            self.shared.ready.wait_for(&mut state, remaining);
        }
        if let Some(error) = &state.error {
            bail!("Windows Graphics Capture failed: {error}");
        }
        if state.closed {
            bail!("Windows Graphics Capture display was closed");
        }
        // WGC monitor frames are already oriented to the display.
        state
            .latest
            .as_mut()
            .context("Windows Graphics Capture did not provide a frame")?
            .crop(crop, Rotation::R0)
    }

    fn needs_restart(&self) -> bool {
        let state = self.shared.state.lock();
        state.closed
            || state.error.is_some()
            || self
                .control
                .as_ref()
                .is_none_or(CaptureControl::is_finished)
    }
}
impl Drop for WgcSession {
    fn drop(&mut self) {
        if let Some(control) = self.control.take() {
            // Joining the capture thread must never block the UI thread.
            std::thread::spawn(move || {
                if let Err(error) = control.stop() {
                    tracing::debug!(?error, "WGC session stopped with an error");
                }
            });
        }
    }
}

struct Sessions {
    active: bool,
    displays: HashMap<isize, (Display, Arc<Mutex<Option<WgcSession>>>)>,
}
pub struct WgcCapture {
    monitors: DisplayCache,
    sessions: Mutex<Sessions>,
}
impl WgcCapture {
    pub fn new() -> Self {
        Self {
            monitors: DisplayCache::default(),
            sessions: Mutex::new(Sessions {
                active: true,
                displays: HashMap::new(),
            }),
        }
    }
}
impl FrameSource for WgcCapture {
    fn capture_rect(&self, rect: Rect, display_id: u32) -> anyhow::Result<FrameRgba> {
        for attempt in 0..2 {
            let display = self.monitors.resolve(display_id)?;
            let crop = validate_crop(rect, display)?;
            let session = {
                let mut sessions = self.sessions.lock();
                if !sessions.active {
                    bail!("Capture is stopped");
                }
                if sessions
                    .displays
                    .get(&display.monitor)
                    .is_some_and(|(old, _)| *old != display)
                {
                    sessions.displays.remove(&display.monitor);
                }
                if !sessions.displays.contains_key(&display.monitor) {
                    sessions
                        .displays
                        .insert(display.monitor, (display, Arc::new(Mutex::new(None))));
                }
                sessions.displays[&display.monitor].1.clone()
            };
            let (result, restart) = {
                let mut guard = session.lock();
                let result = (|| {
                    if guard.is_none() {
                        *guard = Some(WgcSession::new(display)?);
                    }
                    let current = guard.as_ref().expect("session initialized");
                    if current.needs_restart() {
                        bail!("Windows Graphics Capture session ended");
                    }
                    current.capture(crop)
                })();
                let restart =
                    result.is_err() && guard.as_ref().is_some_and(WgcSession::needs_restart);
                (result, restart)
            };
            if result.is_ok() {
                return result;
            }
            {
                let mut sessions = self.sessions.lock();
                if sessions
                    .displays
                    .get(&display.monitor)
                    .is_some_and(|(_, current)| Arc::ptr_eq(current, &session))
                {
                    sessions.displays.remove(&display.monitor);
                }
            }
            drop(session);
            if attempt == 0 && restart {
                self.monitors.invalidate();
                let id = display.id;
                tracing::info!(display_id = id, "Restarting WGC after display change");
                continue;
            }
            return result;
        }
        bail!("Windows Graphics Capture could not recover after a display change")
    }

    fn set_active(&self, active: bool) {
        let old = {
            let mut sessions = self.sessions.lock();
            sessions.active = active;
            if active {
                HashMap::new()
            } else {
                std::mem::take(&mut sessions.displays)
            }
        };
        drop(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_does_not_wait_for_a_busy_monitor_session() {
        let capture = Arc::new(WgcCapture::new());
        let entry = Arc::new(Mutex::new(None));
        let display = Display {
            id: 1,
            monitor: 1,
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            rotation: Rotation::R0,
        };
        capture
            .sessions
            .lock()
            .displays
            .insert(1, (display, entry.clone()));
        let guard = entry.lock();
        let (tx, rx) = std::sync::mpsc::channel();
        let stopper = std::thread::spawn(move || {
            capture.set_active(false);
            let _ = tx.send(());
        });
        let stopped = rx.recv_timeout(Duration::from_millis(500)).is_ok();
        drop(guard);
        stopper.join().unwrap();
        assert!(stopped, "stopping must not wait for a busy WGC session");
    }
}
