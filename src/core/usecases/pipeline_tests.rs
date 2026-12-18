use super::*;
use crate::core::pipeline_execution_result::WorkerSender;
use crate::core::ports::PlatformServices;
use crate::core::ports::{FrameRgba, OcrTextLine};
use crate::core::settings::{
    ImageProcessingSettings, TextDetectorMode, TextProcessingSettings, ThaiSegmentationMode,
};
use indexmap::IndexMap;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

struct MockCapture(Mutex<Vec<FrameRgba>>);
impl FrameSource for MockCapture {
    fn capture_rect(&self, _rect: Rect, _display_id: u32) -> anyhow::Result<FrameRgba> {
        let mut q = self.0.lock();
        if q.len() > 1 {
            Ok(q.remove(0))
        } else {
            Ok(q[0].clone())
        }
    }
}

struct MockOcr(Mutex<Vec<Vec<OcrTextLine>>>);
impl OcrEngine for MockOcr {
    fn recognize_lines(
        &self,
        _frame: FrameRgba,
        _lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<Vec<OcrTextLine>> {
        let mut q = self.0.lock();
        if q.len() > 1 {
            Ok(q.remove(0))
        } else {
            Ok(q[0].clone())
        }
    }
}

struct HintingOcr(MockOcr);
impl OcrEngine for HintingOcr {
    fn recognize_lines(
        &self,
        frame: FrameRgba,
        hint: Option<&LanguageTag>,
    ) -> anyhow::Result<Vec<OcrTextLine>> {
        self.0.recognize_lines(frame, hint)
    }

    fn recognize_lines_with_scale(
        &self,
        frame: FrameRgba,
        hint: Option<&LanguageTag>,
        _scale: f32,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        Ok((
            self.0.recognize_lines(frame, hint)?,
            Some(LanguageTag("en-US".into())),
        ))
    }
}

struct MockTranslator {
    calls: AtomicUsize,
    seen_inputs: Mutex<Vec<String>>,
    seen_sources: Mutex<Vec<Option<String>>>,
    responses: Mutex<Vec<String>>,
}

struct NativeAutoTranslator(MockTranslator);
impl Translator for NativeAutoTranslator {
    fn supports_source_auto_detection(&self) -> bool {
        true
    }

    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
    ) -> anyhow::Result<String> {
        self.0.translate(text, source, target, context_hint)
    }
}
impl Translator for MockTranslator {
    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        _target: &LanguageTag,
        _context_hint: Option<&str>,
    ) -> anyhow::Result<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen_inputs.lock().push(text.to_string());
        self.seen_sources.lock().push(source.map(|s| s.0.clone()));
        let mut resps = self.responses.lock();
        if resps.len() > 1 {
            Ok(resps.remove(0))
        } else {
            Ok(resps[0].clone())
        }
    }
}

struct MockPlatform;
impl PlatformServices for MockPlatform {
    fn find_window_by_title(&self, _title: &str) -> Option<isize> {
        None
    }
    fn boost_process_priority(&self) {}
    fn segment_thai(&self, text: &str, _mode: ThaiSegmentationMode) -> String {
        text.to_string()
    }
    fn set_window_capture_exclusion(&self, _hwnd: isize, _hide: bool) {}
}

fn mk_frame(seed: u8) -> FrameRgba {
    FrameRgba {
        width: 500,
        height: 600,
        data: Arc::new(vec![seed; 500 * 600 * 4]),
    }
}

fn mk_line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrTextLine {
    OcrTextLine {
        text: text.to_string(),
        x,
        y,
        w,
        h,
        quad: None,
        bubble_idx: None,
    }
}

