//! Present Egui's off-screen viewport through a Win32 per-pixel-alpha window.
//! Screenshot events can arrive on any viewport, so routing uses a shared registry.

use eframe::egui;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct CaptureToken {
    generation: u64,
    sequence: u64,
    signature: u64,
}

struct Target {
    hwnd: isize,
    display_hwnd: Option<isize>,
    generation: u64,
    next_sequence: u64,
    desired: u64,
    applied: Option<u64>,
    pending: Option<(u64, Instant)>,
    failures: u8,
    retry_after: Option<Instant>,
    fallback: bool,
    hide_from_capture: Option<bool>,
}

impl Target {
    fn defer_retry(&mut self) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let delay = Duration::from_millis(100 * (1u64 << self.failures.saturating_sub(1).min(4)));
        self.retry_after = Some(Instant::now() + delay);
        delay
    }

    fn release_display(&mut self) {
        if let Some(hwnd) = self.display_hwnd.take() {
            crate::infrastructure::win32::destroy_alpha_overlay(hwnd);
        }
    }
}

type Registry = Arc<Mutex<HashMap<egui::ViewportId, Target>>>;
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Wake GPU readback callbacks without relying on unrelated viewport redraws.
/// The worker sleeps indefinitely unless at least one capture is pending.
#[derive(Clone)]
struct GpuPoller(mpsc::Sender<()>, Arc<AtomicU64>);

pub fn set_gpu_poll_interval(ctx: &egui::Context, interval_ms: u64) {
    if let Some(poller) =
        ctx.data(|data| data.get_temp::<GpuPoller>(egui::Id::new("overlay_gpu_poller")))
    {
        poller.1.store(interval_ms, Ordering::Relaxed);
    }
}

pub fn install_gpu_poller(ctx: &egui::Context, device: eframe::wgpu::Device) {
    match start_gpu_poller(ctx, move || {
        let _ = device.poll(eframe::wgpu::Maintain::Poll);
    }) {
        Ok(poller) => {
            ctx.data_mut(|data| data.insert_temp(egui::Id::new("overlay_gpu_poller"), poller))
        }
        Err(error) => tracing::warn!(
            ?error,
            "Could not start overlay GPU poll worker; using redraw polling"
        ),
    }
}

fn start_gpu_poller(
    ctx: &egui::Context,
    poll: impl Fn() + Send + 'static,
) -> std::io::Result<GpuPoller> {
    let (tx, rx) = mpsc::channel();
    let targets = registry(ctx);
    let worker_ctx = ctx.clone();
    let interval_ms = Arc::new(AtomicU64::new(0));
    let worker_interval = interval_ms.clone();
    std::thread::Builder::new()
        .name("overlay-gpu-poll".into())
        .spawn(move || {
            while rx.recv().is_ok() {
                loop {
                    let pending: Vec<_> = targets
                        .lock()
                        .iter()
                        .filter_map(|(&viewport, target)| {
                            target
                                .pending
                                .as_ref()
                                .map(|(_, since)| (viewport, since.elapsed()))
                        })
                        .collect();
                    if pending.is_empty() {
                        break;
                    }
                    // wgpu only invokes map_async callbacks when a queue is
                    // submitted or the device is polled; Poll does not wait on GPU.
                    poll();
                    for &(viewport, _) in &pending {
                        worker_ctx.request_repaint_of(viewport);
                    }
                    let interval = worker_interval.load(Ordering::Relaxed);
                    if interval == 0 {
                        std::thread::yield_now();
                    } else {
                        std::thread::sleep(Duration::from_millis(interval));
                    }
                }
            }
        })?;
    Ok(GpuPoller(tx, interval_ms))
}

pub fn shutdown(ctx: &egui::Context) {
    let targets = registry(ctx);
    for (_, mut target) in targets.lock().drain() {
        target.release_display();
    }
    ctx.data_mut(|data| data.remove::<GpuPoller>(egui::Id::new("overlay_gpu_poller")));
}

