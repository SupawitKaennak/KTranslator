# Design Spec: Performance Tuning Cleanup, Cache-Overlay Alignment Fix, and True Source Language Auto-Detection

**Date:** 2026-11-29
**Status:** Approved by user

---

## Overview

This specification covers three interrelated improvements to KTranslator:
1. **Performance Tuning Cleanup & `GpuBackend::Auto` Removal**: Remove the misleading `Auto-Detect` GPU option, audit and remove redundant/non-functional settings (`memory_cleanup_interval_secs`, duplicate `stability_threshold_frames`), and wire every remaining setting so it genuinely takes effect with hot-reload.
2. **Cache & Overlay Position Alignment Fix**: Fix bugs in `TextTranslationCache`, `TranslationCache`, and `ResultDispatcher` that cause previously cached translations to appear over wrong OCR bounding boxes or fail to track layout shifts.
3. **True Source Language Auto-Detection**: Replace `WindowsOcr`'s dependence on keyboard input layout (`CurrentInputMethodLanguageTag`) with multi-language probing + script/text language detection (`core::language_detector`) and surface detected source languages to translators and the UI.

---

## 1. Performance Tuning Cleanup & `GpuBackend::Auto` Removal

### 1.1 Removing `GpuBackend::Auto`
- Remove `GpuBackend::Auto` from `src/infrastructure/settings/performance.rs`, `src/user_interface/components/settings_ui/performance_tuning_tab.rs`, `src/adapters/ocr/onnx_inference_engine.rs`, and `src/adapters/ocr/builtin_paddle_ocr_adapter.rs`.
- Change `GpuBackend` default to `GpuBackend::DirectMl` (works out-of-the-box on NVIDIA, AMD, and Intel GPUs on Windows).
- Add a custom serde deserializer on `PerformanceSettings.gpu_backend` (`#[serde(deserialize_with = "deserialize_gpu_backend")]`) so legacy `settings.json` containing `"Auto"` migrates transparently to `GpuBackend::DirectMl` instead of failing settings deserialization.
- On systems whose `hardware_detector::get_hardware_info()` does not report an NVIDIA GPU, omit `Cuda` and `TensorRt` options from the Performance Tuning dropdown (and normalize away NVIDIA-only backends cleanly).
- In `BuiltinPaddleOcr::ensure_pipeline`, map `GpuBackend::TensorRt` to `OrtExecutionProvider::TensorRT` (`device_id: Some(0)`, `max_workspace_size: vram_bytes`, remaining fields `None`), `GpuBackend::Cuda` to `OrtExecutionProvider::CUDA`, `GpuBackend::DirectMl` to `OrtExecutionProvider::DirectML`, and `GpuBackend::Cpu` to `OrtExecutionProvider::CPU`. Keep CPU fallback at the end of `execution_providers` for non-CPU modes so ONNX sessions do not crash if a proprietary EP DLL is absent.

