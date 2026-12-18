use crate::core::{
    pipeline_execution_result::{BgResult, WorkerMessage, WorkerPhase},
    ports::OcrTextLine,
    provider_error::{ProviderError, ProviderErrorKind},
    region_slot_state::{AppModel, PendingStableResult, RegionSlot, SlotRuntimeState},
};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};

pub struct ResultDispatcher;

fn capture_interval(slot: &RegionSlot, settings: &crate::core::settings::Settings) -> u64 {
    settings
        .realtime
        .capture_interval_override_ms
        .unwrap_or(slot.refresh_ms)
}

impl ResultDispatcher {
    pub fn process_results(
        bg_rx: &mpsc::Receiver<WorkerMessage>,
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        err_handler: &crate::core::usecases::error_handler::ErrorHandler,
        settings: &crate::core::settings::Settings,
    ) -> bool {
        let mut processed_any = false;
        while let Ok(message) = bg_rx.try_recv() {
            processed_any = true;
            let Some(index) = slots_runtime
                .iter()
                .position(|runtime| runtime.active_task == Some(message.task_id))
            else {
                continue;
            };
            let mut result = message.result;
            result.set_slot_idx(index);
            let (result_slot, version, is_status) = match &result {
                BgResult::Done {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::Unchanged {
                    slot_idx,
                    language_version,
                }
                | BgResult::HashChanged {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::WaitingDebounce {
                    slot_idx,
                    language_version,
                }
                | BgResult::WaitingTextStable {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::CacheHit {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::Error {
                    slot_idx,
                    language_version,
                    ..
                } => (*slot_idx, *language_version, false),
                BgResult::StatusUpdate {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::OcrPreview {
                    slot_idx,
                    language_version,
                    ..
                }
                | BgResult::CachedBlocksPreview {
                    slot_idx,
                    language_version,
                    ..
                } => (*slot_idx, *language_version, true),
            };
            let current = model_arc
                .lock()
                .slots
                .get(result_slot)
                .map(|slot| slot.language_version);
            if current != Some(version) {
                if !is_status {
                    slots_runtime[index]
                        .diagnostics
                        .lock()
                        .discarded(message.task_id, message.sent_at);
                    if let Some(runtime) = slots_runtime.get_mut(result_slot) {
                        if runtime.active_version == Some(version) {
                            runtime.busy = false;
                            runtime.busy_since_ms = 0;
                            runtime.processing = false;
                            runtime.status = "Idle".to_owned();
                            runtime.first_unstable_at = 0;
                            runtime.pending_result = None;
                            runtime.text_stability = None;
                            runtime.active_version = None;
                            runtime.active_task = None;
                        }
                    }
                }
                continue;
            }
            if !is_status {
                slots_runtime[index]
                    .diagnostics
                    .lock()
                    .received(message.task_id, message.sent_at);
            }
            if !is_status {
                slots_runtime[index].active_task = None;
                slots_runtime[index].active_version = None;
            }
            if matches!(&result, BgResult::Done { .. } | BgResult::CacheHit { .. }) {
                slots_runtime[index].text_stability = None;
            }
            match result {
                BgResult::Done {
                    slot_idx,
                    language_version,
                    ocr_text,
                    translated,
                    frame_hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles,
                    detected_source_lang,
                } => Self::handle_done(
                    model_arc,
                    slots_runtime,
                    err_handler,
                    settings,
                    slot_idx,
                    language_version,
                    ocr_text,
                    translated,
                    frame_hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles,
                    detected_source_lang,
                ),
                BgResult::Unchanged { slot_idx, .. } => {
                    Self::handle_unchanged(model_arc, slots_runtime, settings, slot_idx);
                }
                BgResult::HashChanged {
                    slot_idx, new_hash, ..
                } => {
                    Self::handle_hash_changed(
                        model_arc,
                        slots_runtime,
                        settings,
                        slot_idx,
                        new_hash,
                    );
                }
                BgResult::WaitingDebounce { slot_idx, .. } => {
                    Self::handle_waiting_debounce(model_arc, slots_runtime, settings, slot_idx);
                }
                BgResult::WaitingTextStable {
                    slot_idx, snapshot, ..
                } => {
                    Self::handle_waiting_text(
                        model_arc,
                        slots_runtime,
                        settings,
                        slot_idx,
                        snapshot,
                    );
                }
                BgResult::CacheHit {
                    slot_idx,
                    language_version,
                    ocr_text,
                    translated,
                    frame_hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles,
                    detected_source_lang,
                } => Self::handle_cache_hit(
                    model_arc,
                    slots_runtime,
                    err_handler,
                    settings,
                    slot_idx,
                    language_version,
                    ocr_text,
                    translated,
                    frame_hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles,
                    detected_source_lang,
                ),
                BgResult::StatusUpdate {
                    slot_idx, phase, ..
                } => {
                    Self::handle_status_update(slots_runtime, slot_idx, phase);
                }
                BgResult::OcrPreview {
                    slot_idx, ocr_text, ..
                } => {
                    if let Some(slot) = model_arc.lock().slots.get_mut(slot_idx) {
                        slot.pending_translation = !ocr_text.trim().is_empty();
                        slot.pending_text = ocr_text;
                    }
                }
                BgResult::CachedBlocksPreview {
                    slot_idx,
                    frame_hash,
                    ocr_text,
                    translated,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles,
                    ..
                } => {
                    if let Some(slot) = model_arc.lock().slots.get_mut(slot_idx) {
                        slot.last_ocr_text = ocr_text;
                        slot.last_translation = translated;
                        slot.last_ocr_lines = ocr_lines;
                        slot.last_trans_lines = trans_lines;
                        slot.last_yolo_bubbles = yolo_bubbles;
                        slot.displayed_frame_hash = frame_hash;
                    }
                }
                BgResult::Error {
                    slot_idx,
                    language_version,
                    err,
                } => Self::handle_error(
                    model_arc,
                    slots_runtime,
                    err_handler,
                    settings,
                    slot_idx,
                    language_version,
                    err,
                ),
            }
        }
        processed_any
    }

    /// Detects whether any OCR text bounding box or detected bubble moved or resized beyond 2px.
    pub(crate) fn has_layout_shifted(
        old_lines: &[OcrTextLine],
        new_lines: &[OcrTextLine],
        old_bubbles: &[OcrTextLine],
        new_bubbles: &[OcrTextLine],
    ) -> bool {
        const SCROLL_SHIFT_PX: f32 = 2.0;
        let box_changed = |a: &OcrTextLine, b: &OcrTextLine| {
            (a.x - b.x).abs() > SCROLL_SHIFT_PX
                || (a.y - b.y).abs() > SCROLL_SHIFT_PX
                || (a.w - b.w).abs() > SCROLL_SHIFT_PX
                || (a.h - b.h).abs() > SCROLL_SHIFT_PX
                || match (a.quad, b.quad) {
                    (Some(a), Some(b)) => a.iter().zip(b.iter()).any(|(a, b)| {
                        (a[0] - b[0]).abs() > SCROLL_SHIFT_PX
                            || (a[1] - b[1]).abs() > SCROLL_SHIFT_PX
                    }),
                    (None, None) => false,
                    _ => true,
                }
        };
        if old_lines.len() != new_lines.len() || old_bubbles.len() != new_bubbles.len() {
            return true;
        }
        old_lines
            .iter()
            .zip(new_lines.iter())
            .any(|(a, b)| box_changed(a, b))
            || old_bubbles
                .iter()
                .zip(new_bubbles.iter())
                .any(|(a, b)| box_changed(a, b))
    }

    fn format_ready_status(
        base: &str,
        configured_source: Option<&crate::core::types::LanguageTag>,
        detected: Option<&str>,
    ) -> String {
        if configured_source.is_none() {
            if let Some(code) = detected.filter(|s| !s.trim().is_empty()) {
                return format!("{base} [{}]", code.to_uppercase());
            }
        }
        base.to_string()
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_completed_translation(
        slot: &mut RegionSlot,
        runtime: &mut SlotRuntimeState,
        settings: &crate::core::settings::Settings,
        now: u64,
        ocr_text: String,
        translated: String,
        frame_hash: u64,
        ocr_lines: Vec<OcrTextLine>,
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
        detected_source_lang: Option<String>,
    ) {
        slot.pending_text.clear();
        slot.pending_translation = false;
        runtime.last_seen_text_at_ms = now;
        runtime.last_detected_source_lang = detected_source_lang.clone();
        runtime.status = Self::format_ready_status(
            "Ready",
            slot.source_lang.as_ref(),
            detected_source_lang.as_deref(),
        );
        let new_ocr = ocr_text.trim();
        let old_ocr = slot.last_ocr_text.trim();
        slot.displayed_frame_hash = frame_hash;
        if slot.overlay_mode && !translated.trim().is_empty() {
            runtime.diagnostics.lock().overlay_ready(frame_hash);
        }

        if new_ocr != old_ocr {
            slot.last_ocr_text = ocr_text.clone();
            slot.last_translation = translated.clone();
            slot.last_ocr_lines = ocr_lines;
            slot.last_trans_lines = trans_lines;
            slot.last_yolo_bubbles = yolo_bubbles;

            if !translated.trim().is_empty() {
                let cap = settings.realtime.context_window_size.max(1) as usize;
                runtime
                    .recent_translations
                    .push_back(translated.trim().to_string());
                while runtime.recent_translations.len() > cap {
                    runtime.recent_translations.pop_front();
                }
            }
        } else {
            let positions_shifted = Self::has_layout_shifted(
                &slot.last_ocr_lines,
                &ocr_lines,
                &slot.last_yolo_bubbles,
                &yolo_bubbles,
            );

            if positions_shifted || slot.last_translation.trim().is_empty() {
                slot.last_translation = translated;
                slot.last_trans_lines = trans_lines;
                slot.last_ocr_lines = ocr_lines;
                slot.last_yolo_bubbles = yolo_bubbles;
            }
            runtime.last_hash = frame_hash;
        }

        if !slot.last_translation.trim().is_empty() {
            *runtime.persistent_translation.lock() = Some(slot.last_translation.clone());
            *runtime.persistent_ocr_lines.lock() = slot.last_ocr_lines.clone();
            *runtime.persistent_trans_lines.lock() = slot.last_trans_lines.clone();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_done(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        err_handler: &crate::core::usecases::error_handler::ErrorHandler,
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
        language_version: u32,
        ocr_text: String,
        translated: String,
        frame_hash: u64,
        ocr_lines: Vec<OcrTextLine>,
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
        detected_source_lang: Option<String>,
    ) {
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            let mut model = model_arc.lock();
            let slot = match model.slots.get_mut(slot_idx) {
                Some(s) => s,
                None => return,
            };

            if language_version != slot.language_version {
                runtime.busy = false;
                runtime.busy_since_ms = 0;
                runtime.processing = false;
                runtime.first_unstable_at = 0;
                runtime.pending_result = None;
                slot.next_tick_at_ms = 0;
                return;
            }

            runtime.busy = false;
            runtime.busy_since_ms = 0;
            runtime.processing = false;
            runtime.first_unstable_at = 0;
            if let Some(ref lang) = detected_source_lang {
                runtime.last_detected_source_lang = Some(lang.clone());
            }
            runtime.status = Self::format_ready_status(
                "Ready",
                slot.source_lang.as_ref(),
                runtime.last_detected_source_lang.as_deref(),
            );
            runtime.last_hash = frame_hash;

            let now = crate::core::utils::now_ms();
            slot.next_tick_at_ms = now.saturating_add(capture_interval(slot, settings));

            let new_ocr = ocr_text.trim();
            let realtime = &settings.realtime;

            if new_ocr.is_empty() {
                slot.pending_text.clear();
                slot.pending_translation = false;
                runtime.pending_result = None;
                // ── Persistence Check ──
                if now < runtime.last_seen_text_at_ms + realtime.subtitle_persistence_ms {
                    let pers_trans = runtime.persistent_translation.lock().clone();
                    let pers_ocr = runtime.persistent_ocr_lines.lock().clone();
                    let pers_trans_lines = runtime.persistent_trans_lines.lock().clone();

                    if let Some(pt) = pers_trans {
                        slot.last_translation = pt;
                        slot.last_ocr_lines = pers_ocr;
                        slot.last_trans_lines = pers_trans_lines;
                    } else {
                        slot.last_ocr_text.clear();
                        slot.last_translation.clear();
                        slot.last_ocr_lines.clear();
                        slot.last_trans_lines.clear();
                        slot.last_yolo_bubbles.clear();
                    }
                } else {
                    slot.last_ocr_text.clear();
                    slot.last_translation.clear();
                    slot.last_ocr_lines.clear();
                    slot.last_trans_lines.clear();
                    slot.last_yolo_bubbles.clear();
                    *runtime.persistent_translation.lock() = None;
                    runtime.persistent_ocr_lines.lock().clear();
                    runtime.persistent_trans_lines.lock().clear();
                }
            } else {
                if runtime.retranslation_started && !translated.trim().is_empty() {
                    runtime.force_retranslate = false;
                }
                // ── Debounce Check (Typewriter effect) ──
                if new_ocr == runtime.last_stable_ocr_text.trim() {
                    runtime.identical_frames_count =
                        runtime.identical_frames_count.saturating_add(1);
                } else {
                    runtime.last_stable_ocr_text = new_ocr.to_string();
                    runtime.identical_frames_count = 1;
                }

                if runtime.identical_frames_count >= realtime.stability_threshold_frames.max(1) {
                    runtime.pending_result = None;
                    Self::apply_completed_translation(
                        slot,
                        runtime,
                        settings,
                        now,
                        ocr_text,
                        translated,
                        frame_hash,
                        ocr_lines,
                        trans_lines,
                        yolo_bubbles,
                        detected_source_lang,
                    );
                } else {
                    // Stage result so subsequent Unchanged static frames can promote it cleanly.
                    runtime.pending_result = Some(PendingStableResult {
                        ocr_text,
                        translated,
                        frame_hash,
                        ocr_lines,
                        trans_lines,
                        yolo_bubbles,
                        detected_source_lang,
                    });

                    let pers_trans = runtime.persistent_translation.lock().clone();
                    let pers_ocr = runtime.persistent_ocr_lines.lock().clone();
                    let pers_trans_lines = runtime.persistent_trans_lines.lock().clone();

                    if let Some(pt) = pers_trans {
                        slot.last_translation = pt;
                        slot.last_ocr_lines = pers_ocr;
                        slot.last_trans_lines = pers_trans_lines;
                    }
                    slot.next_tick_at_ms =
                        now.saturating_add(settings.realtime.recheck_interval_ms);
                }
            }
        }
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            runtime.error_streak = 0;
            if let Some(err_id) = runtime.active_error_id.take() {
                err_handler.dismiss(err_id);
            }
        }
    }

    fn handle_unchanged(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
    ) {
        let now = crate::core::utils::now_ms();
        {
            let mut model = model_arc.lock();
            if let Some(slot) = model.slots.get_mut(slot_idx) {
                if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
                    runtime.identical_frames_count =
                        runtime.identical_frames_count.saturating_add(1);

                    let threshold = settings.realtime.stability_threshold_frames.max(1);
                    if runtime.identical_frames_count >= threshold {
                        if let Some(pending) = runtime.pending_result.take() {
                            Self::apply_completed_translation(
                                slot,
                                runtime,
                                settings,
                                now,
                                pending.ocr_text,
                                pending.translated,
                                pending.frame_hash,
                                pending.ocr_lines,
                                pending.trans_lines,
                                pending.yolo_bubbles,
                                pending.detected_source_lang,
                            );
                        } else if slot.last_translation.is_empty() {
                            let pers_trans = runtime.persistent_translation.lock().clone();
                            if let Some(pt) = pers_trans {
                                let pers_ocr = runtime.persistent_ocr_lines.lock().clone();
                                let pers_trans_lines =
                                    runtime.persistent_trans_lines.lock().clone();
                                slot.last_translation = pt;
                                slot.last_ocr_lines = pers_ocr;
                                slot.last_trans_lines = pers_trans_lines;
                            }
                        }
                    }

                    slot.next_tick_at_ms = now.saturating_add(capture_interval(slot, settings));
                    runtime.status = Self::format_ready_status(
                        "Ready",
                        slot.source_lang.as_ref(),
                        runtime.last_detected_source_lang.as_deref(),
                    );
                }
            }
        }
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            runtime.busy = false;
            runtime.busy_since_ms = 0;
            runtime.first_unstable_at = 0;
        }
    }

    fn handle_hash_changed(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
        new_hash: u64,
    ) {
        let mut model = model_arc.lock();
        let now = crate::core::utils::now_ms();
        if let Some(slot) = model.slots.get_mut(slot_idx) {
            slot.stable_hash = new_hash;
            slot.stable_since_ms = now;
            slot.next_tick_at_ms = now.saturating_add(settings.realtime.recheck_interval_ms);
        }
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            runtime.busy = false;
            runtime.busy_since_ms = 0;
            if runtime.first_unstable_at == 0 {
                runtime.first_unstable_at = now;
            }
        }
    }

    fn handle_waiting_debounce(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
    ) {
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            runtime.busy = false;
            runtime.busy_since_ms = 0;
        }
        let mut model = model_arc.lock();
        if let Some(slot) = model.slots.get_mut(slot_idx) {
            slot.next_tick_at_ms =
                crate::core::utils::now_ms().saturating_add(settings.realtime.recheck_interval_ms);
        }
    }

    fn handle_waiting_text(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
        snapshot: crate::core::text_stability::TextWaitSnapshot,
    ) {
        let mut model = model_arc.lock();
        let running = model.running;
        if let (Some(slot), Some(runtime)) = (
            model.slots.get_mut(slot_idx),
            slots_runtime.get_mut(slot_idx),
        ) {
            runtime.busy = false;
            runtime.busy_since_ms = 0;
            runtime.processing = false;
            let scope = &snapshot.scope;
            let still_current = running
                && slot.enabled
                && settings.realtime.wait_for_stable_text
                && slot.rect == Some(scope.rect)
                && slot.display_id == scope.display_id
                && slot.language_version == scope.language_version
                && settings.realtime.text_stability_delay_ms == scope.delay_ms
                && settings.realtime.text_stability_max_wait_ms == scope.max_wait_ms;
            if still_current {
                runtime.text_stability = Some(snapshot);
                runtime.status = "Waiting for stable text...".to_string();
                slot.next_tick_at_ms = crate::core::utils::now_ms()
                    .saturating_add(settings.realtime.recheck_interval_ms);
            } else {
                runtime.text_stability = None;
                slot.pending_text.clear();
                slot.pending_translation = false;
                slot.next_tick_at_ms = 0;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_cache_hit(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        err_handler: &crate::core::usecases::error_handler::ErrorHandler,
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
        language_version: u32,
        ocr_text: String,
        translated: String,
        frame_hash: u64,
        ocr_lines: Vec<OcrTextLine>,
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
        detected_source_lang: Option<String>,
    ) {
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            let mut model = model_arc.lock();
            let slot = match model.slots.get_mut(slot_idx) {
                Some(s) => s,
                None => return,
            };

            if language_version != slot.language_version {
                runtime.busy = false;
                runtime.busy_since_ms = 0;
                slot.next_tick_at_ms = 0;
                return;
            }

            let now = crate::core::utils::now_ms();
            runtime.busy = false;
            runtime.busy_since_ms = 0;
            runtime.processing = false;
            runtime.last_detected_source_lang = detected_source_lang;
            runtime.status = Self::format_ready_status(
                "Ready (Cached)",
                slot.source_lang.as_ref(),
                runtime.last_detected_source_lang.as_deref(),
            );
            runtime.error_streak = 0;
            if let Some(err_id) = runtime.active_error_id.take() {
                err_handler.dismiss(err_id);
            }
            runtime.first_unstable_at = 0;
            runtime.pending_result = None;
            runtime.last_hash = frame_hash;
            runtime.last_stable_ocr_text = ocr_text.trim().to_string();
            slot.displayed_frame_hash = frame_hash;
            if slot.overlay_mode && !translated.trim().is_empty() {
                runtime.diagnostics.lock().overlay_ready(frame_hash);
            }
            slot.pending_text.clear();
            slot.pending_translation = false;
            runtime.identical_frames_count = settings.realtime.stability_threshold_frames.max(1);
            runtime.last_seen_text_at_ms = now;

            slot.last_ocr_text = ocr_text;
            slot.last_translation = translated.clone();
            slot.last_ocr_lines = ocr_lines.clone();
            slot.last_yolo_bubbles = yolo_bubbles;
            slot.last_trans_lines = trans_lines.clone();

            if !translated.trim().is_empty() {
                *runtime.persistent_translation.lock() = Some(translated);
                *runtime.persistent_ocr_lines.lock() = ocr_lines;
                *runtime.persistent_trans_lines.lock() = trans_lines;
            }

            slot.next_tick_at_ms = now.saturating_add(capture_interval(slot, settings));
        }
    }

    fn handle_status_update(
        slots_runtime: &mut [SlotRuntimeState],
        slot_idx: usize,
        phase: WorkerPhase,
    ) {
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            runtime.status = phase.label().to_string();
            if phase == WorkerPhase::Translating {
                runtime.retranslation_started = true;
            }
            if phase.shows_processing() {
                runtime.processing = true;
            }
        }
    }

    fn handle_error(
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut [SlotRuntimeState],
        err_handler: &crate::core::usecases::error_handler::ErrorHandler,
        settings: &crate::core::settings::Settings,
        slot_idx: usize,
        language_version: u32,
        err: ProviderError,
    ) {
        if let Some(runtime) = slots_runtime.get_mut(slot_idx) {
            let mut model = model_arc.lock();
            let slot = match model.slots.get_mut(slot_idx) {
                Some(s) => s,
                None => return,
            };

            runtime.busy = false;
            runtime.busy_since_ms = 0;
            runtime.processing = false;
            runtime.status = "Error".to_string();
            slot.pending_translation = false;
            runtime.error_streak = runtime.error_streak.saturating_add(1);

            let code = &err.code;

            let (retry_delay_ms, friendly) = if err.kind == ProviderErrorKind::Billing {
                runtime.status = "API quota or billing limit".to_string();
                (
                    u64::MAX,
                    format!(
                        "Region {}: API quota, credit, or spending limit ({}) — check the provider's billing and usage limits. Automatic retries paused; stop and start translation after resolving it.",
                        slot_idx + 1,
                        code.as_deref().unwrap_or("quota")
                    ),
                )
            } else if err.kind == ProviderErrorKind::RateLimited {
                let delay_ms = settings.realtime.retry_delay_ms;
                (
                    delay_ms,
                    format!(
                        "Region {}: API rate limit hit{} — retrying in {delay_ms} ms",
                        slot_idx + 1,
                        code.as_ref().map(|c| format!(" ({c})")).unwrap_or_default()
                    ),
                )
            } else if err.kind == ProviderErrorKind::BadRequest {
                (
                    settings.realtime.retry_delay_ms,
                    format!(
                        "Region {}: Data format error — retrying in {} ms",
                        slot_idx + 1,
                        settings.realtime.retry_delay_ms
                    ),
                )
            } else if err.kind == ProviderErrorKind::ServerOrNetwork {
                let delay_ms = settings.realtime.retry_delay_ms;
                (
                    delay_ms,
                    format!(
                        "Region {}: Server/Network error — retrying in {delay_ms} ms",
                        slot_idx + 1
                    ),
                )
            } else {
                let delay_ms = settings.realtime.retry_delay_ms;
                let first_line = err
                    .detail
                    .lines()
                    .next()
                    .unwrap_or(&err.detail)
                    .trim()
                    .to_string();
                (delay_ms, format!("Region {}: {first_line}", slot_idx + 1))
            };

            if let Some(old_err_id) = runtime.active_error_id.take() {
                err_handler.dismiss(old_err_id);
            }
            let error_id = err_handler.report_simple(friendly);
            runtime.active_error_id = Some(error_id);

            if language_version == slot.language_version {
                slot.next_tick_at_ms = if err.kind == ProviderErrorKind::Billing {
                    u64::MAX
                } else {
                    crate::core::utils::now_ms().saturating_add(retry_delay_ms)
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::pipeline_execution_result::WorkerSender;
    use crate::core::provider_error::{is_billing_quota_error, provider_error_code};
    use crate::core::settings::Settings;
    use crate::core::{
        ports::OcrTextLine,
        region_slot_state::{AppModel, SlotRuntimeState},
        usecases::error_handler::ErrorHandler,
    };

    #[test]
    fn waiting_for_text_preserves_previous_overlay_and_rejects_changed_region() {
        use crate::core::text_stability::{TextStability, TextStabilityScope, TextWaitSnapshot};
        use crate::core::types::Rect;
        let rect = Rect {
            x: 1.0,
            y: 2.0,
            w: 100.0,
            h: 80.0,
        };
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        {
            let mut m = model.lock();
            m.running = true;
            m.slots[0].enabled = true;
            m.slots[0].rect = Some(rect);
            m.slots[0].last_translation = "previous".into();
        }
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        let mut settings = Settings::default();
        settings.realtime.wait_for_stable_text = true;
        settings.realtime.text_stability_delay_ms = 500;
        settings.realtime.text_stability_max_wait_ms = 3000;
        let snapshot = TextWaitSnapshot {
            scope: TextStabilityScope {
                rect,
                display_id: 0,
                language_version: 0,
                delay_ms: 500,
                max_wait_ms: 3000,
            },
            state: TextStability::default(),
            frame_hash: None,
            ocr: None,
        };
        // Use the region's real display identifier to avoid assuming the default.
        let mut snapshot = snapshot;
        snapshot.scope.display_id = model.lock().slots[0].display_id;
        ResultDispatcher::handle_waiting_text(&model, &mut runtime, &settings, 0, snapshot.clone());
        assert_eq!(model.lock().slots[0].last_translation, "previous");
        assert!(runtime[0].text_stability.is_some());
        assert!(!runtime[0].busy);
        model.lock().slots[0].rect = Some(Rect { x: 99.0, ..rect });
        ResultDispatcher::handle_waiting_text(&model, &mut runtime, &settings, 0, snapshot);
        assert!(runtime[0].text_stability.is_none());
        assert_eq!(model.lock().slots[0].last_translation, "previous");
    }

    #[test]
    fn openai_quota_errors_are_not_misreported_as_temporary_rate_limits() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        let errors = ErrorHandler::new();
        let err = r#"OpenAI API error 429 Too Many Requests: {"error":{"message":"Check your quota","type":"insufficient_quota","code":"insufficient_quota"}}"#;
        ResultDispatcher::handle_error(
            &model,
            &mut runtime,
            &errors,
            &Settings::default(),
            0,
            0,
            err.into(),
        );
        let message = &errors.get_all_errors()[0].message;
        assert!(message.contains("insufficient_quota"));
        assert!(message.contains("billing"));
        assert!(message.contains("Automatic retries paused"));
        assert_eq!(model.lock().slots[0].next_tick_at_ms, u64::MAX);
        assert!(!message.contains("Check your quota"));
    }

    #[test]
    fn rate_limit_errors_use_the_configured_retry_delay() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].error_streak = 8;
        let errors = ErrorHandler::new();
        let err = r#"OpenAI API error 429 Too Many Requests: {"error":{"type":"requests","code":"rate_limit_exceeded"}}"#;
        let before = crate::core::utils::now_ms();
        let mut settings = Settings::default();
        settings.realtime.retry_delay_ms = 120_000;
        ResultDispatcher::handle_error(&model, &mut runtime, &errors, &settings, 0, 0, err.into());
        let message = &errors.get_all_errors()[0].message;
        assert!(message.contains("rate_limit_exceeded"));
        assert!(message.contains("120000 ms"));
        assert!(model.lock().slots[0].next_tick_at_ms >= before + 120_000);
        assert_ne!(model.lock().slots[0].next_tick_at_ms, u64::MAX);
    }

    #[test]
    fn error_code_parser_handles_null_codes_without_exposing_provider_text() {
        assert_eq!(
            provider_error_code(
                r#"OpenAI API error 429: {"error":{"code":null,"type":"insufficient_quota"}}"#
            )
            .as_deref(),
            Some("insufficient_quota")
        );
        assert_eq!(
            provider_error_code(r#"429 {"error":{"code":"bad private data","type":"other"}}"#)
                .as_deref(),
            Some("other")
        );
        assert_eq!(provider_error_code("HTTP 429 with no JSON"), None);
        assert!(is_billing_quota_error("project_spend_limit_exceeded"));
        assert!(!is_billing_quota_error("rate_limit_exceeded"));
    }

    #[test]
    fn preview_is_nonterminal_and_old_translation_is_not_reassigned() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        {
            let mut m = model.lock();
            m.slots[0].language_version = 2;
            m.slots[0].last_ocr_text = "old".into();
            m.slots[0].last_translation = "old translation".into();
        }
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        runtime[0].active_task = Some(7);
        runtime[0].active_version = Some(2);
        runtime[0].force_retranslate = true;
        let (tx, rx) = mpsc::channel();
        let tx = WorkerSender::new(tx, 7);
        let errors = ErrorHandler::new();
        let mut settings = Settings::default();
        settings.realtime.capture_interval_override_ms = None;

        tx.send(BgResult::OcrPreview {
            slot_idx: 0,
            language_version: 1,
            ocr_text: "stale".into(),
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &settings);
        assert!(model.lock().slots[0].pending_text.is_empty());
        assert_eq!(runtime[0].active_task, Some(7));

        tx.send(BgResult::OcrPreview {
            slot_idx: 0,
            language_version: 2,
            ocr_text: "new".into(),
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &settings);
        {
            let m = model.lock();
            assert_eq!(m.slots[0].pending_text, "new");
            assert!(m.slots[0].pending_translation);
            assert_eq!(m.slots[0].last_translation, "old translation");
            assert_eq!(m.slots[0].last_ocr_text, "old");
        }
        assert!(runtime[0].busy);
        assert_eq!(runtime[0].active_task, Some(7));

        tx.send(BgResult::StatusUpdate {
            slot_idx: 0,
            language_version: 2,
            phase: WorkerPhase::Translating,
        })
        .unwrap();
        tx.send(BgResult::Done {
            slot_idx: 0,
            language_version: 2,
            ocr_text: "new".into(),
            translated: "new translation".into(),
            frame_hash: 42,
            ocr_lines: vec![],
            trans_lines: vec!["new translation".into()],
            yolo_bubbles: vec![],
            detected_source_lang: None,
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &settings);
        let m = model.lock();
        assert!(m.slots[0].pending_text.is_empty());
        assert!(!m.slots[0].pending_translation);
        assert_eq!(m.slots[0].last_ocr_text, "new");
        assert_eq!(m.slots[0].last_translation, "new translation");
        assert!(!runtime[0].busy);
        assert!(!runtime[0].force_retranslate);
    }

    #[test]
    fn cached_block_preview_uses_new_positions_without_finishing_task() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        model.lock().slots[0].language_version = 2;
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        runtime[0].active_task = Some(7);
        runtime[0].active_version = Some(2);
        let (tx, rx) = mpsc::channel();
        let tx = WorkerSender::new(tx, 7);
        let line = OcrTextLine {
            text: "old words".into(),
            x: 50.0,
            y: 120.0,
            w: 80.0,
            h: 20.0,
            quad: None,
            bubble_idx: None,
        };
        tx.send(BgResult::CachedBlocksPreview {
            slot_idx: 0,
            language_version: 2,
            frame_hash: 123,
            ocr_text: "old words".into(),
            translated: "คำแปลเดิม".into(),
            ocr_lines: vec![line],
            trans_lines: vec!["คำแปลเดิม".into()],
            yolo_bubbles: vec![],
        })
        .unwrap();
        ResultDispatcher::process_results(
            &rx,
            &model,
            &mut runtime,
            &ErrorHandler::new(),
            &Settings::default(),
        );
        let m = model.lock();
        assert_eq!(m.slots[0].last_ocr_lines[0].y, 120.0);
        assert_eq!(m.slots[0].last_trans_lines[0], "คำแปลเดิม");
        assert_eq!(m.slots[0].displayed_frame_hash, 123);
        assert!(runtime[0].busy);
        assert_eq!(runtime[0].active_task, Some(7));
    }

    #[test]
    fn forced_retranslation_waits_for_a_provider_call() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].force_retranslate = true;
        ResultDispatcher::handle_done(
            &model,
            &mut runtime,
            &ErrorHandler::new(),
            &Settings::default(),
            0,
            0,
            "123".into(),
            "123".into(),
            42,
            vec![],
            vec![],
            vec![],
            None,
        );
        assert!(runtime[0].force_retranslate);
    }

    #[test]
    fn stale_ocr_result_releases_only_its_own_worker() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        model.lock().slots[0].language_version = 2;
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        runtime[0].active_version = Some(1);
        runtime[0].active_task = Some(1);
        runtime[0].force_retranslate = true;
        runtime[0].status = "Scanning Text...".into();
        runtime[0].first_unstable_at = 123;
        let (tx, rx) = mpsc::channel();
        let tx = WorkerSender::tracked(tx, 1, runtime[0].diagnostics.clone());
        tx.started();
        tx.captured(std::time::Duration::from_millis(18));
        let errors = ErrorHandler::new();
        tx.send(BgResult::Error {
            slot_idx: 0,
            language_version: 1,
            err: "old engine error".into(),
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &Settings::default());
        assert!(!runtime[0].busy);
        assert!(runtime[0].force_retranslate);
        assert_eq!(runtime[0].status, "Idle");
        assert_eq!(runtime[0].first_unstable_at, 0);
        assert_eq!(runtime[0].error_streak, 0);
        let diagnostic = runtime[0].diagnostics.lock().snapshot();
        assert_eq!(diagnostic.discarded_count, 1);
        let timing = diagnostic.last_completed.unwrap();
        assert!(timing.discarded);
        assert_eq!(timing.capture, Some(std::time::Duration::from_millis(18)));
        assert!(timing.ui_delivery.is_some());

        runtime[0].busy = true;
        runtime[0].active_version = Some(2);
        runtime[0].active_task = Some(2);
        tx.send(BgResult::Unchanged {
            slot_idx: 0,
            language_version: 1,
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &Settings::default());
        assert!(runtime[0].busy);
        assert_eq!(runtime[0].active_version, Some(2));
    }

    #[test]
    fn task_identity_survives_region_removal_and_rejects_removed_work() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        runtime[0].active_task = Some(22);
        runtime[0].active_version = Some(0);
        let (tx, rx) = mpsc::channel();
        let errors = ErrorHandler::new();
        let old = WorkerSender::new(tx.clone(), 11);
        let current = WorkerSender::new(tx, 22);
        old.send(BgResult::Error {
            slot_idx: 0,
            language_version: 0,
            err: "removed".into(),
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &Settings::default());
        assert!(runtime[0].busy);
        assert_eq!(runtime[0].error_streak, 0);
        // The surviving worker was launched for index 1 before index 0 was removed.
        current
            .send(BgResult::Unchanged {
                slot_idx: 1,
                language_version: 0,
            })
            .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &errors, &Settings::default());
        assert!(!runtime[0].busy);
        assert_eq!(runtime[0].active_task, None);
    }

    #[test]
    fn stability_threshold_gt_one_promotes_pending_on_unchanged() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].active_task = Some(1);
        let err_handler = ErrorHandler::new();
        let mut settings = Settings::default();
        settings.realtime.stability_threshold_frames = 2;

        let (tx, rx) = mpsc::channel();
        let tx = WorkerSender::new(tx, 1);
        let line = OcrTextLine {
            text: "Hello".to_string(),
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 25.0,
            quad: None,
            bubble_idx: None,
        };

        tx.send(BgResult::Done {
            slot_idx: 0,
            language_version: 0,
            ocr_text: "Hello".to_string(),
            translated: "สวัสดี".to_string(),
            frame_hash: 12345,
            ocr_lines: vec![line.clone()],
            trans_lines: vec!["สวัสดี".to_string()],
            yolo_bubbles: vec![],
            detected_source_lang: Some("en".to_string()),
        })
        .unwrap();

        ResultDispatcher::process_results(&rx, &model, &mut runtime, &err_handler, &settings);
        // After 1 frame (< threshold 2), translation should be pending, not shown yet.
        assert_eq!(model.lock().slots[0].last_translation, "");
        assert!(runtime[0].pending_result.is_some());

        // Frame 2 hits Unchanged -> promotes pending result immediately.
        runtime[0].active_task = Some(1);
        tx.send(BgResult::Unchanged {
            slot_idx: 0,
            language_version: 0,
        })
        .unwrap();
        ResultDispatcher::process_results(&rx, &model, &mut runtime, &err_handler, &settings);

        let m = model.lock();
        assert_eq!(m.slots[0].last_translation, "สวัสดี");
        assert_eq!(m.slots[0].last_ocr_lines.len(), 1);
        assert!(runtime[0].pending_result.is_none());
        assert_eq!(runtime[0].status, "Ready [EN]");
    }

    #[test]
    fn cache_hit_syncs_persistent_lines_and_ocr_state() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].active_task = Some(1);
        let err_handler = ErrorHandler::new();
        let settings = Settings::default();
        let (tx, rx) = mpsc::channel();
        let tx = WorkerSender::new(tx, 1);

        let new_line = OcrTextLine {
            text: "Cached".to_string(),
            x: 80.0,
            y: 120.0,
            w: 60.0,
            h: 20.0,
            quad: None,
            bubble_idx: None,
        };
        tx.send(BgResult::CacheHit {
            slot_idx: 0,
            language_version: 0,
            ocr_text: "Cached".to_string(),
            translated: "จากแคช".to_string(),
            frame_hash: 99,
            ocr_lines: vec![new_line],
            trans_lines: vec!["จากแคช".to_string()],
            yolo_bubbles: vec![],
            detected_source_lang: Some("ja".to_string()),
        })
        .unwrap();

        ResultDispatcher::process_results(&rx, &model, &mut runtime, &err_handler, &settings);
        assert_eq!(runtime[0].last_stable_ocr_text, "Cached");
        assert_eq!(runtime[0].persistent_ocr_lines.lock()[0].x, 80.0);
        assert_eq!(runtime[0].persistent_trans_lines.lock()[0], "จากแคช");
        assert_eq!(runtime[0].status, "Ready (Cached) [JA]");
    }

