use crate::core::{
    pipeline_execution_result::{BgResult, WorkerMessage, WorkerSender},
    ports::{BubbleDetector, FrameSource, OcrEngine, TranslationHistory, Translator},
    region_slot_state::AppModel,
    region_slot_state::SlotRuntimeState,
    types::{BlockTranslationCache, TextTranslationCache, TranslationCache},
    usecases::pipeline::TranslationPipeline,
};
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};

/// Report a long-running operation without starting a second one for the same slot.
const BUSY_TIMEOUT_MS: u64 = 20_000;

pub struct BackgroundCoordinator {
    pub bg_tx: mpsc::Sender<WorkerMessage>,
    pub bg_rx: mpsc::Receiver<WorkerMessage>,
    next_task: std::sync::atomic::AtomicU64,
    next_slot: std::sync::atomic::AtomicUsize,
    in_flight: Arc<std::sync::atomic::AtomicUsize>,
    pool: Mutex<threadpool::ThreadPool>,
    yolo_bubble: Arc<Mutex<Option<Arc<dyn BubbleDetector>>>>,
    detector_factory:
        Arc<dyn Fn(&crate::core::settings::Settings) -> Arc<dyn BubbleDetector> + Send + Sync>,
    history: Arc<dyn TranslationHistory>,
}