### 1.2 Cleaning & Fixing `Performance Tuning` Settings
- **Remove `memory_cleanup_interval_secs`** from `PerformanceSettings`, `PerformanceSettings::apply_preset`, `PerformanceTuning` UI, and the periodic timer in `App::tick_background` (`application.rs`). `#[serde(default)]` on `PerformanceSettings` will ignore legacy fields in existing `settings.json`. Cache eviction happens deterministically on insert via `enforce_cache_limit`.
- **Cache Status + Clear Cache Action in UI**: Display live `(translation_cache.len(), text_translation_cache.len())` and a **Clear Cache** button in `performance_tuning_tab.rs` triggering the same clean reset used by the main toolbar button (`App::clear_all_caches()`).
- **Remove Duplicate `stability_threshold_frames`**: Remove the duplicate `Frame Stability Threshold` slider from `src/user_interface/components/settings_ui/general_tab.rs` (keeping `Subtitle Persistence` in General and keeping both `Debounce Delay` and `Frame Stability Threshold` together in Performance Tuning).
- **Unlock Sliders + Real Differentiated Presets**:
  - Stop locking sliders behind `PerformancePreset::Custom` and remove `enforce_preset_locks()`.
  - `PerformanceSettings::default()` matches `Balanced` (`worker_threads = 4.min(hw_threads)`, `gpu_backend = DirectMl`, `parallel_ocr = true`, `enable_batching = true`, `max_cache_entries = 5000`, `vram_limit_mb = 0`).
  - Clicking `Eco` / `Balanced` / `Performance` / `Ultra` calls `PerformanceSettings::apply_preset(preset, &mut settings.realtime)` which updates both `perf` AND `realtime.debounce_timeout_ms`:
    - `Eco`: `worker_threads = 2.min(cpu_threads)`, `parallel_ocr = false`, `enable_batching = true`, `max_cache_entries = 1000`, `vram_limit_mb = 1024`, `debounce_timeout_ms = 300`
    - `Balanced`: `worker_threads = 4.min(cpu_threads)`, `parallel_ocr = true`, `enable_batching = true`, `max_cache_entries = 5000`, `vram_limit_mb = 0`, `debounce_timeout_ms = 150`
    - `Performance`: `worker_threads = 8.min(cpu_threads)`, `parallel_ocr = true`, `enable_batching = true`, `max_cache_entries = 20000`, `vram_limit_mb = 0`, `debounce_timeout_ms = 100`
    - `Ultra`: `worker_threads = cpu_threads.max(1)`, `parallel_ocr = true`, `enable_batching = true`, `max_cache_entries = 50000`, `vram_limit_mb = 0`, `debounce_timeout_ms = 50`
  - Editing any slider or checkbox manually sets `perf.preset = PerformancePreset::Custom`.
- **Wire `vram_limit_mb` Hot-Reload & UI Scope**:
  - In `App::apply_settings_update`, include `updated.perf.vram_limit_mb != self.settings.perf.vram_limit_mb || updated.perf.worker_threads != self.settings.perf.worker_threads` in `rebuild_ocr` and `coordinator.invalidate_detectors()`.
  - In `performance_tuning_tab.rs`, enable `VRAM Limit` only when `perf.gpu_backend == GpuBackend::Cuda` (and display `(CUDA only)` hint when disabled so the UI does not mislead DirectML/CPU users). In `onnx_inference_engine.rs`, pass `max_workspace_size` when `vram_limit_mb > 0` for `TensorRT` too? No — TensorRT workspace isn't total VRAM limit; keep CUDA `with_memory_limit` exact and label clearly as `(CUDA only)`.
- **Wire `worker_threads` into ONNX Intra-Op Threads**:
  - Cap `worker_threads` slider to `1..=hw.cpu_threads.max(1)`.
  - Pass `intra_threads` (`settings.perf.worker_threads`) to `OnnxEngine::create_session` (via `.with_intra_threads(intra_threads.max(1))`) and `BuiltinPaddleOcr` (`ort_config.intra_threads = Some(self.worker_threads.max(1))`), propagated from `OcrAdapterFactory`, `BackgroundCoordinator`, `OnnxMangaRecognizer`, `YoloBubbleDetector`, and `CraftTextDetector`.
- **Fix `stability_threshold_frames > 1` on Static Screens**:
  - Add `pending_result: Option<PendingStableResult>` to `SlotRuntimeState` (`region_slot_state.rs`).
  - When `ResultDispatcher::handle_done` computes `identical_frames_count < realtime.stability_threshold_frames`, store the latest finished result (`ocr_text`, `translated`, `frame_hash`, `ocr_lines`, `trans_lines`, `yolo_bubbles`, `detected_source_lang`) in `runtime.pending_result`.
  - In `handle_unchanged`, increment `identical_frames_count`, and once `identical_frames_count >= settings.realtime.stability_threshold_frames` and `runtime.pending_result.take()` is `Some(pending)`, promote it into `slot`, `persistent_*`, and `translation_cache`.

---

## 2. Cache & Overlay Alignment Fix

### 2.1 Root Causes Eliminated
1. `pipeline.rs` previously cached a single `\n`-joined string and reconstructed `trans_lines` on hit via `.split('\n')` or re-running `build_trans_lines(&cached_trans)`, losing block-continuation empty entries (`""`), double-applying post-processing, and misaligning multi-line bubbles.
2. `background_result_dispatcher.rs` checked only `ocr_lines.first()` in `positions_shifted`, and `handle_cache_hit` did not sync `persistent_*` or `last_stable_ocr_text`.
3. `TranslationCache` key ignored frame dimensions `(width, height)`, `background_result_dispatcher.rs` bypassed `enforce_cache_limit`, and changing `regex_rules` or `glossary_entries` did not clear caches.