#[test]
fn text_wait_defers_provider_and_reuses_ocr_for_an_unchanged_frame() {
    use crate::core::text_stability::{TextStability, TextStabilityScope, TextWaitSnapshot};
    struct CountingOcr {
        calls: AtomicUsize,
        inner: MockOcr,
    }
    impl OcrEngine for CountingOcr {
        fn recognize_lines(
            &self,
            frame: FrameRgba,
            lang: Option<&LanguageTag>,
        ) -> anyhow::Result<Vec<OcrTextLine>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.inner.recognize_lines(frame, lang)
        }
    }
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 500.0,
        h: 600.0,
    };
    let capture: Arc<dyn FrameSource> =
        Arc::new(MockCapture(Mutex::new(vec![mk_frame(32), mk_frame(64)])));
    let ocr = Arc::new(CountingOcr {
        calls: AtomicUsize::new(0),
        inner: MockOcr(Mutex::new(vec![
            vec![mk_line("Hel", 10.0, 10.0, 100.0, 20.0)],
            vec![mk_line("Hello there", 10.0, 10.0, 160.0, 20.0)],
        ])),
    });
    let translator = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["translated".into()]),
    });
    let scope = TextStabilityScope {
        rect,
        display_id: 0,
        language_version: 0,
        delay_ms: 500,
        max_wait_ms: 3000,
    };
    let build_context = |snapshot| PipelineContext {
        slot_idx: 0,
        rect,
        display_id: 0,
        source_lang: Some(LanguageTag("en".into())),
        target_lang: LanguageTag("th".into()),
        language_version: 0,
        capture: capture.clone(),
        ocr_engine: ocr.clone(),
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: 0,
        stable_since_ms: 0,
        first_unstable_at: 0,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: false,
        manga_layout: false,
        debounce_timeout_ms: 150,
        max_unstable_wait_ms: 800,
        text_wait: Some(snapshot),
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: None,
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };
    let initial = TextWaitSnapshot {
        scope,
        state: TextStability::default(),
        frame_hash: None,
        ocr: None,
    };
    let BgResult::WaitingTextStable { snapshot, .. } =
        TranslationPipeline::execute_slot(build_context(initial)).unwrap()
    else {
        panic!("partial text must wait")
    };
    assert_eq!(translator.calls.load(Ordering::SeqCst), 0);
    let BgResult::WaitingTextStable { mut snapshot, .. } =
        TranslationPipeline::execute_slot(build_context(snapshot)).unwrap()
    else {
        panic!("changed text must restart the wait")
    };
    assert_eq!(translator.calls.load(Ordering::SeqCst), 0);
    assert_eq!(snapshot.state.text, "Hello there");
    snapshot.state.changed_ms = Some(crate::core::utils::now_ms().saturating_sub(501));
    assert!(matches!(
        TranslationPipeline::execute_slot(build_context(snapshot)).unwrap(),
        BgResult::Done { .. }
    ));
    assert_eq!(ocr.calls.load(Ordering::SeqCst), 2);
    assert_eq!(translator.calls.load(Ordering::SeqCst), 1);
    assert_eq!(translator.seen_inputs.lock()[0], "Hello there");
}

#[test]
fn reviewed_history_replaces_matching_block_without_calling_translator() {
    let source_text = "Reviewed memory pipeline unique sample";
    let frame = mk_frame(67);
    let translator = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["machine result".into()]),
    });
    let build_context = || PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("en".into())),
        target_lang: LanguageTag("th".into()),
        language_version: 0,
        capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
        ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
            source_text,
            10.0,
            10.0,
            250.0,
            20.0,
        )]]))),
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: 0,
        stable_since_ms: 0,
        first_unstable_at: 0,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: false,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };
    assert!(matches!(
        TranslationPipeline::execute_slot(build_context()).unwrap(),
        BgResult::Done { .. }
    ));
    crate::infrastructure::history_recorder::flush_pending().unwrap();
    let history = crate::infrastructure::translation_history::shared().unwrap();
    let entry = history.lock().recent(source_text, 1).pop().unwrap();
    assert!(!entry.approved);
    history
        .lock()
        .review(&entry, "reviewed translation", true)
        .unwrap();
    let cached_context = build_context();
    let frame_cache = cached_context.cache_arc.clone();
    let text_cache = cached_context.text_cache_arc.clone();
    let block_cache = cached_context.block_cache_arc.clone();
    let result = TranslationPipeline::execute_slot(cached_context).unwrap();
    assert!(
        matches!(result, BgResult::Done { translated, .. } if translated == "reviewed translation")
    );
    assert_eq!(translator.calls.load(Ordering::SeqCst), 1);

    // A cache clear must force a new provider call, even when another region
    // has repopulated the caches and an approved history entry still exists.
    let mut forced_context = build_context();
    forced_context.cache_arc = frame_cache;
    forced_context.text_cache_arc = text_cache;
    forced_context.block_cache_arc = block_cache;
    forced_context.force_retranslate = true;
    let result = TranslationPipeline::execute_slot(forced_context).unwrap();
    assert!(matches!(result, BgResult::Done { translated, .. } if translated == "machine result"));
    assert_eq!(translator.calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        history.lock().approved("en", "th", source_text).as_deref(),
        Some("reviewed translation")
    );
}