impl BackgroundCoordinator {
    pub fn new(
        detector_factory: Arc<
            dyn Fn(&crate::core::settings::Settings) -> Arc<dyn BubbleDetector> + Send + Sync,
        >,
        history: Arc<dyn TranslationHistory>,
    ) -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let pool = Mutex::new(threadpool::ThreadPool::new(4)); // Default 4 worker threads
        let yolo_bubble = Arc::new(Mutex::new(None));
        Self {
            bg_tx,
            bg_rx,
            next_task: std::sync::atomic::AtomicU64::new(1),
            next_slot: std::sync::atomic::AtomicUsize::new(0),
            in_flight: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            pool,
            yolo_bubble,
            detector_factory,
            history,
        }
    }

    pub fn invalidate_detectors(&self) {
        *self.yolo_bubble.lock() = None;
    }

    pub fn has_capacity(&self, settings: &crate::core::settings::Settings) -> bool {
        let in_flight = self.in_flight.load(std::sync::atomic::Ordering::Acquire);
        let max = settings.perf.worker_threads.max(1).saturating_mul(2);
        in_flight < max && (settings.perf.parallel_ocr || in_flight == 0)
    }

    #[allow(clippy::too_many_arguments, clippy::ptr_arg)]
    pub fn tick(
        &self,
        model_arc: &Arc<Mutex<AppModel>>,
        slots_runtime: &mut Vec<SlotRuntimeState>,
        capture: &Arc<dyn FrameSource>,
        ocr_engine: &Arc<dyn OcrEngine>,
        translator: &Option<Arc<dyn Translator + Send + Sync>>,
        translation_cache: &Arc<Mutex<TranslationCache>>,
        text_translation_cache: &Arc<Mutex<TextTranslationCache>>,
        block_translation_cache: &Arc<Mutex<BlockTranslationCache>>,
        settings: &crate::core::settings::Settings,
        platform: &Arc<dyn crate::core::ports::PlatformServices>,
        wake: crate::core::pipeline_execution_result::RepaintCallback,
    ) {
        // Dynamically apply user-configured worker thread counts
        self.pool
            .lock()
            .set_num_threads(settings.perf.worker_threads.max(1));

        let now = crate::core::utils::now_ms();
        let snapshot = { model_arc.lock().clone() };
        if !snapshot.running {
            return;
        }

        let yolo_detector =
            if settings.text_detector != crate::core::settings::TextDetectorMode::None {
                let mut guard = self.yolo_bubble.lock();
                if guard.is_none() {
                    *guard = Some((self.detector_factory)(settings));
                }
                guard.clone()
            } else {
                None
            };

        let parallel_ocr = settings.perf.parallel_ocr;
        let count = snapshot.slots.len();
        if count == 0 {
            return;
        }
        // Rotate the first slot so a busy set of regions cannot starve later ones.
        let first = self
            .next_slot
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % count;
        let max_in_flight = settings.perf.worker_threads.max(1).saturating_mul(2);

        for offset in 0..count {
            let i = (first + offset) % count;
            let slot = &snapshot.slots[i];
            if !slot.enabled || slot.rect.is_none() {
                continue;
            }

            while slots_runtime.len() <= i {
                slots_runtime.push(SlotRuntimeState::new());
            }

            // Language change detection logic
            let cur_src = slot.source_lang.as_ref().map(|l| l.0.clone());
            let cur_tgt = slot.target_lang.0.clone();
            let lang_changed = slots_runtime[i].last_langs != (cur_src.clone(), cur_tgt.clone());
            let model_changed = slots_runtime[i].last_ppocr_model != Some(settings.ppocr_model);

            if lang_changed || model_changed {
                slots_runtime[i].last_langs = (cur_src, cur_tgt);
                slots_runtime[i].last_ppocr_model = Some(settings.ppocr_model);
                slots_runtime[i].last_hash = 0;
                slots_runtime[i].text_stability = None;
                slots_runtime[i].last_detected_source_lang = None;
                slots_runtime[i].recent_translations.clear();
                translation_cache.lock().clear();
                text_translation_cache.lock().clear();
                block_translation_cache.lock().clear();

                let mut model = model_arc.lock();
                if let Some(m_slot) = model.slots.get_mut(i) {
                    m_slot.language_version = m_slot.language_version.wrapping_add(1);
                    m_slot.last_trans_lines.clear();
                    m_slot.last_ocr_lines.clear();
                    m_slot.last_translation.clear();
                    m_slot.last_ocr_text.clear();
                    m_slot.pending_text.clear();
                    m_slot.pending_translation = false;
                    m_slot.next_tick_at_ms = 0;
                    m_slot.stable_hash = 0;
                    m_slot.stable_since_ms = 0;
                }
                slots_runtime[i].last_hash = 1;
                continue;
            }

            // A blocking native OCR call cannot be cancelled safely. Keep its slot
            // occupied until it really finishes, rather than accumulating retries.
            if slots_runtime[i].busy && slots_runtime[i].busy_since_ms > 0 {
                let busy_duration = now.saturating_sub(slots_runtime[i].busy_since_ms);
                if busy_duration > BUSY_TIMEOUT_MS && !slots_runtime[i].busy_timeout_reported {
                    let stage = slots_runtime[i].status.clone();
                    tracing::warn!(
                        slot = i,
                        busy_duration_ms = busy_duration,
                        stage = %stage,
                        "Slot is still processing; waiting for the existing task"
                    );
                    slots_runtime[i].status = if stage.is_empty() {
                        "Still processing…".to_string()
                    } else {
                        format!("Still processing… ({stage})")
                    };
                    slots_runtime[i].busy_timeout_reported = true;
                }
            }

            let in_flight = self.in_flight.load(std::sync::atomic::Ordering::Acquire);
            if slots_runtime[i].busy
                || now < slot.next_tick_at_ms
                || in_flight >= max_in_flight
                || (!parallel_ocr && in_flight != 0)
            {
                continue;
            }

            slots_runtime[i].busy = true;
            slots_runtime[i].busy_since_ms = now; // record when busy started
            slots_runtime[i].busy_timeout_reported = false;
            slots_runtime[i].active_version = Some(slot.language_version);
            let task_id = self
                .next_task
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            slots_runtime[i].active_task = Some(task_id);
            slots_runtime[i].processing = false;
            slots_runtime[i].retranslation_started = false;
            {
                let mut m = model_arc.lock();
                if let Some(s) = m.slots.get_mut(i) {
                    s.next_tick_at_ms = u64::MAX;
                }
            }

            let text_wait = if settings.realtime.wait_for_stable_text {
                let scope = crate::core::text_stability::TextStabilityScope {
                    rect: slot.rect.unwrap(),
                    display_id: slot.display_id,
                    language_version: slot.language_version,
                    delay_ms: settings.realtime.text_stability_delay_ms,
                    max_wait_ms: settings.realtime.text_stability_max_wait_ms,
                };
                Some(
                    slots_runtime[i]
                        .text_stability
                        .clone()
                        .filter(|snapshot| snapshot.scope == scope)
                        .unwrap_or_else(|| crate::core::text_stability::TextWaitSnapshot {
                            scope,
                            state: Default::default(),
                            frame_hash: None,
                            ocr: None,
                        }),
                )
            } else {
                slots_runtime[i].text_stability = None;
                None
            };
            let task = SlotTask {
                context: crate::core::usecases::pipeline::PipelineContext {
                    slot_idx: i,
                    rect: slot.rect.unwrap(),
                    display_id: slot.display_id,
                    source_lang: slot.source_lang.clone(),
                    target_lang: slot.target_lang.clone(),
                    language_version: slot.language_version,
                    capture: capture.clone(),
                    ocr_engine: ocr_engine.clone(),
                    translator: translator.clone(),
                    platform: platform.clone(),
                    yolo_detector: yolo_detector.clone(),
                    text_detector_mode: settings.text_detector,
                    prev_hash: slots_runtime[i].last_hash,
                    stable_hash: slot.stable_hash,
                    stable_since_ms: slot.stable_since_ms,
                    first_unstable_at: slots_runtime[i].first_unstable_at,
                    cache_arc: translation_cache.clone(),
                    text_cache_arc: text_translation_cache.clone(),
                    block_cache_arc: block_translation_cache.clone(),
                    max_cache_entries: settings.perf.max_cache_entries,
                    force_retranslate: slots_runtime[i].force_retranslate,
                    smart_merge: settings.smart_merge_enabled(),
                    manga_layout: settings.ocr_mode == crate::core::settings::OcrMode::Manga,
                    debounce_timeout_ms: settings.realtime.debounce_timeout_ms,
                    max_unstable_wait_ms: settings.realtime.max_unstable_wait_ms,
                    text_wait,
                    img_proc_cfg: settings.img_proc.clone(),
                    txt_proc_cfg: settings.txt_proc.clone(),
                    regex_rules: settings.regex_rules.clone(),
                    glossary_entries: settings.glossary_entries.clone(),
                    jp_merge_vertical: settings.txt_proc.jp_merge_vertical,
                    th_segmentation: settings.txt_proc.th_segmentation,
                    enable_batching: settings.perf.enable_batching,
                    history: self.history.clone(),
                    history_recording_token: self.history.recording_token(),
                    enable_llm_ocr_correction: settings.enable_llm_ocr_correction
                        && !matches!(
                            settings.provider,
                            crate::core::settings::TranslationProvider::Google
                                | crate::core::settings::TranslationProvider::DeepL
                        ),
                    context_segments: slots_runtime[i]
                        .recent_translations
                        .iter()
                        .cloned()
                        .collect(),
                    contextual_translation: settings.trans_behavior.contextual_translation,
                    context_window_size: settings.realtime.context_window_size,
                    last_frame_arc: slots_runtime[i].last_frame.clone(),
                    status_tx: WorkerSender::tracked(
                        self.bg_tx.clone(),
                        task_id,
                        slots_runtime[i].diagnostics.clone(),
                    ),
                    wake: wake.clone(),
                },
            };

            let in_flight = self.in_flight.clone();
            in_flight.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            let queued_at = std::time::Instant::now();
            self.pool.lock().execute(move || {
                let queue_ms = queued_at.elapsed().as_secs_f64() * 1000.0;
                let started = std::time::Instant::now();
                let wake = task.context.wake.clone();
                task.run();
                tracing::debug!(
                    slot = i,
                    queue_ms,
                    processing_ms = started.elapsed().as_secs_f64() * 1000.0,
                    "Region background task completed"
                );
                in_flight.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
                wake();
            });
        }
    }
}

