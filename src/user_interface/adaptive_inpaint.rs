//! Bounded background work for the adaptive overlay.
use crate::core::ports::{FrameRgba, OcrTextLine};
use crate::core::usecases::adaptive_inpaint::{
    self, AdaptivePhase, AdaptiveProgress, AdaptiveState as State, RepairPatch,
};
use crate::infrastructure::settings::PerformanceSettings;
use parking_lot::Mutex;
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicUsize, Ordering},
};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static MODEL: OnceLock<Mutex<Option<(String, crate::adapters::inpaint::HayaiInpainter)>>> =
    OnceLock::new();

struct WorkerGuard(Arc<Mutex<State>>);
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.lock().busy = false;
        ACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

fn reserve_worker() -> bool {
    let mut active = ACTIVE.load(Ordering::Acquire);
    loop {
        if active >= 2 {
            return false;
        }
        match ACTIVE.compare_exchange_weak(active, active + 1, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => return true,
            Err(actual) => active = actual,
        }
    }
}

fn publish(state: &mut State, key: u64, index: usize, patch: RepairPatch) -> bool {
    if state.key != key {
        return false;
    }
    let Some(slot) = state.patches.get_mut(index) else {
        return false;
    };
    *slot = Some(Arc::new(patch));
    state.revision = state.revision.wrapping_add(1);
    true
}

fn progress(
    state: &Arc<Mutex<State>>,
    key: u64,
    update: impl FnOnce(&mut AdaptiveProgress),
) -> bool {
    let mut state = state.lock();
    if state.key != key {
        return false;
    }
    update(&mut state.progress);
    true
}

fn safe_fast_preview(
    region: &adaptive_inpaint::RepairRegion,
    line: &OcrTextLine,
    lines: &[OcrTextLine],
) -> Option<RepairPatch> {
    if region.textured {
        tracing::trace!(
            "OCR crop is textured or unclassified; checking context before fast repair"
        );
    }
    if !adaptive_inpaint::has_solid_context(region, line, lines) {
        return None;
    }
    let bbox_area = (line.w.max(0.0) as f64 + 4.0) * (line.h.max(0.0) as f64 + 4.0);
    let masked = region.mask.iter().filter(|&&pixel| pixel != 0).count();
    let coverage_limit = if region.textured { 0.55 } else { 0.85 };
    if bbox_area <= 0.0 || (masked as f64) > bbox_area * coverage_limit {
        return None;
    }
    let patch = adaptive_inpaint::fast_repair(region);
    region
        .mask
        .iter()
        .zip(patch.rgba.chunks_exact(4))
        .all(|(&mask, pixel)| mask == 0 || pixel[3] != 0)
        .then_some(patch)
}

/// Larger masks are accepted only when the surrounding and unmasked pixels
/// are both consistent with a plain background.
fn mask_coverage_limit(
    region: &adaptive_inpaint::RepairRegion,
    line: &OcrTextLine,
    lines: &[OcrTextLine],
) -> f64 {
    if !region.textured && adaptive_inpaint::has_solid_context(region, line, lines) {
        0.85
    } else {
        0.55
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskFit {
    Ready,
    Tightened,
    TooBroad,
}

/// Reduce only mask padding; every originally detected pixel must remain.
fn fit_repair_mask(
    region: &mut adaptive_inpaint::RepairRegion,
    line: &OcrTextLine,
    lines: &[OcrTextLine],
) -> MaskFit {
    let bbox_area = (line.w.max(0.0) as f64 + 4.0) * (line.h.max(0.0) as f64 + 4.0);
    let limit = ((bbox_area * mask_coverage_limit(region, line, lines)).floor() as usize)
        .min(adaptive_inpaint::MAX_MASK_PIXELS);
    let count = region.mask.iter().filter(|&&pixel| pixel != 0).count();
    if count > 0 && count <= limit {
        return MaskFit::Ready;
    }
    let Some(core) = region.core_mask.as_ref() else {
        return MaskFit::TooBroad;
    };
    if core.len() != region.mask.len()
        || core
            .iter()
            .zip(&region.mask)
            .any(|(&c, &m)| c != 0 && m == 0)
    {
        return MaskFit::TooBroad;
    }
    let core_count = core.iter().filter(|&&pixel| pixel != 0).count();
    if core_count == 0 || core_count > limit {
        return MaskFit::TooBroad;
    }
    let width = region.width as usize;
    let height = region.height as usize;
    if width.checked_mul(height) != Some(core.len()) {
        return MaskFit::TooBroad;
    }
    let mut cross = core.clone();
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            if core[i] == 0 {
                continue;
            }
            if x > 0 {
                cross[i - 1] = 1;
            }
            if x + 1 < width {
                cross[i + 1] = 1;
            }
            if y > 0 {
                cross[i - width] = 1;
            }
            if y + 1 < height {
                cross[i + width] = 1;
            }
        }
    }
    for (candidate, &original) in cross.iter_mut().zip(&region.mask) {
        if original == 0 {
            *candidate = 0;
        }
    }
    region.mask = if cross.iter().filter(|&&pixel| pixel != 0).count() <= limit {
        cross
    } else {
        core.clone()
    };
    MaskFit::Tightened
}