fn registry(ctx: &egui::Context) -> Registry {
    ctx.data_mut(|data| {
        let id = egui::Id::new("per_pixel_alpha_overlay_registry");
        data.get_temp::<Registry>(id).unwrap_or_else(|| {
            let registry = Arc::new(Mutex::new(HashMap::new()));
            data.insert_temp(id, registry.clone());
            registry
        })
    })
}

/// Returns true when the legacy color-key fallback is in use.
pub fn register(ctx: &egui::Context, viewport: egui::ViewportId, hwnd: isize, hide: bool) -> bool {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    if targets
        .get(&viewport)
        .is_none_or(|target| target.hwnd != hwnd)
    {
        if let Some(mut old) = targets.remove(&viewport) {
            old.release_display();
        }
        let display_hwnd = match crate::infrastructure::win32::prepare_alpha_overlay(hwnd, hide) {
            Ok(display) => Some(display),
            Err(error) => {
                tracing::warn!(
                    ?error,
                    "Per-pixel overlay unavailable; using legacy transparency"
                );
                let _ = crate::infrastructure::win32::apply_overlay_attributes(hwnd, hide);
                None
            }
        };
        targets.insert(
            viewport,
            Target {
                hwnd,
                display_hwnd,
                generation: GENERATION.fetch_add(1, Ordering::Relaxed),
                next_sequence: 0,
                desired: 0,
                applied: None,
                pending: None,
                failures: 0,
                retry_after: None,
                fallback: display_hwnd.is_none(),
                hide_from_capture: None,
            },
        );
    }
    let target = targets.get_mut(&viewport).expect("overlay was registered");
    if !target.fallback {
        if let Err(error) = crate::infrastructure::win32::keep_alpha_renderer_hidden(hwnd) {
            tracing::debug!(?error, "Could not keep overlay renderer hidden; retrying");
            ctx.request_repaint_after_for(Duration::from_millis(100), viewport);
        }
    }
    if target.hide_from_capture != Some(hide) {
        let updated = if target.fallback {
            crate::infrastructure::win32::apply_overlay_attributes(hwnd, hide)
        } else if let Some(display) = target.display_hwnd {
            crate::infrastructure::win32::set_window_capture_exclusion(display, hide)
        } else {
            false
        };
        if updated {
            target.hide_from_capture = Some(hide);
        } else {
            ctx.request_repaint_after_for(Duration::from_millis(500), viewport);
        }
    }
    if let Some(display) = target.display_hwnd {
        if let Err(error) = crate::infrastructure::win32::sync_alpha_overlay(hwnd, display) {
            // A transient window or compositor error must not permanently switch
            // the overlay back to a black color key.
            tracing::debug!(?error, "Could not position alpha overlay; retrying");
            ctx.request_repaint_after_for(Duration::from_millis(200), viewport);
        }
    }
    target.fallback
}

pub fn unregister(ctx: &egui::Context, viewport: egui::ViewportId) {
    if let Some(mut target) = registry(ctx).lock().remove(&viewport) {
        target.release_display();
    }
}

/// Apply a settings change to the actual layered display windows immediately.
pub fn update_capture_visibility(ctx: &egui::Context, hide: bool) {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    for (&viewport, target) in targets.iter_mut() {
        let updated = if target.fallback {
            crate::infrastructure::win32::apply_overlay_attributes(target.hwnd, hide)
        } else if let Some(display) = target.display_hwnd {
            crate::infrastructure::win32::set_window_capture_exclusion(display, hide)
        } else {
            false
        };
        target.hide_from_capture = updated.then_some(hide);
        if !updated {
            ctx.request_repaint_after_for(Duration::from_millis(500), viewport);
        }
    }
}

pub fn retain(ctx: &egui::Context, active: &HashSet<egui::ViewportId>) {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    targets.retain(|id, target| {
        if active.contains(id) {
            true
        } else {
            target.release_display();
            false
        }
    });
}

