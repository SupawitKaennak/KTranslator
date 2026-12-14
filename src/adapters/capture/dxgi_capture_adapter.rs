//! DXGI Desktop Duplication, with one reusable session per display.
use super::windows_capture_common::{Display, DisplayCache, GpuFrame, validate_crop};
use crate::core::{
    ports::{FrameRgba, FrameSource},
    types::Rect,
};
use anyhow::{Context, bail};
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
            },
            Dxgi::{
                CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
                DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
                IDXGIAdapter, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
            },
        },
    },
    core::Interface,
};

struct DxgiSession {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    latest: Option<GpuFrame>,
}

impl DxgiSession {
    fn new(display: Display) -> anyhow::Result<Self> {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
        let mut adapter_index = 0;
        loop {
            let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(error.into()),
            };
            adapter_index += 1;
            let mut output_index = 0;
            loop {
                let output = match unsafe { adapter.EnumOutputs(output_index) } {
                    Ok(output) => output,
                    Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(error) => return Err(error.into()),
                };
                output_index += 1;
                if unsafe { output.GetDesc()? }.Monitor.0 as isize != display.monitor {
                    continue;
                }
                let adapter: IDXGIAdapter = adapter.cast()?;
                let mut device = None;
                let mut context = None;
                unsafe {
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )?;
                }
                let device = device.context("DXGI did not create a D3D11 device")?;
                let context = context.context("DXGI did not create a D3D11 context")?;
                let output: IDXGIOutput1 = output.cast()?;
                let mut attempts = 0;
                let duplication =
                    loop {
                        match unsafe { output.DuplicateOutput(&device) } {
                            Ok(duplication) => break duplication,
                            Err(error)
                                if error.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
                                    && attempts < 10 =>
                            {
                                attempts += 1;
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                            Err(error) => return Err(error).context(
                                "Could not start DXGI Desktop Duplication on the selected display",
                            ),
                        }
                    };
                let display_id = display.id;
                tracing::info!(display_id, "DXGI Desktop Duplication session started");
                return Ok(Self {
                    device,
                    context,
                    duplication,
                    latest: None,
                });
            }
        }
        bail!("DXGI output for the selected monitor was not found")
    }

    fn refresh(&mut self) -> anyhow::Result<()> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        let timeout = if self.latest.is_some() { 0 } else { 1000 };
        match unsafe {
            self.duplication
                .AcquireNextFrame(timeout, &mut info, &mut resource)
        } {
            Ok(()) => {}
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT && self.latest.is_some() => {
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        }
        let result = (|| -> anyhow::Result<()> {
            let texture: ID3D11Texture2D =
                resource.context("DXGI returned an empty frame")?.cast()?;
            if let Some(latest) = &mut self.latest {
                latest.update(&texture)?;
            } else {
                self.latest = Some(GpuFrame::new(
                    self.device.clone(),
                    self.context.clone(),
                    &texture,
                )?);
            }
            Ok(())
        })();
        // Release even if copying failed; otherwise the next acquisition fails.
        let released = unsafe { self.duplication.ReleaseFrame() };
        result?;
        released?;
        Ok(())
    }
}

struct Sessions {
    active: bool,
    displays: HashMap<isize, (Display, Arc<Mutex<Option<DxgiSession>>>)>,
}
pub struct DxgiCapture {
    monitors: DisplayCache,
    sessions: Mutex<Sessions>,
}
impl DxgiCapture {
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
impl FrameSource for DxgiCapture {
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
            let mut guard = session.lock();
            if guard.is_none() {
                *guard = Some(DxgiSession::new(display)?);
            }
            let current = guard.as_mut().expect("session initialized");
            if let Err(error) = current.refresh() {
                if attempt == 0
                    && error
                        .downcast_ref::<windows::core::Error>()
                        .is_some_and(|error| error.code() == DXGI_ERROR_ACCESS_LOST)
                {
                    let display_id = display.id;
                    tracing::info!(display_id, "Recreating DXGI session after display change");
                    let removed = {
                        let mut sessions = self.sessions.lock();
                        if sessions
                            .displays
                            .get(&display.monitor)
                            .is_some_and(|(_, current)| Arc::ptr_eq(current, &session))
                        {
                            sessions.displays.remove(&display.monitor)
                        } else {
                            None
                        }
                    };
                    drop(guard);
                    drop(session);
                    drop(removed);
                    self.monitors.invalidate();
                    continue;
                }
                return Err(error.context("DXGI capture failed"));
            }
            return current
                .latest
                .as_mut()
                .context("DXGI did not provide a frame")?
                .crop(crop, display.rotation);
        }
        bail!("DXGI could not recover after a display change")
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
        if !old.is_empty() {
            std::thread::spawn(move || drop(old));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::capture::windows_capture_common::Rotation;

    #[test]
    fn stop_does_not_wait_for_a_busy_monitor_session() {
        let capture = Arc::new(DxgiCapture::new());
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
        let stopped = rx
            .recv_timeout(std::time::Duration::from_millis(500))
            .is_ok();
        drop(guard);
        stopper.join().unwrap();
        assert!(stopped, "stopping must not wait for a busy DXGI session");
    }
}