fn run_inpaint(
    worker_state: &Arc<Mutex<State>>,
    key: u64,
    index: usize,
    frame: &FrameRgba,
    region: &adaptive_inpaint::RepairRegion,
    path: &std::path::Path,
    model_key: &str,
    perf: &PerformanceSettings,
) -> bool {
    let mut cache = MODEL.get_or_init(|| Mutex::new(None)).lock();
    if worker_state.lock().key != key {
        return false;
    }
    if cache
        .as_ref()
        .is_none_or(|(existing, _)| existing != model_key)
    {
        *cache = None;
        if !progress(worker_state, key, |p| {
            p.phase = AdaptivePhase::LoadingInpaint
        }) {
            return false;
        }
        match crate::adapters::inpaint::HayaiInpainter::new(
            path,
            perf.gpu_backend,
            perf.vram_limit_mb,
            perf.worker_threads,
        ) {
            Ok(model) => *cache = Some((model_key.to_owned(), model)),
            Err(error) => {
                tracing::warn!("Inpaint model initialization failed: {error:#}");
                progress(worker_state, key, |p| {
                    p.phase = AdaptivePhase::Failed;
                    p.errors += 1;
                    p.error_message = Some(format!("Inpaint model: {error:#}"));
                });
                return false;
            }
        }
    }
    if !progress(worker_state, key, |p| p.phase = AdaptivePhase::Inpainting) {
        return false;
    }
    let inpainter = &mut cache.as_mut().unwrap().1;
    let result = match adaptive_inpaint::hayai_context(frame, region) {
        Some(context) => inpainter.repair(&context).and_then(|patch| {
            adaptive_inpaint::crop_patch(&patch, region)
                .ok_or_else(|| anyhow::anyhow!("Invalid inpaint output crop"))
        }),
        None => Err(anyhow::anyhow!(
            "Could not prepare the native-scale inpaint context"
        )),
    };
    if inpainter.used_cpu_fallback() && !progress(worker_state, key, |p| p.cpu_fallback = true) {
        return false;
    }
    match result {
        Ok(patch) => {
            let mut state = worker_state.lock();
            if !publish(&mut state, key, index, patch) {
                return false;
            }
            state.progress.ai_repaired += 1;
        }
        Err(error) => {
            tracing::warn!(index, "Inpainting failed: {error:#}");
            if !progress(worker_state, key, |p| {
                p.errors += 1;
                p.error_message = Some(format!("Inpaint: {error:#}"));
            }) {
                return false;
            }
        }
    }
    true
}

pub(crate) fn frame_matches_translation(frame: &FrameRgba, displayed_hash: u64) -> bool {
    displayed_hash != 0 && crate::core::utils::smart_hash(&frame.data) == displayed_hash
}

pub(crate) fn frame_matches_translation_cached(
    state: &Arc<Mutex<State>>,
    frame: &FrameRgba,
    displayed_hash: u64,
) -> bool {
    if displayed_hash == 0 {
        return false;
    }
    let frame_ref = Arc::downgrade(&frame.data);
    let mut current = state.lock();
    let hash = match &current.frame_hash_memo {
        Some(memo) if std::sync::Weak::ptr_eq(&memo.frame, &frame_ref) => memo.hash,
        _ => {
            let hash = crate::core::utils::smart_hash(&frame.data);
            current.frame_hash_memo = Some(adaptive_inpaint::FrameHashMemo {
                frame: frame_ref,
                hash,
            });
            hash
        }
    };
    hash == displayed_hash
}