#[test]
fn rate_limited_ocr_correction_does_not_send_a_second_request() {
    struct LimitedTranslator(AtomicUsize);
    impl Translator for LimitedTranslator {
        fn translate(
            &self,
            _: &str,
            _: Option<&LanguageTag>,
            _: &LanguageTag,
            _: Option<&str>,
        ) -> anyhow::Result<String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok("translated".into())
        }
        fn correct_text(&self, _: &str, _: Option<&LanguageTag>) -> anyhow::Result<String> {
            anyhow::bail!(r#"OpenAI API error 429: {{"error":{{"code":"insufficient_quota"}}}}"#)
        }
    }
    let translator = Arc::new(LimitedTranslator(AtomicUsize::new(0)));
    let frame = mk_frame(42);
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("en".into())),
        target_lang: LanguageTag("th".into()),
        language_version: 0,
        capture: Arc::new(MockCapture(Mutex::new(vec![frame]))),
        ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
            "Hello", 10.0, 10.0, 100.0, 20.0,
        )]]))),
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: 0,
        stable_since_ms: 0,
        first_unstable_at: 0,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: false,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: true,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };
    let error = TranslationPipeline::execute_slot(ctx).unwrap_err();
    assert!(format!("{error:#}").contains("insufficient_quota"));
    assert_eq!(translator.0.load(Ordering::SeqCst), 0);
}

#[test]
fn zero_delay_publishes_ocr_before_the_translation_finishes() {
    struct BlockingTranslator {
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl Translator for BlockingTranslator {
        fn translate(
            &self,
            _: &str,
            _: Option<&LanguageTag>,
            _: &LanguageTag,
            _: Option<&str>,
        ) -> anyhow::Result<String> {
            self.started.send(()).unwrap();
            self.release
                .lock()
                .recv_timeout(std::time::Duration::from_secs(5))?;
            Ok("แปลแล้ว".into())
        }
    }
    let frame = mk_frame(19);
    let (progress_tx, progress_rx) = mpsc::channel();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let translator = Arc::new(BlockingTranslator {
        started: started_tx,
        release: Mutex::new(release_rx),
    });
    let build_context = |debounce_timeout_ms| PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("en".into())),
        target_lang: LanguageTag("th".into()),
        language_version: 1,
        capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
        ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
            "Hello", 10.0, 10.0, 100.0, 20.0,
        )]]))),
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: 0,
        stable_since_ms: 0,
        first_unstable_at: 0,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: false,
        manga_layout: false,
        debounce_timeout_ms,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(progress_tx.clone(), 1),
        wake: Arc::new(|| {}),
    };
    assert!(matches!(
        TranslationPipeline::execute_slot(build_context(150)).unwrap(),
        BgResult::HashChanged { .. }
    ));
    assert!(
        progress_rx.try_recv().is_err(),
        "nonzero delay should wait before OCR"
    );
    let ctx = build_context(0);
    let worker = std::thread::spawn(move || TranslationPipeline::execute_slot(ctx));
    let mut saw_preview = false;
    while !saw_preview {
        let event = progress_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        if let BgResult::OcrPreview { ocr_text, .. } = event.result {
            assert_eq!(ocr_text, "Hello");
            saw_preview = true;
        }
    }
    started_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(
        !worker.is_finished(),
        "OCR must be published before translation completes"
    );
    release_tx.send(()).unwrap();
    assert!(matches!(
        worker.join().unwrap().unwrap(),
        BgResult::Done { .. }
    ));
}

