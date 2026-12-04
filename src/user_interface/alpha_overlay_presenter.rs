//! Present Egui's off-screen viewport through a Win32 per-pixel-alpha window.
//! Screenshot events can arrive on any viewport, so routing uses a shared registry.

use eframe::egui;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
use std::time::{Duration, Instant};

#[derive(Clone)]
struct CaptureToken { generation: u64, sequence: u64, signature: u64 }

struct Target {
    hwnd: isize,
    generation: u64,
    next_sequence: u64,
    desired: u64,
    applied: Option<u64>,
    pending: Option<(u64, Instant)>,
    failures: u8,
    fallback: bool,
    hide_from_capture: bool,
}

type Registry = Arc<Mutex<HashMap<egui::ViewportId, Target>>>;
static GENERATION: AtomicU64 = AtomicU64::new(1);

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
    if targets.get(&viewport).is_none_or(|target| target.hwnd != hwnd) {
        if let Some(old) = targets.remove(&viewport) {
            crate::infrastructure::win32::release_alpha_overlay(old.hwnd);
        }
        let fallback = match crate::infrastructure::win32::prepare_alpha_overlay(hwnd, hide) {
            Ok(()) => false,
            Err(error) => {
                tracing::warn!(?error, "Per-pixel overlay unavailable; using legacy transparency");
                crate::infrastructure::win32::apply_overlay_attributes(hwnd, hide);
                true
            }
        };
        targets.insert(viewport, Target {
            hwnd, generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            next_sequence: 0, desired: 0, applied: None, pending: None,
            failures: 0, fallback, hide_from_capture: hide,
        });
    }
    let target = targets.get_mut(&viewport).expect("overlay was registered");
    if target.hide_from_capture != hide {
        if target.fallback {
            crate::infrastructure::win32::apply_overlay_attributes(hwnd, hide);
        } else {
            crate::infrastructure::win32::set_window_capture_exclusion(hwnd, hide);
        }
        target.hide_from_capture = hide;
    }
    target.fallback
}

pub fn unregister(ctx: &egui::Context, viewport: egui::ViewportId) {
    if let Some(target) = registry(ctx).lock().remove(&viewport) {
        crate::infrastructure::win32::release_alpha_overlay(target.hwnd);
    }
}

pub fn retain(ctx: &egui::Context, active: &HashSet<egui::ViewportId>) {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    targets.retain(|id, target| {
        if active.contains(id) { true } else {
            crate::infrastructure::win32::release_alpha_overlay(target.hwnd);
            false
        }
    });
}

/// Request at most one GPU readback for each distinct overlay image.
pub fn request_if_changed(ctx: &egui::Context, viewport: egui::ViewportId, signature: u64) {
    let registry = registry(ctx);
    let mut targets = registry.lock();
    let Some(target) = targets.get_mut(&viewport) else { return; };
    if target.fallback { return; }
    target.desired = signature;
    if target.pending.as_ref().is_some_and(|(_, since)| since.elapsed() > Duration::from_secs(2)) {
        target.pending = None;
        target.failures += 1;
    }
    if target.failures >= 2 {
        target.fallback = true;
        crate::infrastructure::win32::release_alpha_overlay(target.hwnd);
        crate::infrastructure::win32::apply_overlay_attributes(target.hwnd, target.hide_from_capture);
        tracing::warn!("Alpha overlay capture timed out; using legacy transparency");
        ctx.request_repaint_of(viewport);
        return;
    }
    if target.applied != Some(signature) && target.pending.is_none() {
        target.next_sequence = target.next_sequence.wrapping_add(1);
        let sequence = target.next_sequence;
        target.pending = Some((sequence, Instant::now()));
        let token = CaptureToken { generation: target.generation, sequence, signature };
        ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Screenshot(egui::UserData::new(token)));
    }
    if target.pending.is_some() {
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

/// Called by the root and overlay viewports because Eframe may deliver a
/// screenshot to whichever viewport receives the next redraw.
pub fn handle_events(ctx: &egui::Context) {
    let screenshots: Vec<_> = ctx.input(|input| input.events.iter().filter_map(|event| {
        let egui::Event::Screenshot { viewport_id, user_data, image } = event else { return None; };
        let token = user_data.data.as_ref()?.downcast_ref::<CaptureToken>()?.clone();
        Some((*viewport_id, token, image.clone()))
    }).collect());
    if screenshots.is_empty() { return; }
    let registry = registry(ctx);
    let mut targets = registry.lock();
    for (viewport, token, image) in screenshots {
        let Some(target) = targets.get_mut(&viewport) else { continue; };
        if target.fallback || target.generation != token.generation
            || target.pending.as_ref().map(|(seq, _)| *seq) != Some(token.sequence) { continue; }
        target.pending = None;
        if target.desired != token.signature {
            ctx.request_repaint_of(viewport);
            continue;
        }
        match crate::infrastructure::win32::present_alpha_overlay(target.hwnd, &image) {
            Ok(true) => { target.applied = Some(token.signature); target.failures = 0; }
            Ok(false) => { ctx.request_repaint_of(viewport); }
            Err(error) => {
                target.failures += 1;
                tracing::warn!(?error, "Could not present alpha overlay frame");
                ctx.request_repaint_of(viewport);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_requests_are_deduplicated_and_stale_frames_are_discarded() {
        let ctx = egui::Context::default();
        let viewport = egui::ViewportId::ROOT;
        registry(&ctx).lock().insert(viewport, Target {
            hwnd: 0, generation: 42, next_sequence: 0, desired: 0, applied: None,
            pending: None, failures: 0, fallback: false, hide_from_capture: false,
        });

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
            user_data: egui::UserData::new(CaptureToken { generation, sequence: 1, signature }),
            image: Arc::new(egui::ColorImage::new([1, 1], egui::Color32::TRANSPARENT)),
        };
        let input = egui::RawInput { events: vec![screenshot(41, 10)], ..Default::default() };
        let _ = ctx.run(input, handle_events);
        assert_eq!(registry(&ctx).lock()[&viewport].pending.map(|p| p.0), Some(1));

        registry(&ctx).lock().get_mut(&viewport).unwrap().desired = 11;
        let input = egui::RawInput { events: vec![screenshot(42, 10)], ..Default::default() };
        let _ = ctx.run(input, handle_events);
        let registry = registry(&ctx);
        let targets = registry.lock();
        assert!(targets[&viewport].pending.is_none());
        assert!(targets[&viewport].applied.is_none());
    }
}