### 2.2 Cache Architecture & Block Alignment
- **`src/core/types.rs`**:
  - Update `CachedFrame` to add `pub detected_source_lang: Option<String>`.
  - Update `TranslationCache` key to `(u64, (u32, u32), Option<String>, String)` (frame hash + `(frame.width, frame.height)` + configured `source_lang` + `target_lang`).
  - Define `CachedTextTranslation { pub block_translations: Vec<String>, pub detected_source_lang: Option<String> }`.
  - Update `TextTranslationCache` to `IndexMap<(u64, usize, Option<String>, String), CachedTextTranslation>` (keyed by text hash, **exact `blocks.len()`**, `source_lang`, `target_lang`).
  - Add `BlockTranslationCache = IndexMap<(u64, Option<String>, String), String>` for per-block reuse when `!contextual_translation`.
- **`src/core/usecases/pipeline_cache.rs`**:
  - Add pure helper `align_blocks_to_lines(block_translations: &[String], block_sizes: &[usize]) -> Vec<String>` producing exact line-aligned `trans_lines` (`trans_lines.len() == block_sizes.iter().sum()`): for block `i` of size `s`, push `block_translations[i]` followed by `s - 1` `String::new()` items.
  - Provide `build_joined_translation(block_translations: &[String]) -> String` for `slot.last_translation` / popup display.
- **`src/core/usecases/pipeline.rs`**:
  - Replace `.split('\n')` in early cache check and `build_trans_lines(&cached_trans)` in second cache check with direct lookup of `CachedTextTranslation` -> `align_blocks_to_lines(&cached.block_translations, &block_sizes)` so every cached block maps 1:1 to the freshly OCR'd `ocr_lines` coordinates.
  - When `block_translations` are computed from AI (via single/batch `build_block_translations` — refactor `build_trans_lines` so block translations are produced cleanly before alignment!), store `CachedTextTranslation` keyed on BOTH `ocr_text` (post-rules) AND `ocr_text_base` (if pre-rules were no-op or clean) alongside `block_cache` entries (when `!contextual_translation`).
  - When `!contextual_translation` and full-frame `TextTranslationCache` misses on a multi-block screen (`blocks.len() > 1`), look up each block individually in `block_cache` (`(fnv_hash_str(&block_clean_text), source_lang, target_lang)`): translate ONLY missing blocks in a single batch call if any are missing, merge cached + newly translated blocks in exact index order, then align with `align_blocks_to_lines`!
- **`src/core/background_result_dispatcher.rs` & `src/user_interface/application.rs`**:
  - In `handle_cache_hit`: also update `runtime.last_stable_ocr_text`, `runtime.identical_frames_count`, `runtime.last_seen_text_at_ms`, `runtime.detected_source_lang`, and `runtime.persistent_*`.
  - Replace `first()`-only shift check with `has_layout_shifted(old_ocr_lines, new_ocr_lines, old_bubbles, new_bubbles)` verifying line/bubble counts match AND every box `(x, y, w, h)` matches within `2.0px`.
  - Call `enforce_cache_limit` when inserting into `translation_cache` from `ResultDispatcher`.
  - In `App::apply_settings_update`, clear `self.caches` when `regex_rules` or `glossary_entries` change.
  - Include `(frame.width, frame.height)` in `TranslationCache` key and ensure `smart_hash` checks smaller step (`<= 16` bytes) for large regions.

---

## 3. True Source Language Auto-Detection