#[test]
fn manga_pipeline_translates_dialogue_as_separate_blocks_with_smart_merge_on() {
    let frame = mk_frame(19);
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![
        mk_line("これ", 100.0, 10.0, 20.0, 80.0),
        mk_line("です", 76.0, 12.0, 20.0, 78.0),
        mk_line("別です", 300.0, 10.0, 20.0, 90.0),
    ]])));
    let translator = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["merged".into(), "first".into(), "second".into()]),
    });
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("ja".into())),
        target_lang: LanguageTag("en".into()),
        language_version: 0,
        capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
        ocr_engine: ocr,
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&frame.data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: true,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![crate::core::settings::GlossaryEntry {
            enabled: true,
            source: "別です".into(),
            target: "OTHER".into(),
            entry_type: crate::core::settings::GlossaryType::CharacterName,
            priority: 0,
        }],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };
    let result = TranslationPipeline::execute_slot(ctx).unwrap();
    let input = translator.seen_inputs.lock()[0].clone();
    assert_eq!(input.lines().count(), 2);
    assert_eq!(translator.calls.load(Ordering::SeqCst), 3);
    assert!(input.lines().any(|line| line == "これです"));
    assert!(input.lines().any(|line| line == "OTHER"));
    assert!(!input.contains("GLOSSARY"));
    match result {
        BgResult::Done {
            ocr_lines,
            trans_lines,
            ..
        } => {
            assert_eq!(ocr_lines.len(), 3);
            assert_eq!(
                trans_lines.iter().filter(|line| !line.is_empty()).count(),
                2
            );
            assert_eq!(trans_lines[0], "first");
            assert_eq!(
                trans_lines
                    .iter()
                    .filter(|line| line.as_str() == "second")
                    .count(),
                1
            );
        }
        _ => panic!("expected a completed translation"),
    }
}

#[test]
fn manga_pipeline_with_merge_off_sends_each_ocr_line_separately() {
    let frame = mk_frame(19);
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![
        mk_line("Hello", 10.0, 10.0, 100.0, 20.0),
        mk_line("world", 10.0, 31.0, 100.0, 20.0),
    ]])));
    let translator = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["first|||second".into()]),
    });
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("en".into())),
        target_lang: LanguageTag("th".into()),
        language_version: 0,
        capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
        ocr_engine: ocr,
        translator: Some(translator.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&frame.data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 100,
        force_retranslate: false,
        smart_merge: false,
        manga_layout: true,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 0,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };
    match TranslationPipeline::execute_slot(ctx).unwrap() {
        BgResult::Done {
            ocr_lines,
            trans_lines,
            ..
        } => {
            assert_eq!(ocr_lines.len(), 2);
            assert_eq!(trans_lines, ["first", "second"]);
        }
        _ => panic!("expected a completed translation"),
    }
    assert_eq!(translator.seen_inputs.lock()[0], "Hello\nworld");
}