/// Hash precisely the pixels each individual repair uses, including context.
/// Changes elsewhere on a page should not restart all pending model work.
fn hash_repair_pixels(frame: &FrameRgba, lines: &[OcrTextLine], hash: &mut impl Hasher) {
    let width = frame.width as usize;
    let height = frame.height as usize;
    if width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(frame.data.len()) {
        frame.data.len().hash(hash);
        return;
    }
    for line in lines {
        if ![line.x, line.y, line.w, line.h]
            .iter()
            .all(|v| v.is_finite())
            || line.w <= 0.0
            || line.h <= 0.0
        {
            continue;
        }
        let padding = i64::from(adaptive_inpaint::PADDING);
        let mut x0 = (line.x.floor() as i64)
            .saturating_sub(padding)
            .clamp(0, width as i64) as usize;
        let mut y0 = (line.y.floor() as i64)
            .saturating_sub(padding)
            .clamp(0, height as i64) as usize;
        let mut x1 = (((line.x + line.w).ceil() as i64).saturating_add(padding))
            .clamp(0, width as i64) as usize;
        let mut y1 = (((line.y + line.h).ceil() as i64).saturating_add(padding))
            .clamp(0, height as i64) as usize;
        if x0 >= x1
            || y0 >= y1
            || x1 - x0 > adaptive_inpaint::MAX_DIMENSION
            || y1 - y0 > adaptive_inpaint::MAX_DIMENSION
        {
            continue;
        }
        if let Some((x, y, w, h)) = adaptive_inpaint::hayai_context_bounds(
            frame.width,
            frame.height,
            (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32),
        ) {
            x0 = x as usize;
            y0 = y as usize;
            x1 = x0 + w as usize;
            y1 = y0 + h as usize;
        }
        for y in y0..y1 {
            frame.data[(y * width + x0) * 4..(y * width + x1) * 4].hash(hash);
        }
    }
}