### 3.1 Text Script & Language Detector (`src/core/language_detector.rs`)
- New pure module exporting:
  - `detect_language(text: &str, engine_hint: Option<&str>) -> Option<LanguageTag>`:
    - Inspects Unicode character distributions across Kana (`ja`), Hangul (`ko`), Thai (`th`), Arabic (`ar`), Cyrillic (`uk`/`ru`/`bg`/`sr`), CJK Han (`zh-Hans` / `zh-Hant`, or `ja` if `engine_hint == "ja"`), and common Latin diacritics + stopword profiles (`en`, `de`, `fr`, `es`, `it`, `pt`).
    - Returns `Some(LanguageTag)` only when script or stopword score is decisive; otherwise `None` (allowing downstream translator auto-detection without mislabeling short loanwords).
  - `score_ocr_quality(lines: &[OcrTextLine], engine_tag: &str) -> OcrQualityScore`:
    - Scores total readable characters matching `engine_tag`'s native script vs symbol/single-character noise to distinguish real text from mojibake when probing multiple Windows OCR engines.

### 3.2 Multi-Language Probing in `WindowsOcr` (`src/adapters/ocr/windows_native_ocr_adapter.rs`)
- Extend `OcrEngine` trait in `src/core/ports.rs` with:
  ```rust
  fn recognize_lines_with_lang(
      &self,
      frame: FrameRgba,
      lang_hint: Option<&LanguageTag>,
  ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
      Ok((self.recognize_lines(frame, lang_hint)?, None))
  }
  ```
- Remove `Language::CurrentInputMethodLanguageTag()` usage completely.
- When `lang_tag.is_none()` (`Auto Detect`):
  - Enumerate `OcrEngine::AvailableRecognizerLanguages()` once, building and caching one `OcrEngine` per distinct base language (`en*`, `ja*`, `ko*`, `zh-hans*`, `zh-hant*`, `th*`, `ru*`, etc.).
  - Preprocess the frame and build `SoftwareBitmap` **once** per frame.
  - Track `last_auto_tag: Mutex<Option<String>>`: try `last_auto_tag` first; if its output passes `score_ocr_quality` confidence checks (non-empty, matches native script cleanly, not garbage symbols), return immediately (1 OCR call, fast path).
  - Otherwise (first frame or low confidence / empty output), run the remaining cached distinct engines on the same `SoftwareBitmap`, pick the highest-scoring language, update `last_auto_tag`, and return `(best_lines, Some(LanguageTag(best_tag)))`.

### 3.3 Pipeline & UI Integration
- `pipeline_ocr::perform_ocr` aggregates recognized `detected_ocr_lang` across cropped bubbles/full frame and returns it to `pipeline.rs`.
- In `pipeline.rs`: when `source_lang.is_none()` (`Auto Detect`), call `language_detector::detect_language(&ocr_text_base, detected_ocr_lang.as_deref())` to obtain `effective_source_lang: Option<LanguageTag>`.
  - Keep cache keys using configured `source_lang` (`None` in Auto mode) so cache entries remain hit-consistent across Auto sessions.
  - Pass `effective_source_lang.as_ref()` to `translator.correct_text` and `translate_text`.
  - If `effective_source_lang` clearly matches `target_lang` (e.g. detected `th` when target is `th`), skip unnecessary API translation and return source lines cleanly.
  - Include `detected_source_lang: Option<String>` in `BgResult::Done`, `BgResult::CacheHit`, `CachedFrame`, `CachedTextTranslation`, and `SlotRuntimeState.detected_source_lang`, displaying e.g. `Ready [JA]` in `region_slot_panel.rs`.

---

## Testing Strategy
- Unit tests (`cargo test --bin ktranslator`):
  - `performance.rs`: preset differentiation, legacy `"Auto"` deserialization fallback to `DirectMl`, `Custom` transition.
  - `pipeline_cache.rs` & `pipeline.rs`: `align_blocks_to_lines` with multi-line translations & varying `block_sizes`; partial block cache hits preserving exact box order; `enforce_cache_limit`.
  - `background_result_dispatcher.rs`: `stability_threshold_frames > 1` promoting `pending_result` across `Done` -> `Unchanged`; `has_layout_shifted` catching line-2 shift and `yolo_bubbles` shift; `handle_cache_hit` syncing `persistent_*`.
  - `language_detector.rs`: Japanese (Kana + Kanji mix), Korean Hangul, Thai, Simplified/Traditional Chinese, Cyrillic, English/Latin disambiguation, and OCR quality scoring rejecting mojibake vs valid script.
- Full verification: `cargo check` (0 warnings / 0 errors) and `cargo test --bin ktranslator`.