#[test]
fn text_cache_and_block_cache_preserve_exact_new_ocr_positions() {
    let capture: Arc<dyn FrameSource> = Arc::new(MockCapture(Mutex::new(vec![
        mk_frame(0),
        mk_frame(96),
        mk_frame(192),
    ])));
    // Frame 1: Block 0 = two close lines ("Hello" + "world"), Block 1 = distant line ("Defense")
    // Frame 2: Same words shifted down (new frame hash & new Y coordinates!)
    // Frame 3: Block 0 moved to (300, 450) + brand new Block 1 ("Magic")
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![
        vec![
            mk_line("Hello", 10.0, 10.0, 120.0, 20.0),
            mk_line("world", 10.0, 32.0, 120.0, 20.0),
            mk_line("Defense", 10.0, 200.0, 120.0, 20.0),
        ],
        vec![
            mk_line("Hello", 10.0, 300.0, 120.0, 20.0),
            mk_line("world", 10.0, 322.0, 120.0, 20.0),
            mk_line("Defense", 10.0, 500.0, 120.0, 20.0),
        ],
        vec![
            mk_line("Hello", 300.0, 450.0, 120.0, 20.0),
            mk_line("world", 300.0, 472.0, 120.0, 20.0),
            mk_line("Magic", 50.0, 60.0, 120.0, 20.0),
        ],
    ])));

    let translator_impl = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec![
            "สวัสดี\nชาวโลก|||ป้องกัน".to_string(),
            "เวทมนตร์".to_string(),
        ]),
    });
    let translator: Option<Arc<dyn Translator + Send + Sync>> = Some(translator_impl.clone());
    let platform: Arc<dyn PlatformServices> = Arc::new(MockPlatform);
    let cache_arc = Arc::new(Mutex::new(TranslationCache::new()));
    let text_cache_arc = Arc::new(Mutex::new(TextTranslationCache::new()));
    let block_cache_arc = Arc::new(Mutex::new(BlockTranslationCache::new()));
    let last_frame_arc = Arc::new(Mutex::new(None));
    let (tx, rx) = mpsc::channel();

    let make_ctx = |prev_hash: u64, stable_hash: u64| PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("en".to_string())),
        target_lang: LanguageTag("th".to_string()),
        language_version: 0,
        capture: capture.clone(),
        ocr_engine: ocr.clone(),
        translator: translator.clone(),
        platform: platform.clone(),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash,
        stable_hash,
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: cache_arc.clone(),
        text_cache_arc: text_cache_arc.clone(),
        block_cache_arc: block_cache_arc.clone(),
        max_cache_entries: 1000,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: true,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 2,
        last_frame_arc: last_frame_arc.clone(),
        status_tx: WorkerSender::new(tx.clone(), 1),
        wake: Arc::new(|| {}),
    };

    // Run Frame 1 (fresh API call)
    let res1 =
        TranslationPipeline::execute_slot(make_ctx(0, smart_hash(&mk_frame(0).data))).unwrap();
    let h1 = match res1 {
        BgResult::Done {
            frame_hash,
            ocr_lines,
            trans_lines,
            ..
        } => {
            assert_eq!(ocr_lines[0].y, 10.0);
            assert_eq!(trans_lines, vec!["สวัสดี\nชาวโลก", "", "ป้องกัน"]);
            frame_hash
        }
        _ => panic!("expected BgResult::Done on frame 1"),
    };
    assert_eq!(translator_impl.calls.load(Ordering::SeqCst), 1);

    // Run Frame 2 (same text moved down; hits full-text cache without API call & preserves new boxes!)
    let res2 =
        TranslationPipeline::execute_slot(make_ctx(h1, smart_hash(&mk_frame(96).data))).unwrap();
    let h2 = match res2 {
        BgResult::Done {
            frame_hash,
            ocr_lines,
            trans_lines,
            ..
        } => {
            assert_eq!(ocr_lines[0].y, 300.0);
            assert_eq!(ocr_lines[1].y, 322.0);
            assert_eq!(ocr_lines[2].y, 500.0);
            assert_eq!(trans_lines, vec!["สวัสดี\nชาวโลก", "", "ป้องกัน"]);
            frame_hash
        }
        _ => panic!("expected BgResult::Done on frame 2"),
    };
    assert_eq!(translator_impl.calls.load(Ordering::SeqCst), 1);

    // Run Frame 3 ("Magic" at top (50, 60) + "Hello world" moved to bottom (300, 450))
    // `build_blocks` sorts top-to-bottom: Block 0 = "Magic", Block 1 = "Hello world" (reused from block cache!).
    while rx.try_recv().is_ok() {}
    let res3 =
        TranslationPipeline::execute_slot(make_ctx(h2, smart_hash(&mk_frame(192).data))).unwrap();
    let preview = rx
        .try_iter()
        .find_map(|message| match message.result {
            BgResult::CachedBlocksPreview {
                ocr_lines,
                trans_lines,
                ..
            } => Some((ocr_lines, trans_lines)),
            _ => None,
        })
        .expect("cached manga blocks should be displayed while new text translates");
    assert_eq!(preview.0.len(), 2);
    assert_eq!(preview.0[0].x, 300.0);
    assert_eq!(preview.0[0].y, 450.0);
    assert_eq!(preview.1, vec!["สวัสดี\nชาวโลก", ""]);
    match res3 {
        BgResult::Done {
            ocr_lines,
            trans_lines,
            ..
        } => {
            assert_eq!(ocr_lines[0].x, 50.0);
            assert_eq!(ocr_lines[0].y, 60.0);
            assert_eq!(ocr_lines[1].x, 300.0);
            assert_eq!(ocr_lines[1].y, 450.0);
            assert_eq!(ocr_lines[2].y, 472.0);
            // Reused block is placed on lines 1..2 ("Hello world" -> (300, 450)), "เวทมนตร์" on line 0!
            assert_eq!(trans_lines, vec!["เวทมนตร์", "สวัสดี\nชาวโลก", ""]);
        }
        _ => panic!("expected BgResult::Done on frame 3"),
    }
    assert_eq!(translator_impl.calls.load(Ordering::SeqCst), 2);
    assert_eq!(translator_impl.seen_inputs.lock()[1], "Magic");
}