/// Request at most one GPU readback for each distinct overlay image.
pub fn request_if_changed(ctx: &egui::Context, viewport: egui::ViewportId, signature: u64) {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    let Some(target) = targets.get_mut(&viewport) else {
        return;
    };
    if target.fallback {
        return;
    }
    target.desired = signature;
    if target
        .pending
        .as_ref()
        .is_some_and(|(_, since)| since.elapsed() > Duration::from_secs(2))
    {
        target.pending = None;
        let delay = target.defer_retry();
        if target.failures == 1 || target.failures % 10 == 0 {
            tracing::warn!(
                failures = target.failures,
                "Alpha overlay capture delayed; retaining last frame and retrying"
            );
        }
        ctx.request_repaint_after_for(delay, viewport);
    }
    if let Some(retry_at) = target.retry_after {
        if let Some(delay) = retry_at.checked_duration_since(Instant::now()) {
            ctx.request_repaint_after_for(delay, viewport);
            return;
        }
        target.retry_after = None;
    }
    if target.applied != Some(signature) && target.pending.is_none() {
        target.next_sequence = target.next_sequence.wrapping_add(1);
        let sequence = target.next_sequence;
        target.pending = Some((sequence, Instant::now()));
        let token = CaptureToken {
            generation: target.generation,
            sequence,
            signature,
        };
        ctx.send_viewport_cmd_to(
            viewport,
            egui::ViewportCommand::Screenshot(egui::UserData::new(token)),
        );
        if let Some(poller) =
            ctx.data(|data| data.get_temp::<GpuPoller>(egui::Id::new("overlay_gpu_poller")))
        {
            let _ = poller.0.send(());
        }
    }
    if let Some((_, since)) = target.pending.as_ref() {
        // Eframe delivers completed GPU readbacks on a later viewport pass.
        // Poll promptly while a result is likely to arrive, then slow down if
        // the GPU is busy so a stalled capture cannot redraw continuously.
        let delay = if since.elapsed() < Duration::from_millis(250) {
            Duration::from_millis(40)
        } else {
            Duration::from_millis(150)
        };
        ctx.request_repaint_after_for(delay, viewport);
    }
}