fn repair_key(
    state: &Arc<Mutex<State>>,
    frame: &FrameRgba,
    lines: &[OcrTextLine],
    version: u32,
    model_key: &str,
) -> u64 {
    let frame_ref = Arc::downgrade(&frame.data);
    let geometry = |line: &OcrTextLine| {
        [
            line.x.to_bits(),
            line.y.to_bits(),
            line.w.to_bits(),
            line.h.to_bits(),
        ]
    };
    {
        let current = state.lock();
        if let Some(memo) = &current.repair_hash_memo {
            if std::sync::Weak::ptr_eq(&memo.frame, &frame_ref)
                && memo.width == frame.width
                && memo.height == frame.height
                && memo.version == version
                && memo.model_key == model_key
                && memo.geometry.len() == lines.len()
                && memo
                    .geometry
                    .iter()
                    .zip(lines)
                    .all(|(old, line)| *old == geometry(line))
            {
                return memo.key;
            }
        }
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    frame.width.hash(&mut hash);
    frame.height.hash(&mut hash);
    version.hash(&mut hash);
    model_key.hash(&mut hash);
    lines.len().hash(&mut hash);
    for line in lines {
        for value in geometry(line) {
            value.hash(&mut hash);
        }
    }
    hash_repair_pixels(frame, lines, &mut hash);
    let key = hash.finish();
    state.lock().repair_hash_memo = Some(adaptive_inpaint::RepairHashMemo {
        frame: frame_ref,
        width: frame.width,
        height: frame.height,
        version,
        model_key: model_key.to_owned(),
        geometry: lines.iter().map(geometry).collect(),
        key,
    });
    key
}

/// Returns a patch only for the exact captured frame and OCR positions requested.
pub fn request(
    state: &Arc<Mutex<State>>,
    frame: FrameRgba,
    lines: &[OcrTextLine],
    version: u32,
    perf: &PerformanceSettings,
) -> Option<(u64, Vec<Option<Arc<RepairPatch>>>)> {
    let model_path = crate::adapters::inpaint::model_path();
    request_with_paths(state, frame, lines, version, perf, model_path)
}

#[allow(clippy::too_many_arguments)]
fn request_with_paths(
    state: &Arc<Mutex<State>>,
    frame: FrameRgba,
    lines: &[OcrTextLine],
    version: u32,
    perf: &PerformanceSettings,
    model_path: Option<std::path::PathBuf>,
) -> Option<(u64, Vec<Option<Arc<RepairPatch>>>)> {
    let model_key = format!(
        "{:?}:{:?}:{}:{}",
        model_path, perf.gpu_backend, perf.vram_limit_mb, perf.worker_threads
    );
    let key = repair_key(state, &frame, lines, version, &model_key);
    let mut current = state.lock();
    if current.key != key {
        current.key = key;
        current.patches = vec![None; lines.len()];
        current.finished = false;
        current.revision = current.revision.wrapping_add(1);
        current.progress = AdaptiveProgress {
            phase: AdaptivePhase::Queued,
            total: lines.len(),
            missing_inpaint_model: model_path.is_none(),
            ..Default::default()
        };
    }
    if !current.busy && !current.finished && reserve_worker() {
        current.busy = true;
        let worker_state = state.clone();
        let lines = lines.to_vec();
        let perf = perf.clone();
        std::thread::spawn(move || {
            let _guard = WorkerGuard(worker_state.clone());
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Publish a quick, safe preview before running Hayai on every
                // suitable Classic mask, including solid backgrounds.
                if !progress(&worker_state, key, |p| p.phase = AdaptivePhase::FastRepair) {
                    return;
                }
                let mut flat_done = vec![false; lines.len()];
                for (index, line) in lines.iter().enumerate() {
                    if worker_state.lock().key != key {
                        return;
                    }
                    if let Some(fast) =
                        adaptive_inpaint::prepare(&frame, std::slice::from_ref(line)).and_then(
                            |mut region| {
                                (fit_repair_mask(&mut region, line, &lines) != MaskFit::TooBroad)
                                    .then(|| safe_fast_preview(&region, line, &lines))
                                    .flatten()
                            },
                        )
                    {
                        if !publish(&mut worker_state.lock(), key, index, fast) {
                            return;
                        }
                        flat_done[index] = true;
                    }
                }
                for (index, line) in lines.iter().enumerate() {
                    if worker_state.lock().key != key {
                        return;
                    }
                    if let (Some(path), Some(mut region)) = (
                        model_path.as_ref(),
                        adaptive_inpaint::prepare(&frame, std::slice::from_ref(line)),
                    ) {
                        let fit = fit_repair_mask(&mut region, line, &lines);
                        if fit != MaskFit::TooBroad {
                            if fit == MaskFit::Tightened
                                && !progress(&worker_state, key, |p| p.tightened_masks += 1)
                            {
                                return;
                            }
                            if !run_inpaint(
                                &worker_state,
                                key,
                                index,
                                &frame,
                                &region,
                                path,
                                &model_key,
                                &perf,
                            ) {
                                return;
                            }
                        } else if !progress(&worker_state, key, |p| {
                            p.rejected += 1;
                            p.broad_masks += 1;
                        }) {
                            return;
                        }
                    } else if !flat_done[index]
                        && !progress(&worker_state, key, |p| {
                            p.rejected += 1;
                            if model_path.is_some() {
                                p.unavailable_masks += 1;
                            }
                        })
                    {
                        return;
                    }
                    if !progress(&worker_state, key, |p| p.processed = index + 1) {
                        return;
                    }
                }
            }));
            if result.is_err() {
                tracing::error!("Adaptive inpainting worker panicked");
                progress(&worker_state, key, |p| {
                    p.phase = AdaptivePhase::Failed;
                    p.errors += 1;
                    p.error_message = Some("Inpaint worker stopped unexpectedly".into());
                });
            }
            let mut state = worker_state.lock();
            if state.key == key {
                state.finished = true;
                if state.progress.phase != AdaptivePhase::Failed {
                    state.progress.phase = AdaptivePhase::Finished;
                }
            }
        });
    }
    current
        .patches
        .iter()
        .any(Option::is_some)
        .then(|| (current.revision, current.patches.clone()))
}

#[cfg(test)]
#[path = "adaptive_inpaint_tests.rs"]
mod tests;