#[test]
fn auto_detect_source_language_forwards_detected_lang_to_translator_and_result() {
    let capture: Arc<dyn FrameSource> = Arc::new(MockCapture(Mutex::new(vec![mk_frame(9)])));
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
        "こんにちは世界",
        10.0,
        10.0,
        150.0,
        30.0,
    )]])));
    let translator_impl = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["สวัสดีโลก".to_string()]),
    });
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: None, // Auto Detect!
        target_lang: LanguageTag("th".to_string()),
        language_version: 0,
        capture,
        ocr_engine: ocr,
        translator: Some(translator_impl.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&mk_frame(9).data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 1000,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 2,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };

    let res = TranslationPipeline::execute_slot(ctx).unwrap();
    match res {
        BgResult::Done {
            detected_source_lang,
            ..
        } => {
            assert_eq!(detected_source_lang.as_deref(), Some("ja"));
        }
        _ => panic!("expected BgResult::Done"),
    }
    assert_eq!(
        translator_impl.seen_sources.lock()[0].as_deref(),
        Some("ja")
    );
}

#[test]
fn ambiguous_ocr_text_does_not_force_the_ocr_pack_language() {
    let capture: Arc<dyn FrameSource> = Arc::new(MockCapture(Mutex::new(vec![mk_frame(9)])));
    let ocr: Arc<dyn OcrEngine> = Arc::new(HintingOcr(MockOcr(Mutex::new(vec![vec![mk_line(
        "XQZ", 10.0, 10.0, 150.0, 30.0,
    )]]))));
    let translator_impl = Arc::new(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["สวัสดีโลก".to_string()]),
    });
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: None, // Auto Detect!
        target_lang: LanguageTag("th".to_string()),
        language_version: 0,
        capture,
        ocr_engine: ocr,
        translator: Some(translator_impl.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&mk_frame(9).data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 1000,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 2,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };

    let res = TranslationPipeline::execute_slot(ctx).unwrap();
    match res {
        BgResult::Done {
            detected_source_lang,
            ..
        } => {
            assert_eq!(detected_source_lang, None);
        }
        _ => panic!("expected BgResult::Done"),
    }
    assert_eq!(translator_impl.seen_sources.lock()[0].as_deref(), None);
}

#[test]
fn native_auto_provider_handles_detected_language_even_when_it_matches_target() {
    let capture: Arc<dyn FrameSource> = Arc::new(MockCapture(Mutex::new(vec![mk_frame(9)])));
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
        "こんにちは世界",
        10.0,
        10.0,
        150.0,
        30.0,
    )]])));
    let translator_impl = Arc::new(NativeAutoTranslator(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["สวัสดีโลก".to_string()]),
    }));
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: None, // Auto Detect!
        target_lang: LanguageTag("ja".to_string()),
        language_version: 0,
        capture,
        ocr_engine: ocr,
        translator: Some(translator_impl.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&mk_frame(9).data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 1000,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 2,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };

    let res = TranslationPipeline::execute_slot(ctx).unwrap();
    match res {
        BgResult::Done {
            detected_source_lang,
            ..
        } => {
            assert_eq!(detected_source_lang.as_deref(), Some("ja"));
        }
        _ => panic!("expected BgResult::Done"),
    }
    assert_eq!(translator_impl.0.calls.load(Ordering::SeqCst), 1);
    assert_eq!(translator_impl.0.seen_sources.lock()[0].as_deref(), None);
}