pub struct SlotTask {
    pub context: crate::core::usecases::pipeline::PipelineContext,
}

impl SlotTask {
    pub fn run(self) {
        let tx = self.context.status_tx.clone();
        tx.started();
        let wake_worker = self.context.wake.clone();
        let slot_idx = self.context.slot_idx;
        let language_version = self.context.language_version;

        let tx_for_panic = tx.clone();
        let wake_for_panic = wake_worker.clone();

        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let tx_inner = tx.clone();
            let result = TranslationPipeline::execute_slot(self.context);

            match result {
                Ok(res) => {
                    let _ = tx_inner.send(res);
                    wake_worker();
                }
                Err(e) => {
                    let _ = tx_inner.send(BgResult::Error {
                        slot_idx,
                        language_version,
                        err: format!("{e:#}").into(),
                    });
                    wake_worker();
                }
            }
        }));

        if let Err(payload) = res {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic");
            let _ = tx_for_panic.send(BgResult::Error {
                slot_idx,
                language_version,
                err: format!("Background task failed: {message}").into(),
            });
            wake_for_panic();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ports::{FrameRgba, OcrTextLine};
    use crate::core::settings::{Settings, TextDetectorMode, ThaiSegmentationMode};
    use crate::core::types::{LanguageTag, Rect};
    use parking_lot::Condvar;

    struct BlockedCapture(Arc<(Mutex<bool>, Condvar)>);
    impl FrameSource for BlockedCapture {
        fn capture_rect(&self, _: Rect, _: u32) -> anyhow::Result<FrameRgba> {
            let (lock, ready) = &*self.0;
            let mut released = lock.lock();
            while !*released {
                ready.wait(&mut released);
            }
            Ok(FrameRgba {
                width: 1,
                height: 1,
                data: Arc::new(vec![255; 4]),
            })
        }
    }
    struct EmptyOcr;
    impl OcrEngine for EmptyOcr {
        fn recognize_lines(
            &self,
            _: FrameRgba,
            _: Option<&LanguageTag>,
        ) -> anyhow::Result<Vec<OcrTextLine>> {
            Ok(vec![])
        }
    }
    struct TestPlatform;
    impl crate::core::ports::PlatformServices for TestPlatform {
        fn find_window_by_title(&self, _: &str) -> Option<isize> {
            None
        }
        fn boost_process_priority(&self) {}
        fn segment_thai(&self, text: &str, _: ThaiSegmentationMode) -> String {
            text.to_owned()
        }
        fn set_window_capture_exclusion(&self, _: isize, _: bool) {}
    }

    fn scheduled_count(parallel: bool, workers: usize) -> usize {
        let coordinator = BackgroundCoordinator::new(
            Arc::new(|_| panic!("detector not expected")),
            Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        );
        let mut model = AppModel::new_default();
        model.running = true;
        for _ in 1..5 {
            model.add_slot();
        }
        for slot in &mut model.slots {
            slot.enabled = true;
            slot.rect = Some(Rect {
                x: 0.0,
                y: 0.0,
                w: 32.0,
                h: 24.0,
            });
        }
        let model = Arc::new(Mutex::new(model));
        let mut settings = Settings::default();
        settings.perf.parallel_ocr = parallel;
        settings.perf.worker_threads = workers;
        settings.text_detector = TextDetectorMode::None;
        let mut runtime: Vec<_> = (0..5)
            .map(|_| {
                let mut state = SlotRuntimeState::new();
                state.last_langs = (None, "en".into());
                state.last_ppocr_model = Some(settings.ppocr_model);
                state
            })
            .collect();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let capture: Arc<dyn FrameSource> = Arc::new(BlockedCapture(gate.clone()));
        let ocr: Arc<dyn OcrEngine> = Arc::new(EmptyOcr);
        let platform: Arc<dyn crate::core::ports::PlatformServices> = Arc::new(TestPlatform);
        coordinator.tick(
            &model,
            &mut runtime,
            &capture,
            &ocr,
            &None,
            &Arc::new(Mutex::new(Default::default())),
            &Arc::new(Mutex::new(Default::default())),
            &Arc::new(Mutex::new(Default::default())),
            &settings,
            &platform,
            Arc::new(|| {}),
        );
        let count = runtime.iter().filter(|state| state.busy).count();
        *gate.0.lock() = true;
        gate.1.notify_all();
        count
    }

    #[test]
    fn serial_mode_starts_only_one_region_per_tick() {
        assert_eq!(scheduled_count(false, 4), 1);
    }

    #[test]
    fn parallel_mode_bounds_running_and_queued_work() {
        assert_eq!(scheduled_count(true, 1), 2);
    }
}