    #[test]
    fn completed_and_cached_results_respect_short_capture_interval() {
        let model = Arc::new(Mutex::new(AppModel::new_default()));
        model.lock().slots[0].refresh_ms = 50;
        let mut runtime = vec![SlotRuntimeState::new()];
        let errors = ErrorHandler::new();
        let mut settings = Settings::default();
        settings.realtime.capture_interval_override_ms = None;
        let before = crate::core::utils::now_ms();
        ResultDispatcher::handle_done(
            &model,
            &mut runtime,
            &errors,
            &settings,
            0,
            0,
            "text".into(),
            "translation".into(),
            42,
            vec![],
            vec![],
            vec![],
            None,
        );
        let after = crate::core::utils::now_ms();
        let next = model.lock().slots[0].next_tick_at_ms;
        assert!(next >= before + 50 && next <= after + 50);

        let before = crate::core::utils::now_ms();
        ResultDispatcher::handle_cache_hit(
            &model,
            &mut runtime,
            &errors,
            &settings,
            0,
            0,
            "text".into(),
            "translation".into(),
            42,
            vec![],
            vec![],
            vec![],
            None,
        );
        let after = crate::core::utils::now_ms();
        let next = model.lock().slots[0].next_tick_at_ms;
        assert!(next >= before + 50 && next <= after + 50);
    }

    #[test]
    fn has_layout_shifted_detects_second_line_or_bubble_movement() {
        let l1 = OcrTextLine {
            text: "A".into(),
            x: 10.0,
            y: 10.0,
            w: 40.0,
            h: 20.0,
            ..Default::default()
        };
        let l2 = OcrTextLine {
            text: "B".into(),
            x: 10.0,
            y: 40.0,
            w: 50.0,
            h: 20.0,
            ..Default::default()
        };
        let l2_moved = OcrTextLine {
            text: "B".into(),
            x: 10.0,
            y: 55.0,
            w: 50.0,
            h: 20.0,
            ..Default::default()
        };

        assert!(!ResultDispatcher::has_layout_shifted(
            &[l1.clone(), l2.clone()],
            &[l1.clone(), l2.clone()],
            &[],
            &[]
        ));
        assert!(ResultDispatcher::has_layout_shifted(
            &[l1.clone(), l2.clone()],
            &[l1.clone(), l2_moved],
            &[],
            &[]
        ));
        assert!(ResultDispatcher::has_layout_shifted(
            std::slice::from_ref(&l1),
            std::slice::from_ref(&l1),
            &[],
            &[l2]
        ));
    }
}