#[test]
fn native_auto_provider_respects_explicit_source_language() {
    let capture: Arc<dyn FrameSource> = Arc::new(MockCapture(Mutex::new(vec![mk_frame(9)])));
    let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(
        "こんにちは世界",
        10.0,
        10.0,
        150.0,
        30.0,
    )]])));
    let translator_impl = Arc::new(NativeAutoTranslator(MockTranslator {
        calls: AtomicUsize::new(0),
        seen_inputs: Mutex::new(Vec::new()),
        seen_sources: Mutex::new(Vec::new()),
        responses: Mutex::new(vec!["สวัสดีโลก".to_string()]),
    }));
    let ctx = PipelineContext {
        slot_idx: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 500.0,
            h: 600.0,
        },
        display_id: 0,
        source_lang: Some(LanguageTag("ja".to_string())),
        target_lang: LanguageTag("th".to_string()),
        language_version: 0,
        capture,
        ocr_engine: ocr,
        translator: Some(translator_impl.clone()),
        platform: Arc::new(MockPlatform),
        yolo_detector: None,
        text_detector_mode: TextDetectorMode::None,
        prev_hash: 0,
        stable_hash: smart_hash(&mk_frame(9).data),
        stable_since_ms: 1,
        first_unstable_at: 1,
        cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
        text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
        block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())),
        max_cache_entries: 1000,
        force_retranslate: false,
        smart_merge: true,
        manga_layout: false,
        debounce_timeout_ms: 0,
        max_unstable_wait_ms: 800,
        text_wait: None,
        img_proc_cfg: ImageProcessingSettings::default(),
        txt_proc_cfg: TextProcessingSettings::default(),
        regex_rules: vec![],
        glossary_entries: vec![],
        jp_merge_vertical: false,
        th_segmentation: ThaiSegmentationMode::Standard,
        enable_batching: true,
        enable_llm_ocr_correction: false,
        history: Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
        history_recording_token: crate::infrastructure::history_recorder::recording_token(),
        context_segments: vec![],
        contextual_translation: false,
        context_window_size: 2,
        last_frame_arc: Arc::new(Mutex::new(None)),
        status_tx: WorkerSender::new(mpsc::channel().0, 1),
        wake: Arc::new(|| {}),
    };

    let res = TranslationPipeline::execute_slot(ctx).unwrap();
    match res {
        BgResult::Done {
            detected_source_lang,
            ..
        } => {
            assert_eq!(detected_source_lang, None);
        }
        _ => panic!("expected BgResult::Done"),
    }
    assert_eq!(translator_impl.0.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        translator_impl.0.seen_sources.lock()[0].as_deref(),
        Some("ja")
    );
}

#[test]
fn test_enforce_cache_limit_under_limit() {
    let cache = Arc::new(Mutex::new(IndexMap::new()));
    {
        let mut guard = cache.lock();
        guard.insert("key1", "val1");
        guard.insert("key2", "val2");
        crate::core::utils::enforce_cache_limit(&mut guard, 5);
    }
    let guard = cache.lock();
    assert_eq!(guard.len(), 2);
    assert_eq!(guard.get("key1"), Some(&"val1"));
    assert_eq!(guard.get("key2"), Some(&"val2"));
}

#[test]
fn test_enforce_cache_limit_fifo_eviction() {
    let cache = Arc::new(Mutex::new(IndexMap::new()));
    {
        let mut guard = cache.lock();
        // Insert 5 elements
        guard.insert("key1", "val1"); // Oldest
        guard.insert("key2", "val2");
        guard.insert("key3", "val3");
        guard.insert("key4", "val4");
        guard.insert("key5", "val5"); // Newest

        // Enforce limit of 3. It should evict 5 - 3 + 1 = 3 entries (key1, key2, key3).
        crate::core::utils::enforce_cache_limit(&mut guard, 3);
    }

    let guard = cache.lock();
    assert_eq!(guard.len(), 2); // 3 entries evicted, leaving 2

    // key1, key2, key3 should be evicted
    assert_eq!(guard.get("key1"), None);
    assert_eq!(guard.get("key2"), None);
    assert_eq!(guard.get("key3"), None);

    // key4, key5 should remain
    assert_eq!(guard.get("key4"), Some(&"val4"));
    assert_eq!(guard.get("key5"), Some(&"val5"));
}
