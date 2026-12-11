//! Bounded background work for the adaptive overlay.
use crate::core::ports::{FrameRgba, OcrTextLine};
use crate::core::usecases::adaptive_inpaint::{
    self, AdaptivePhase, AdaptiveProgress, AdaptiveState as State, RepairPatch,
};
use crate::infrastructure::settings::{InpaintMaskMode, InpaintModel, PerformanceSettings};
use parking_lot::Mutex;
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicUsize, Ordering},
};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static MODEL: OnceLock<Mutex<Option<(String, crate::adapters::inpaint::LamaInpainter)>>> =
    OnceLock::new();
static TEXT_MASK: OnceLock<
    Mutex<Option<(String, crate::adapters::inpaint::text_mask::TextMaskModel)>>,
> = OnceLock::new();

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

fn clear_patch(state: &mut State, key: u64, index: usize) -> bool {
    if state.key != key {
        return false;
    }
    let Some(slot) = state.patches.get_mut(index) else {
        return false;
    };
    if slot.take().is_some() {
        state.revision = state.revision.wrapping_add(1);
    }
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
    safe_fast_preview_with_limit(region, line, lines, 0.55)
}

fn safe_fast_preview_with_limit(
    region: &adaptive_inpaint::RepairRegion,
    line: &OcrTextLine,
    lines: &[OcrTextLine],
    max_coverage: f64,
) -> Option<RepairPatch> {
    if region.textured {
        tracing::trace!("OCR crop is textured or unclassified; checking context before fast repair");
    }
    if !adaptive_inpaint::has_solid_context(region, line, lines) {
        return None;
    }
    let bbox_area = (line.w.max(0.0) as f64 + 4.0) * (line.h.max(0.0) as f64 + 4.0);
    let masked = region.mask.iter().filter(|&&pixel| pixel != 0).count();
    if bbox_area <= 0.0 || (masked as f64) > bbox_area * max_coverage {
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

fn run_lama(
    worker_state: &Arc<Mutex<State>>, key: u64, index: usize,
    region: &adaptive_inpaint::RepairRegion, path: &std::path::Path,
    model: InpaintModel, model_key: &str, perf: &PerformanceSettings,
) -> bool {
    let mut cache = MODEL.get_or_init(|| Mutex::new(None)).lock();
    if worker_state.lock().key != key { return false; }
    if cache.as_ref().is_none_or(|(existing, _)| existing != model_key) {
        *cache = None;
        if !progress(worker_state, key, |p| p.phase = AdaptivePhase::LoadingInpaint) { return false; }
        match crate::adapters::inpaint::LamaInpainter::new(path, model, perf.gpu_backend, perf.vram_limit_mb, perf.worker_threads) {
            Ok(model) => *cache = Some((model_key.to_owned(), model)),
            Err(error) => {
                tracing::warn!("LaMa initialization failed: {error:#}");
                progress(worker_state, key, |p| { p.phase = AdaptivePhase::Failed; p.errors += 1; p.error_message = Some(format!("Inpaint model: {error:#}")); });
                return false;
            }
        }
    }
    if !progress(worker_state, key, |p| p.phase = AdaptivePhase::Inpainting) { return false; }
    let model = &mut cache.as_mut().unwrap().1;
    let result = model.repair(region);
    if model.used_cpu_fallback() && !progress(worker_state, key, |p| p.cpu_fallback = true) { return false; }
    match result {
        Ok(patch) => {
            let mut state = worker_state.lock();
            if !publish(&mut state, key, index, patch) { return false; }
            state.progress.ai_repaired += 1;
        }
        Err(error) => {
            tracing::warn!(index, "LaMa inpainting failed: {error:#}");
            if !progress(worker_state, key, |p| { p.errors += 1; p.error_message = Some(format!("Inpaint: {error:#}")); }) { return false; }
        }
    }
    true
}

pub(crate) fn frame_matches_translation(frame: &FrameRgba, displayed_hash: u64) -> bool {
    displayed_hash != 0 && crate::core::utils::smart_hash(&frame.data) == displayed_hash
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
        let x0 = (line.x.floor() as i64)
            .saturating_sub(padding)
            .clamp(0, width as i64) as usize;
        let y0 = (line.y.floor() as i64)
            .saturating_sub(padding)
            .clamp(0, height as i64) as usize;
        let x1 = (((line.x + line.w).ceil() as i64).saturating_add(padding)).clamp(0, width as i64)
            as usize;
        let y1 = (((line.y + line.h).ceil() as i64).saturating_add(padding)).clamp(0, height as i64)
            as usize;
        if x0 >= x1
            || y0 >= y1
            || x1 - x0 > adaptive_inpaint::MAX_DIMENSION
            || y1 - y0 > adaptive_inpaint::MAX_DIMENSION
        {
            continue;
        }
        for y in y0..y1 {
            frame.data[(y * width + x0) * 4..(y * width + x1) * 4].hash(hash);
        }
    }
}

/// Returns a patch only for the exact captured frame and OCR positions requested.
pub fn request(
    state: &Arc<Mutex<State>>,
    frame: FrameRgba,
    lines: &[OcrTextLine],
    version: u32,
    perf: &PerformanceSettings,
    model: InpaintModel,
    mask_mode: InpaintMaskMode,
) -> Option<(u64, Vec<Option<Arc<RepairPatch>>>)> {
    let model_path = crate::adapters::inpaint::model_path(model);
    let text_mask_path = crate::adapters::inpaint::text_mask::model_path();
    request_with_paths(
        state,
        frame,
        lines,
        version,
        perf,
        model,
        model_path,
        text_mask_path,
        mask_mode,
    )
}

#[allow(clippy::too_many_arguments)]
fn request_with_paths(
    state: &Arc<Mutex<State>>,
    frame: FrameRgba,
    lines: &[OcrTextLine],
    version: u32,
    perf: &PerformanceSettings,
    model: InpaintModel,
    model_path: Option<std::path::PathBuf>,
    text_mask_path: Option<std::path::PathBuf>,
    mask_mode: InpaintMaskMode,
) -> Option<(u64, Vec<Option<Arc<RepairPatch>>>)> {
    let model_key = format!(
        "{:?}:{:?}:{:?}:{}:{}",
        model, model_path, perf.gpu_backend, perf.vram_limit_mb, perf.worker_threads
    );
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    frame.width.hash(&mut hash);
    frame.height.hash(&mut hash);
    version.hash(&mut hash);
    model_key.hash(&mut hash);
    text_mask_path.hash(&mut hash);
    mask_mode.hash(&mut hash);
    lines.len().hash(&mut hash);
    for line in lines {
        for value in [line.x, line.y, line.w, line.h] {
            value.to_bits().hash(&mut hash);
        }
    }
    hash_repair_pixels(&frame, lines, &mut hash);
    let key = hash.finish();
    let mut current = state.lock();
    if current.key != key {
        current.key = key;
        current.patches = vec![None; lines.len()];
        current.finished = false;
        current.revision = current.revision.wrapping_add(1);
        current.progress = AdaptiveProgress {
            phase: AdaptivePhase::Queued,
            total: lines.len(),
            missing_text_mask: mask_mode == InpaintMaskMode::ComicTextMask && text_mask_path.is_none(),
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
                // Solid speech bubbles can be cleaned accurately without a
                // text-segmentation model. Never run this preview on artwork.
                if !progress(&worker_state, key, |p| p.phase = AdaptivePhase::FastRepair) {
                    return;
                }
                let mut flat_done = vec![false; lines.len()];
                for (index, line) in lines.iter().enumerate() {
                    if worker_state.lock().key != key {
                        return;
                    }
                    if let Some(fast) =
                        adaptive_inpaint::prepare(&frame, std::slice::from_ref(line))
                            .and_then(|r| safe_fast_preview(&r, line, &lines))
                    {
                        if !publish(&mut worker_state.lock(), key, index, fast) {
                            return;
                        }
                        flat_done[index] = true;
                    }
                    if mask_mode == InpaintMaskMode::ComicTextMask && text_mask_path.is_none()
                        && !progress(&worker_state, key, |p| {
                            p.processed = index + 1;
                            if !flat_done[index] {
                                p.rejected += 1;
                            }
                        })
                    {
                        return;
                    }
                }
                if mask_mode == InpaintMaskMode::Classic {
                    for (index, line) in lines.iter().enumerate() {
                        if worker_state.lock().key != key { return; }
                        if let (Some(path), Some(region)) = (model_path.as_ref(), adaptive_inpaint::prepare(&frame, std::slice::from_ref(line))) {
                            let bbox_area = (line.w.max(0.0) as f64 + 4.0) * (line.h.max(0.0) as f64 + 4.0);
                            let masked = region.mask.iter().filter(|&&pixel| pixel != 0).count();
                            if bbox_area > 0.0 && (masked as f64) <= bbox_area * 0.55 {
                                if !run_lama(&worker_state, key, index, &region, path, model, &model_key, &perf) { return; }
                            } else if !progress(&worker_state, key, |p| { p.rejected += 1; p.broad_masks += 1; }) { return; }
                        } else if !flat_done[index] && !progress(&worker_state, key, |p| p.rejected += 1) { return; }
                        if !progress(&worker_state, key, |p| p.processed = index + 1) { return; }
                    }
                    return;
                }
                if lines.is_empty() {
                    progress(&worker_state, key, |p| p.processed = p.total);
                    return;
                }
                let Some(mask_path) = text_mask_path else {
                    return;
                };
                if !progress(&worker_state, key, |p| {
                    p.phase = AdaptivePhase::LoadingTextMask
                }) {
                    return;
                }
                let mask_key = format!(
                    "{:?}:{:?}:{}:{}",
                    mask_path, perf.gpu_backend, perf.vram_limit_mb, perf.worker_threads
                );
                let mut mask_cache = TEXT_MASK.get_or_init(|| Mutex::new(None)).lock();
                if worker_state.lock().key != key {
                    return;
                }
                if mask_cache
                    .as_ref()
                    .is_none_or(|(existing, _)| *existing != mask_key)
                {
                    *mask_cache = None;
                    match crate::adapters::inpaint::text_mask::TextMaskModel::new(
                        &mask_path,
                        perf.gpu_backend,
                        perf.vram_limit_mb,
                        perf.worker_threads,
                    ) {
                        Ok(mask_model) => *mask_cache = Some((mask_key, mask_model)),
                        Err(error) => {
                            tracing::warn!("Text-mask initialization failed: {error:#}");
                            progress(&worker_state, key, |p| {
                                p.phase = AdaptivePhase::Failed;
                                p.errors += 1;
                                p.error_message = Some(format!("Text mask: {error:#}"));
                            });
                            return;
                        }
                    }
                }
                for (index, line) in lines.iter().enumerate() {
                    if worker_state.lock().key != key {
                        return;
                    }
                    let Some(mut region) = adaptive_inpaint::crop_for_segmentation(&frame, line)
                    else {
                        if !progress(&worker_state, key, |p| {
                            p.rejected += 1;
                            p.invalid_regions += 1;
                            p.processed = index + 1;
                        }) {
                            return;
                        }
                        continue;
                    };
                    if !progress(&worker_state, key, |p| p.phase = AdaptivePhase::Segmenting) {
                        return;
                    }
                    let mask_model = &mut mask_cache.as_mut().unwrap().1;
                    let prediction_result = mask_model.segment(&region);
                    if mask_model.used_cpu_fallback()
                        && !progress(&worker_state, key, |p| p.cpu_fallback = true)
                    {
                        return;
                    }
                    let prediction = match prediction_result {
                        Ok(mask) => mask,
                        Err(error) => {
                            tracing::warn!(index, "Text segmentation failed: {error:#}");
                            if !flat_done[index] && !clear_patch(&mut worker_state.lock(), key, index) {
                                return;
                            }
                            if !progress(&worker_state, key, |p| {
                                p.errors += 1;
                                p.processed = index + 1;
                                p.error_message = Some(format!("Text segmentation: {error:#}"));
                            }) {
                                return;
                            }
                            continue;
                        }
                    };
                    match adaptive_inpaint::apply_segmentation(&mut region, line, &prediction) {
                        Ok(refined) => {
                            if refined && !progress(&worker_state, key, |p| p.refined_masks += 1) {
                                return;
                            }
                        }
                        Err(reason) => {
                            tracing::debug!(
                                index,
                                ?reason,
                                "Text mask rejected; keeping safe fallback"
                            );
                            if !flat_done[index] && !clear_patch(&mut worker_state.lock(), key, index) {
                                return;
                            }
                            if !progress(&worker_state, key, |p| {
                                use adaptive_inpaint::MaskRejection;
                                p.rejected += 1;
                                match reason {
                                    MaskRejection::NoText => p.no_text += 1,
                                    MaskRejection::TooBroad => p.broad_masks += 1,
                                    MaskRejection::InvalidRegion => p.invalid_regions += 1,
                                }
                                p.processed = index + 1;
                            }) {
                                return;
                            }
                            continue;
                        }
                    }
                    // Do not replace a flat preview with a mask that misses
                    // strokes already covered by the earlier color mask.
                    if flat_done[index] {
                        if let Some(initial) = adaptive_inpaint::prepare(&frame, std::slice::from_ref(line)) {
                            if initial.x == region.x && initial.y == region.y && initial.width == region.width && initial.height == region.height {
                                for (segmented, &original) in region.mask.iter_mut().zip(&initial.mask) {
                                    *segmented |= original;
                                }
                            }
                        }
                    }
                    let coverage_limit = if flat_done[index] { 0.80 } else { 0.55 };
                    if let Some(fast) = safe_fast_preview_with_limit(&region, line, &lines, coverage_limit) {
                        if !publish(&mut worker_state.lock(), key, index, fast) {
                            return;
                        }
                        if !progress(&worker_state, key, |p| p.processed = index + 1) {
                            return;
                        }
                        continue;
                    }
                    if flat_done[index] {
                        // The combined mask could be too broad; keep the safe
                        // preview rather than replacing it with a partial mask.
                        if !progress(&worker_state, key, |p| p.processed = index + 1) { return; }
                        continue;
                    }
                    let Some(path) = model_path.as_ref() else {
                        if !progress(&worker_state, key, |p| p.processed = index + 1) {
                            return;
                        }
                        continue;
                    };
                    if !run_lama(&worker_state, key, index, &region, path, model, &model_key, &perf) { return; }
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
mod tests {
    use super::*;

    #[test]
    fn flat_preview_survives_text_mask_load_failure() {
        let mut data = vec![255u8; 100 * 60 * 4];
        for y in 25..34 {
            for x in [40, 41, 50, 51, 60, 61] {
                data[(y * 100 + x) * 4..(y * 100 + x) * 4 + 3].fill(0);
            }
        }
        let frame = FrameRgba { width: 100, height: 60, data: Arc::new(data) };
        let lines = [OcrTextLine { x: 38.0, y: 23.0, w: 28.0, h: 13.0, ..Default::default() }];
        let state = Arc::new(Mutex::new(State::default()));
        let perf = PerformanceSettings { gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu, ..Default::default() };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let _ = request_with_paths(&state, frame.clone(), &lines, 0, &perf, InpaintModel::BigLama, None, Some("target/does-not-exist-text-mask.onnx".into()), InpaintMaskMode::ComicTextMask);
            if state.lock().finished {
                let (progress, repaired) = state.lock().progress();
                assert_eq!(progress.phase, AdaptivePhase::Failed);
                assert_eq!(repaired, 1);
                assert!(state.lock().patches[0].is_some());
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    #[ignore = "requires the local Comic Text Mask model and labeled fixture"]
    fn flat_preview_is_refined_by_real_text_mask() {
        let truth = image::open("target/inpaint-check/comic-fixture-label.png").unwrap().to_luma8();
        let (w, h) = truth.dimensions();
        let mut rgba = vec![255u8; w as usize * h as usize * 4];
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (x, y, p) in truth.enumerate_pixels() {
            if p[0] == 0 { continue; }
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 3].fill(0);
            x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y);
        }
        assert!(x1 > x0 && y1 > y0);
        let frame = FrameRgba { width: w, height: h, data: Arc::new(rgba) };
        let lines = [OcrTextLine { x: x0.saturating_sub(8) as f32, y: y0.saturating_sub(7) as f32, w: (x1 + 9 - x0.saturating_sub(8)) as f32, h: (y1 + 8 - y0.saturating_sub(7)) as f32, ..Default::default() }];
        let initial = adaptive_inpaint::prepare(&frame, &lines).unwrap();
        assert!(safe_fast_preview(&initial, &lines[0], &lines).is_some());
        let state = Arc::new(Mutex::new(State::default()));
        let perf = PerformanceSettings { gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu, worker_threads: 2, ..Default::default() };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        loop {
            let _ = request_with_paths(&state, frame.clone(), &lines, 0, &perf, InpaintModel::BigLama, None, Some("target/inpaint-check/comic-text-mask.onnx".into()), InpaintMaskMode::ComicTextMask);
            if state.lock().finished {
                let state = state.lock();
                assert_eq!(state.progress.errors, 0, "{:?}", state.progress);
                assert!(state.revision >= 3, "text mask did not refine the fast preview: {:?}", state.progress);
                let patch = state.patches[0].as_ref().unwrap();
                assert!(initial.mask.iter().zip(patch.rgba.chunks_exact(4)).all(|(&m, pixel)| m == 0 || pixel[3] != 0), "refined preview lost previously masked text");
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn flat_bubble_ignores_nearby_ocr_lines_but_rejects_artwork() {
        let mut data = vec![255u8; 100 * 60 * 4];
        for y in 15..22 {
            for x in 28..31 {
                let i = (y * 100 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        for y in 31..38 {
            for x in 28..31 {
                let i = (y * 100 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        let lines = [
            OcrTextLine {
                x: 26.0,
                y: 13.0,
                w: 7.0,
                h: 11.0,
                ..Default::default()
            },
            OcrTextLine {
                x: 26.0,
                y: 29.0,
                w: 7.0,
                h: 11.0,
                ..Default::default()
            },
        ];
        let frame = FrameRgba {
            width: 100,
            height: 60,
            data: Arc::new(data.clone()),
        };
        let region = adaptive_inpaint::prepare(&frame, &lines[..1]).unwrap();
        assert!(safe_fast_preview(&region, &lines[0], &lines).is_some());
        for y in 2..29 {
            for x in 13..20 {
                let i = (y * 100 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        let busy = FrameRgba {
            data: Arc::new(data),
            ..frame
        };
        let region = adaptive_inpaint::prepare(&busy, &lines[..1]).unwrap();
        assert!(safe_fast_preview(&region, &lines[0], &lines).is_none());
    }

    #[test]
    #[ignore = "requires the installed Cyrillic PaddleOCR models"]
    fn real_cyrillic_ocr_at_four_times_scale_repairs_a_white_bubble() {
        use crate::core::ports::OcrEngine;
        use crate::infrastructure::settings::{
            GpuBackend, ImageProcessingSettings, PpocrModelSuite, TextDetectorMode,
        };
        let image = image::open("tests/fixtures/ocr-cyrillic.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            crate::adapters::ocr::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
                "target/release/models/ppocr".into(),
                PpocrModelSuite::CyrillicMobile,
                GpuBackend::Cpu,
                0,
                2,
            ),
        );
        let image_settings = ImageProcessingSettings {
            grayscale: true,
            resize_scale: 4.0,
            ..Default::default()
        };
        let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            None,
            None,
            TextDetectorMode::None,
            &image_settings,
            false,
        )
        .unwrap();
        let lines: Vec<_> = groups.into_iter().flatten().collect();
        assert!(
            !lines.is_empty(),
            "PaddleOCR did not find the Cyrillic fixture"
        );
        let mut repaired = 0;
        for line in &lines {
            if let Some(region) = adaptive_inpaint::prepare(&frame, std::slice::from_ref(line)) {
                if safe_fast_preview(&region, line, &lines).is_some() {
                    repaired += 1;
                }
            }
        }
        assert!(
            repaired > 0,
            "no Cyrillic OCR line qualified for solid-background repair"
        );
    }

    #[test]
    #[ignore = "requires the installed Cyrillic PaddleOCR models"]
    fn real_cyrillic_page_repairs_multiple_nearby_lines() {
        use crate::core::ports::OcrEngine;
        use crate::infrastructure::settings::{
            GpuBackend, ImageProcessingSettings, PpocrModelSuite, TextDetectorMode,
        };
        let source = image::open("tests/fixtures/ocr-cyrillic.png")
            .unwrap()
            .to_rgba8();
        let crop = image::imageops::crop_imm(&source, 20, 45, 330, 70).to_image();
        let line_image =
            image::imageops::resize(&crop, 150, 32, image::imageops::FilterType::Triangle);
        let mut page = image::RgbaImage::from_pixel(640, 360, image::Rgba([255, 255, 255, 255]));
        for row in 0..8 {
            for col in 0..3 {
                image::imageops::overlay(&mut page, &line_image, 15 + col * 200, 15 + row * 42);
            }
        }
        let frame = FrameRgba {
            width: page.width(),
            height: page.height(),
            data: Arc::new(page.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            crate::adapters::ocr::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
                "target/release/models/ppocr".into(),
                PpocrModelSuite::CyrillicMobile,
                GpuBackend::Cpu,
                0,
                2,
            ),
        );
        let image_settings = ImageProcessingSettings {
            grayscale: true,
            resize_scale: 4.0,
            ..Default::default()
        };
        let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            None,
            None,
            TextDetectorMode::None,
            &image_settings,
            false,
        )
        .unwrap();
        let lines: Vec<_> = groups.into_iter().flatten().collect();
        let repaired = lines
            .iter()
            .filter(|line| {
                adaptive_inpaint::prepare(&frame, std::slice::from_ref(line))
                    .and_then(|region| safe_fast_preview(&region, line, &lines))
                    .is_some()
            })
            .count();
        eprintln!("Cyrillic page: {repaired}/{} lines repaired", lines.len());
        assert!(
            lines.len() >= 8,
            "fixture should contain many detected lines"
        );
        assert!(
            repaired * 100 >= lines.len() * 75,
            "too many clean speech-bubble lines were skipped"
        );
    }

    #[test]
    fn capture_match_requires_the_displayed_translation_frame() {
        let frame = FrameRgba {
            width: 8,
            height: 8,
            data: Arc::new(vec![0; 8 * 8 * 4]),
        };
        let hash = crate::core::utils::smart_hash(&frame.data);
        assert!(!frame_matches_translation(&frame, 0));
        assert!(frame_matches_translation(&frame, hash));
        let changed = FrameRgba {
            data: Arc::new(vec![255; 8 * 8 * 4]),
            ..frame
        };
        assert!(!frame_matches_translation(&changed, hash));
    }

    #[test]
    #[ignore = "requires both LaMa models, text-mask model and the local screenshot-derived fixture"]
    fn worker_runs_text_mask_and_both_lama_models_on_textured_crop() {
        let rgb = image::open("target/inpaint-check/comic-fixture.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: rgb.width(),
            height: rgb.height(),
            data: Arc::new(rgb.into_raw()),
        };
        let lines = [OcrTextLine {
            x: 6.0,
            y: 6.0,
            w: 149.0,
            h: 44.0,
            ..Default::default()
        }];
        let heuristic = adaptive_inpaint::prepare(&frame, &lines).unwrap();
        assert!(heuristic.textured);
        assert!(
            !adaptive_inpaint::has_solid_context(&heuristic, &lines[0], &lines),
            "artwork must not use the flat-background shortcut"
        );
        let settings = PerformanceSettings {
            gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu,
            worker_threads: 2,
            ..Default::default()
        };
        for (model, model_path) in [
            (InpaintModel::BigLama, "target/inpaint-check/lama_fp32.onnx"),
            (
                InpaintModel::LamaManga,
                "target/inpaint-check/lama-manga.onnx",
            ),
        ] {
            let state = Arc::new(Mutex::new(State::default()));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
            loop {
                let _ = request_with_paths(
                    &state,
                    frame.clone(),
                    &lines,
                    0,
                    &settings,
                    model,
                    Some(model_path.into()),
                    Some("target/inpaint-check/comic-text-mask.onnx".into()),
                    InpaintMaskMode::ComicTextMask,
                );
                if state.lock().finished {
                    let result = request_with_paths(
                        &state,
                        frame.clone(),
                        &lines,
                        0,
                        &settings,
                        model,
                        Some(model_path.into()),
                        Some("target/inpaint-check/comic-text-mask.onnx".into()),
                        InpaintMaskMode::ComicTextMask,
                    );
                    let (_, patches) = result.expect("model worker did not publish a patch");
                    let patch = patches[0].as_ref().expect("textured crop was not repaired");
                    assert!(patch.rgba.chunks_exact(4).any(|p| p[3] == 255));
                    let (progress, repaired) = state.lock().progress();
                    assert_eq!(progress.phase, AdaptivePhase::Finished);
                    assert_eq!(
                        (
                            progress.processed,
                            progress.total,
                            progress.rejected,
                            progress.errors,
                            repaired
                        ),
                        (1, 1, 0, 0, 1)
                    );
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "model worker timed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }

    #[test]
    #[ignore = "requires the local LaMa model files"]
    fn classic_worker_runs_both_lama_models_without_text_mask() {
        let (width, height) = (100usize, 60usize);
        let mut data = vec![255u8; width * height * 4];
        // Artwork outside the text makes this a textured crop.
        for y in 4..55 {
            for x in [26, 27, 28] {
                data[(y * width + x) * 4..(y * width + x) * 4 + 3].fill(0);
            }
        }
        for y in 25..34 {
            for x in [40, 41, 50, 51, 60, 61] {
                data[(y * width + x) * 4..(y * width + x) * 4 + 3].fill(0);
            }
        }
        let frame = FrameRgba { width: width as u32, height: height as u32, data: Arc::new(data) };
        let lines = [OcrTextLine { x: 38.0, y: 23.0, w: 28.0, h: 13.0, ..Default::default() }];
        let region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
        assert!(safe_fast_preview(&region, &lines[0], &lines).is_none());
        let settings = PerformanceSettings { gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu, worker_threads: 2, ..Default::default() };
        for (model, path) in [(InpaintModel::BigLama, "target/inpaint-check/lama_fp32.onnx"), (InpaintModel::LamaManga, "target/inpaint-check/lama-manga.onnx")] {
            let state = Arc::new(Mutex::new(State::default()));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
            loop {
                let patches = request_with_paths(&state, frame.clone(), &lines, 0, &settings, model, Some(path.into()), None, InpaintMaskMode::Classic);
                if state.lock().finished {
                    let (progress, repaired) = state.lock().progress();
                    assert_eq!(progress.ai_repaired, 1, "LaMa did not run: {progress:?}");
                    assert_eq!(progress.errors, 0);
                    assert!(!progress.missing_text_mask);
                    assert_eq!(repaired, 1);
                    assert!(patches.unwrap().1[0].is_some());
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "LaMa worker timed out");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }

    #[test]
    fn fast_preview_refuses_unverifiable_context() {
        let region = adaptive_inpaint::RepairRegion {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            rgb: vec![100; 12],
            mask: vec![1, 0, 0, 0],
            textured: true,
        };
        let line = OcrTextLine {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            ..Default::default()
        };
        assert!(safe_fast_preview(&region, &line, std::slice::from_ref(&line)).is_none());
    }

    #[test]
    fn changing_pixels_outside_repair_context_does_not_restart_work() {
        let frame = FrameRgba {
            width: 100,
            height: 50,
            data: Arc::new(vec![255; 100 * 50 * 4]),
        };
        let lines = [OcrTextLine {
            x: 20.0,
            y: 15.0,
            w: 8.0,
            h: 12.0,
            ..Default::default()
        }];
        let fingerprint = |frame: &FrameRgba| {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            hash_repair_pixels(frame, &lines, &mut hash);
            hash.finish()
        };
        let mut data = frame.data.as_ref().clone();
        data[(45 * 100 + 90) * 4] = 0;
        let outside = FrameRgba {
            data: Arc::new(data.clone()),
            ..frame.clone()
        };
        assert_eq!(fingerprint(&frame), fingerprint(&outside));
        data[(20 * 100 + 22) * 4] = 0;
        let inside = FrameRgba {
            data: Arc::new(data),
            ..frame.clone()
        };
        assert_ne!(fingerprint(&frame), fingerprint(&inside));
    }

    #[test]
    fn old_workers_cannot_publish_over_new_requests() {
        let mut state = State {
            key: 2,
            patches: vec![None],
            ..State::default()
        };
        let patch = RepairPatch {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        assert!(!publish(&mut state, 1, 0, patch.clone()));
        assert!(state.patches[0].is_none());
        assert!(publish(&mut state, 2, 0, patch));
        assert_eq!(state.revision, 1);
        assert!(!clear_patch(&mut state, 1, 0));
        assert!(state.patches[0].is_some());
        assert!(clear_patch(&mut state, 2, 0));
        assert!(state.patches[0].is_none());
    }

    #[test]
    fn outdated_worker_cannot_change_new_progress() {
        let state = Arc::new(Mutex::new(State {
            key: 2,
            ..Default::default()
        }));
        assert!(!progress(&state, 1, |p| p.phase = AdaptivePhase::Failed));
        assert_eq!(state.lock().progress().0.phase, AdaptivePhase::Waiting);
        assert!(progress(&state, 2, |p| p.phase = AdaptivePhase::Segmenting));
        assert_eq!(state.lock().progress().0.phase, AdaptivePhase::Segmenting);
    }

    #[test]
    fn retry_discards_old_results_without_starting_a_second_worker() {
        let mut state = State {
            key: 42,
            busy: true,
            finished: true,
            patches: vec![None],
            ..Default::default()
        };
        state.retry();
        assert_ne!(state.key, 42);
        assert!(state.busy);
        assert!(!state.finished);
        assert!(state.patches.is_empty());
        let patch = RepairPatch {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        assert!(!publish(&mut state, 42, 0, patch));
    }

    #[test]
    fn worker_produces_fast_patch_for_plain_background() {
        let mut data = vec![255u8; 64 * 32 * 4];
        for y in 10..20 {
            for x in 24..28 {
                let index = (y * 64 + x) * 4;
                data[index..index + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: 64,
            height: 32,
            data: Arc::new(data),
        };
        let lines = [OcrTextLine {
            x: 22.0,
            y: 8.0,
            w: 8.0,
            h: 14.0,
            ..Default::default()
        }];
        let state = Arc::new(Mutex::new(State::default()));
        let settings = PerformanceSettings::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some((_, patches)) = request_with_paths(
                &state,
                frame.clone(),
                &lines,
                0,
                &settings,
                InpaintModel::BigLama,
                None,
                None,
                InpaintMaskMode::ComicTextMask,
            ) {
                let patch = patches[0].as_ref().unwrap();
                let i = (((12 - patch.y) * patch.width + (25 - patch.x)) * 4) as usize;
                assert_eq!(&patch.rgba[i..i + 4], &[255, 255, 255, 255]);
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worker did not publish a patch"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn one_unusable_line_does_not_prevent_distant_lines_from_being_repaired() {
        let width = 3000usize;
        let height = 40usize;
        let mut data = vec![255u8; width * height * 4];
        for y in 12..20 {
            for x in [24, 25, 26, 2850, 2851, 2852] {
                let i = (y * width + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: width as u32,
            height: height as u32,
            data: Arc::new(data),
        };
        let line = |x| OcrTextLine {
            x,
            y: 10.0,
            w: 8.0,
            h: 12.0,
            ..Default::default()
        };
        let lines = [line(22.0), line(1500.0), line(2848.0)];
        let state = Arc::new(Mutex::new(State::default()));
        let settings = PerformanceSettings::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let result = request_with_paths(
                &state,
                frame.clone(),
                &lines,
                0,
                &settings,
                InpaintModel::BigLama,
                None,
                None,
                InpaintMaskMode::ComicTextMask,
            );
            if let Some((_, patches)) = result {
                if patches[0].is_some() && patches[2].is_some() && state.lock().finished {
                    assert!(patches[1].is_none());
                    let (progress, repaired) = state.lock().progress();
                    assert_eq!(progress.phase, AdaptivePhase::Finished);
                    assert_eq!(
                        (
                            progress.processed,
                            progress.total,
                            progress.rejected,
                            repaired
                        ),
                        (3, 3, 1, 2)
                    );
                    assert!(progress.missing_text_mask);
                    break;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "valid lines were not repaired"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