/// Called by every viewport: eframe drains one shared screenshot queue into
/// whichever viewport happens to redraw next, not necessarily the source.
pub fn handle_events(ctx: &egui::Context) {
    let screenshots: Vec<_> = ctx.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| {
                let egui::Event::Screenshot {
                    viewport_id,
                    user_data,
                    image,
                } = event
                else {
                    return None;
                };
                let token = user_data
                    .data
                    .as_ref()?
                    .downcast_ref::<CaptureToken>()?
                    .clone();
                Some((*viewport_id, token, image.clone()))
            })
            .collect()
    });
    if screenshots.is_empty() {
        return;
    }
    let registry = registry(ctx);
    let mut targets = registry.lock();
    for (viewport, token, image) in screenshots {
        let Some(target) = targets.get_mut(&viewport) else {
            continue;
        };
        if target.fallback
            || target.generation != token.generation
            || target.pending.as_ref().map(|(seq, _)| *seq) != Some(token.sequence)
        {
            continue;
        }
        let capture_time = target
            .pending
            .as_ref()
            .map(|(_, since)| since.elapsed())
            .unwrap_or_default();
        target.pending = None;
        if target.desired != token.signature {
            ctx.request_repaint_of(viewport);
            continue;
        }
        let Some(display) = target.display_hwnd else {
            continue;
        };
        let present_started = Instant::now();
        match crate::infrastructure::win32::present_alpha_overlay(display, &image) {
            Ok(true) => {
                if target.applied.is_none() {
                    crate::infrastructure::win32::show_alpha_overlay(display);
                }
                target.applied = Some(token.signature);
                target.failures = 0;
                target.retry_after = None;
                let present_time = present_started.elapsed();
                if capture_time + present_time > Duration::from_millis(300) {
                    tracing::warn!(
                        capture_ms = capture_time.as_millis(),
                        present_ms = present_time.as_millis(),
                        "Overlay presentation was delayed"
                    );
                }
            }
            Ok(false) => {
                ctx.request_repaint_of(viewport);
            }
            Err(error) => {
                let delay = target.defer_retry();
                if target.failures == 1 || target.failures % 10 == 0 {
                    tracing::warn!(
                        ?error,
                        failures = target.failures,
                        "Could not present alpha overlay frame; retrying"
                    );
                }
                ctx.request_repaint_after_for(delay, viewport);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_worker_polls_only_pending_readbacks_and_wakes_the_overlay() {
        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(
            viewport,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 1,
                desired: 10,
                applied: None,
                pending: Some((1, Instant::now())),
                failures: 0,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(false),
            },
        );
        let (polled_tx, polled_rx) = mpsc::channel();
        let poller = start_gpu_poller(&ctx, move || {
            let _ = polled_tx.send(());
        })
        .unwrap();
        let (repaint_tx, repaint_rx) = mpsc::channel();
        ctx.set_request_repaint_callback(move |info| {
            let _ = repaint_tx.send(info.viewport_id);
        });
        assert!(
            polled_rx.recv_timeout(Duration::from_millis(30)).is_err(),
            "worker should sleep until requested"
        );
        poller.0.send(()).unwrap();
        polled_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            repaint_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            viewport
        );
        registry(&ctx).lock().get_mut(&viewport).unwrap().pending = None;
        drop(poller);
    }

    #[test]
    #[ignore = "requires a working GPU adapter"]
    fn gpu_worker_completes_real_buffer_readback() {
        use eframe::wgpu;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (device, queue) = runtime.block_on(async {
            let instance = wgpu::Instance::default();
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .expect("GPU adapter");
            adapter
                .request_device(&wgpu::DeviceDescriptor::default(), None)
                .await
                .expect("GPU device")
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay readback test"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.submit(std::iter::empty());
        let (mapped_tx, mapped_rx) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = mapped_tx.send(result);
            });

        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(
            viewport,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 1,
                desired: 10,
                applied: None,
                pending: Some((1, Instant::now())),
                failures: 0,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(false),
            },
        );
        let poller = start_gpu_poller(&ctx, move || {
            let _ = device.poll(wgpu::Maintain::Poll);
        })
        .unwrap();
        poller.0.send(()).unwrap();
        mapped_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("GPU readback timed out")
            .expect("GPU mapping failed");
        registry(&ctx).lock().get_mut(&viewport).unwrap().pending = None;
        drop(poller);
        buffer.unmap();
    }

    #[test]
    fn pending_capture_repaints_promptly_then_slows_down() {
        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(
            viewport,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 1,
                desired: 10,
                applied: Some(9),
                pending: Some((1, Instant::now())),
                failures: 0,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(false),
            },
        );
        let repaint_delay = |ctx: &egui::Context| {
            let mut output = None;
            for frame in 0..3 {
                let input = egui::RawInput {
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                };
                output = Some(ctx.run(input, |ctx| request_if_changed(ctx, viewport, 10)));
            }
            output.unwrap().viewport_output[&viewport].repaint_delay
        };
        let fast_delay = repaint_delay(&ctx);
        assert!(
            fast_delay > Duration::ZERO && fast_delay <= Duration::from_millis(40),
            "fast delay: {fast_delay:?}"
        );

        registry(&ctx).lock().get_mut(&viewport).unwrap().pending =
            Some((1, Instant::now() - Duration::from_millis(400)));
        let slow_delay = repaint_delay(&ctx);
        assert!(
            slow_delay >= Duration::from_millis(100) && slow_delay <= Duration::from_millis(150),
            "slow delay: {slow_delay:?}"
        );
        assert_eq!(
            registry(&ctx).lock()[&viewport].next_sequence,
            1,
            "polling must not issue duplicate captures"
        );
    }

    #[test]
    fn capture_requests_are_deduplicated_and_stale_frames_are_discarded() {
        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(
            viewport,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 0,
                desired: 0,
                applied: None,
                pending: None,
                failures: 0,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(false),
            },
        );

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            request_if_changed(ctx, viewport, 10);
            request_if_changed(ctx, viewport, 10);
        });
        {
            let registry = registry(&ctx);
            let targets = registry.lock();
            let target = &targets[&viewport];
            assert_eq!(target.next_sequence, 1);
            assert_eq!(target.pending.map(|p| p.0), Some(1));
        }

        let screenshot = |generation, signature| egui::Event::Screenshot {
            viewport_id: viewport,
            user_data: egui::UserData::new(CaptureToken {
                generation,
                sequence: 1,
                signature,
            }),
            image: Arc::new(egui::ColorImage::new([1, 1], egui::Color32::TRANSPARENT)),
        };
        let input = egui::RawInput {
            events: vec![screenshot(41, 10)],
            ..Default::default()
        };
        let _ = ctx.run(input, handle_events);
        assert_eq!(
            registry(&ctx).lock()[&viewport].pending.map(|p| p.0),
            Some(1)
        );

        registry(&ctx).lock().get_mut(&viewport).unwrap().desired = 11;
        let input = egui::RawInput {
            events: vec![screenshot(42, 10)],
            ..Default::default()
        };
        let _ = ctx.run(input, handle_events);
        let registry = registry(&ctx);
        let targets = registry.lock();
        assert!(targets[&viewport].pending.is_none());
        assert!(targets[&viewport].applied.is_none());
    }

    #[test]
    fn screenshot_received_by_another_viewport_completes_pending_capture() {
        let ctx = egui::Context::default();
        let overlay = egui::ViewportId::from_hash_of("frame_overlay_0");
        let other = egui::ViewportId::from_hash_of("frame_live_0");
        registry(&ctx).lock().insert(
            overlay,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 1,
                desired: 10,
                applied: None,
                pending: Some((1, Instant::now())),
                failures: 0,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(false),
            },
        );
        let event = egui::Event::Screenshot {
            viewport_id: overlay,
            user_data: egui::UserData::new(CaptureToken {
                generation: 42,
                sequence: 1,
                signature: 10,
            }),
            image: Arc::new(egui::ColorImage::new([1, 1], egui::Color32::TRANSPARENT)),
        };
        let mut input = egui::RawInput {
            viewport_id: other,
            events: vec![event],
            ..Default::default()
        };
        input.viewports.insert(other, egui::ViewportInfo::default());
        let _ = ctx.run(input, handle_events);
        assert!(
            registry(&ctx).lock()[&overlay].pending.is_none(),
            "a sibling viewport must not discard the overlay screenshot"
        );
    }

    #[test]
    fn repeated_capture_timeouts_keep_alpha_and_retry_with_backoff() {
        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(
            viewport,
            Target {
                hwnd: 0,
                display_hwnd: None,
                generation: 42,
                next_sequence: 2,
                desired: 10,
                applied: Some(9),
                pending: Some((2, Instant::now() - Duration::from_secs(3))),
                failures: 8,
                retry_after: None,
                fallback: false,
                hide_from_capture: Some(true),
            },
        );

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            request_if_changed(ctx, viewport, 10)
        });
        {
            let registry = registry(&ctx);
            let targets = registry.lock();
            let target = &targets[&viewport];
            assert!(!target.fallback);
            assert_eq!(target.applied, Some(9));
            assert!(target.pending.is_none());
            assert!(target.retry_after.is_some());
            assert_eq!(target.failures, 9);
        }

        registry(&ctx)
            .lock()
            .get_mut(&viewport)
            .unwrap()
            .retry_after = Some(Instant::now() - Duration::from_millis(1));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            request_if_changed(ctx, viewport, 10)
        });
        let registry = registry(&ctx);
        let targets = registry.lock();
        assert!(!targets[&viewport].fallback);
        assert_eq!(targets[&viewport].pending.map(|p| p.0), Some(3));
    }
}
