# Performance Tuning, Cache-Overlay Alignment, and Language Auto-Detection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove `GpuBackend::Auto` cleanly, fix/clean up the Performance Tuning tab so every remaining control works with hot-reload, fix cache-to-overlay positional misalignment, and implement real source-language auto-detection for OCR and translation.

**Architecture:** Three sequential, independently verified modules: (1) settings & ONNX wiring for `GpuBackend` and `PerformanceSettings` + `SlotRuntimeState` pending stability promotion, (2) structured block-level caching (`CachedTextTranslation` & `BlockTranslationCache`) with `align_blocks_to_lines` and complete layout-shift detection in `ResultDispatcher`, and (3) `core::language_detector` + multi-language probing in `WindowsOcr` wired through `pipeline_ocr` and `TranslationPipeline`.

**Tech Stack:** Rust 2021, egui/eframe 0.31, `ort` 2.0.0-rc.12, `oar-ocr` 0.6, `windows` 0.62.2 (`Windows.Media.Ocr`), `indexmap` 2.

**Spec:** [2026-11-29-perf-cache-autolang-design.md](file:///e:/Rust%20language/KTranslator/docs/superpowers/specs/2026-11-29-perf-cache-autolang-design.md)

## Global Constraints

- Target OS is Windows (maintain existing `#[cfg(target_os = "windows")]` guards where appropriate).
- Preserve backward compatibility when reading existing `settings.json` (`#[serde(default)]` + custom `GpuBackend` deserialization converting `"Auto"` to `DirectMl`).
- Every change must compile cleanly with zero warnings (`cargo check`) and pass `cargo test --bin ktranslator`.
- Test command: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator`

---

### Task 1: Remove `GpuBackend::Auto`, Clean `PerformanceSettings`, and Differentiate Presets

**Files:**
- Modify: `src/infrastructure/settings/performance.rs`
- Modify: `src/adapters/ocr/onnx_inference_engine.rs`
- Modify: `src/adapters/ocr/builtin_paddle_ocr_adapter.rs`
- Modify: `src/adapters/ocr/manga_ocr_onnx_adapter.rs`
- Modify: `src/adapters/ocr/yolo_bubble_detector_adapter.rs`
- Modify: `src/adapters/ocr/craft_text_detector_adapter.rs`
- Modify: `src/adapters/ocr/ocr_adapter_factory.rs`
- Modify: `src/core/coordinator.rs`

**Interfaces:**
- Produces:
  - `GpuBackend` variants: `Cpu`, `DirectMl`, `Cuda`, `TensorRt` (Default: `DirectMl`)
  - `PerformanceSettings` without `memory_cleanup_interval_secs`, with `gpu_backend` deserializing `"Auto"` -> `DirectMl`
  - `PerformanceSettings::apply_preset(&mut self, preset: PerformancePreset, realtime: &mut RealtimeStabilitySettings, max_threads: usize)`
  - `OnnxEngine::create_session<P: AsRef<Path>>(model_path: P, gpu_backend: GpuBackend, vram_limit_mb: u32, intra_threads: usize) -> Result<Session>`
  - Updated constructors accepting `worker_threads: usize`: `BuiltinPaddleOcr::new`, `OnnxMangaRecognizer::new`, `YoloBubbleDetector::new`, `CraftTextDetector::new`.

- [ ] **Step 1: Write unit tests for `GpuBackend` migration & differentiated presets in `src/infrastructure/settings/performance.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_auto_gpu_backend_deserializes_to_directml() {
        let json = r#"{"gpu_backend":"Auto","worker_threads":4}"#;
        let parsed: PerformanceSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.gpu_backend, GpuBackend::DirectMl);
    }

    #[test]
    fn legacy_memory_cleanup_field_ignored() {
        let json = r#"{"memory_cleanup_interval_secs":300,"max_cache_entries":2500}"#;
        let parsed: PerformanceSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.max_cache_entries, 2500);
    }

    #[test]
    fn presets_differentiate_latency_and_threads() {
        let mut perf = PerformanceSettings::default();
        let mut rt = RealtimeStabilitySettings::default();

        perf.apply_preset(PerformancePreset::Eco, &mut rt, 16);
        assert_eq!(perf.worker_threads, 2);
        assert!(!perf.parallel_ocr);
        assert_eq!(rt.debounce_timeout_ms, 300);

        perf.apply_preset(PerformancePreset::Ultra, &mut rt, 12);
        assert_eq!(perf.worker_threads, 12);
        assert!(perf.parallel_ocr);
        assert_eq!(rt.debounce_timeout_ms, 50);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**
Run: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator infrastructure::settings::performance::tests`
Expected: FAIL to compile (`GpuBackend::DirectMl` legacy deserializer / `apply_preset` arity mismatch).

- [ ] **Step 3: Implement `PerformanceSettings` updates and `OnnxEngine` + adapters threading/backend cleanup**
- Update `src/infrastructure/settings/performance.rs`: remove `GpuBackend::Auto`, remove `memory_cleanup_interval_secs`, add `deserialize_gpu_backend`, make `Default` match `Balanced`, remove `enforce_preset_locks`, update `apply_preset` signature.
- Update `src/adapters/ocr/onnx_inference_engine.rs`: remove `GpuBackend::Auto`, add `intra_threads: usize` parameter and `.with_intra_threads(intra_threads.max(1))`.
- Update `src/adapters/ocr/builtin_paddle_ocr_adapter.rs`: add `worker_threads: usize`, remove `Auto` match arm, add proper `TensorRT` EP support, set `ort_config.intra_threads = Some(self.worker_threads.max(1))`.
- Update `manga_ocr_onnx_adapter.rs`, `yolo_bubble_detector_adapter.rs`, `craft_text_detector_adapter.rs`, `ocr_adapter_factory.rs`, and `coordinator.rs` to pass `settings.perf.worker_threads`.

- [ ] **Step 4: Run `cargo test` and `cargo check` for Task 1**
Run: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator`
Expected: PASS on all tests, check warnings across workspace.

---

### Task 2: Wire `vram_limit_mb`, `worker_threads` Hot-Reload, Remove Periodic Cleanup Loop & Duplicate Stability Control, Fix `stability_threshold_frames > 1`

**Files:**
- Modify: `src/core/region_slot_state.rs`
- Modify: `src/core/background_result_dispatcher.rs`
- Modify: `src/user_interface/application_services.rs`
- Modify: `src/user_interface/application_initializer.rs`
- Modify: `src/user_interface/application.rs`
- Modify: `src/user_interface/components/settings_ui/general_tab.rs`
- Modify: `src/user_interface/components/settings_ui/performance_tuning_tab.rs`
- Modify: `src/user_interface/components/settings_ui/mod.rs`
- Modify: `src/user_interface/i18n.rs`

**Interfaces:**
- Produces:
  - `SlotRuntimeState::pending_result: Option<PendingStableResult>`
  - `ResultDispatcher::handle_unchanged` promoting `pending_result` once `identical_frames_count >= settings.realtime.stability_threshold_frames`
  - `render_tab_performance(ui, settings, i18n, cache_stats: (usize, usize), clear_cache_clicked: &mut bool)`

- [ ] **Step 1: Write failing unit tests in `src/core/background_result_dispatcher.rs`**
Test that when `stability_threshold_frames = 2`, a first `Done` result stages into `pending_result` without showing old translation prematurely, and a subsequent `Unchanged` frame promotes `pending_result` onto `slot.last_translation` and `persistent_*`.

- [ ] **Step 2: Run test to verify it fails**
Run: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator background_result_dispatcher::tests`
Expected: FAIL (`PendingStableResult` / promotion logic does not exist).

- [ ] **Step 3: Implement Task 2**
- Add `PendingStableResult` + `pending_result` field to `SlotRuntimeState` (`region_slot_state.rs`). Clear `pending_result` in `force_reprocess_all_slots` and Clear Cache.
- Update `ResultDispatcher::process_results` / `handle_done` / `handle_unchanged` (`background_result_dispatcher.rs`) so `handle_unchanged` receives `settings` and `translation_cache` and promotes `pending_result` when threshold is met.
- Update `application_services.rs` & `application_initializer.rs`: remove `last_cleanup_time`.
- Update `application.rs`:
  - Remove periodic `memory_cleanup_interval_secs` block (`tick_background`).
  - Extract `clear_all_caches(&mut self)` helper called by toolbar 🔄 button AND `clear_cache_requested` from Settings (`ctx.data_mut` temp flag).
  - In `apply_settings_update`: check `vram_limit_mb` and `worker_threads` changes to trigger `rebuild_ocr` and `invalidate_detectors()`; check `regex_rules` / `glossary_entries` / `enable_llm_ocr_correction` changes to clear caches; call `enforce_cache_limits()` immediately if `max_cache_entries` changed.
- Update `general_tab.rs`: remove duplicate `stability_threshold_frames` slider row.
- Update `performance_tuning_tab.rs` & `settings_ui/mod.rs` & `i18n.rs`:
  - Remove `GpuBackend::Auto`, hide CUDA/TensorRT unless NVIDIA detected, normalize non-NVIDIA backend cleanly to `DirectMl`.
  - Unlock all controls; clicking any preset applies it (including `debounce_timeout_ms`); tweaking any control sets `perf.preset = Custom`.
  - Cap `worker_threads` slider to `1..=hw.cpu_threads.max(1)`.
  - Remove `Memory Pruning Interval`; add live cache count label + `Clear Cache` button.
  - Enable `VRAM Limit` only when `perf.gpu_backend == GpuBackend::Cuda` with clear tooltip/label.

- [ ] **Step 4: Run `cargo check` and `cargo test --bin ktranslator`**
Expected: PASS, 0 compiler errors/warnings.

---

### Task 3: Fix Cache-to-Overlay Positional Alignment & Per-Block Cache Reuse

**Files:**
- Modify: `src/core/types.rs`
- Modify: `src/core/utils.rs`
- Modify: `src/core/usecases/pipeline_cache.rs`
- Modify: `src/core/usecases/pipeline.rs`
- Modify: `src/core/background_result_dispatcher.rs`
- Modify: `src/core/coordinator.rs`
- Modify: `src/user_interface/application_services.rs`
- Modify: `src/user_interface/application_initializer.rs`
- Modify: `src/user_interface/application.rs`
- Modify: `src/user_interface/components/settings_ui/mod.rs`
- Modify: `src/user_interface/components/settings_ui/performance_tuning_tab.rs`

**Interfaces:**
- Produces:
  - `CachedTextTranslation { pub block_translations: Vec<String>, pub detected_source_lang: Option<String> }`
  - `TextTranslationCache = indexmap::IndexMap<(u64, usize, Option<String>, String), CachedTextTranslation>`
  - `BlockTranslationCache = indexmap::IndexMap<(u64, Option<String>, String), String>`
  - `TranslationCache = indexmap::IndexMap<(u64, (u32, u32), Option<String>, String), CachedFrame>`
  - `pipeline_cache::align_blocks_to_lines(block_translations: &[String], block_sizes: &[usize]) -> Vec<String>`
  - `pipeline_cache::build_joined_translation(block_translations: &[String]) -> String`
  - `ResultDispatcher::has_layout_shifted(old_lines: &[OcrTextLine], new_lines: &[OcrTextLine], old_bubbles: &[OcrTextLine], new_bubbles: &[OcrTextLine]) -> bool`

- [ ] **Step 1: Write failing tests for cache alignment and layout shift**
- In `src/core/usecases/pipeline_cache.rs`: test `align_blocks_to_lines` with multi-line block translations (containing `\n`) across `block_sizes = [2, 3]` -> verifies `trans_lines.len() == 5` and empty continuation markers `""` remain intact at indices 1, 3, 4.
- In `src/core/background_result_dispatcher.rs`: test `has_layout_shifted` when line 0 is static and line 1 shifts or resizes, and test `handle_cache_hit` syncing `persistent_ocr_lines` & `last_stable_ocr_text`.

- [ ] **Step 2: Run test to verify it fails**
Run: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator pipeline_cache::tests`
Expected: FAIL (`align_blocks_to_lines` / `CachedTextTranslation` undefined).

- [ ] **Step 3: Implement structured block caching, per-block partial cache hits, `smart_hash` dimension safety, and full `ResultDispatcher` sync**
- Update `src/core/types.rs` and `src/core/utils.rs` (`smart_hash` step `<= 16`).
- Update `src/core/usecases/pipeline_cache.rs` and `src/core/usecases/pipeline.rs`:
  - Refactor `build_trans_lines` into `build_block_translations` + `align_blocks_to_lines`.
  - Replace `.split('\n')` early cache hit and double-postprocess second cache hit with `CachedTextTranslation` + `align_blocks_to_lines`.
  - When `!contextual_translation`, support per-block lookup/storage in `BlockTranslationCache` so previously translated blocks map cleanly to their exact new OCR boxes and only uncached blocks call the translator.
  - Propagate `BlockTranslationCache` in `AppCaches`, `PipelineContext`, `BackgroundCoordinator`, `clear_all_caches`, and cache-count telemetry.
- Update `src/core/background_result_dispatcher.rs`:
  - Sync `persistent_*`, `last_stable_ocr_text`, `identical_frames_count`, and `last_seen_text_at_ms` inside `handle_cache_hit`.
  - Use `has_layout_shifted` checking all `ocr_lines` + `yolo_bubbles`.
  - Enforce `max_cache_entries` when inserting into `translation_cache`.

- [ ] **Step 4: Run `cargo check` and `cargo test --bin ktranslator`**
Expected: PASS, 0 errors/warnings.

---

### Task 4: Implement `core::language_detector` and Multi-Language Probing in `WindowsOcr` + Pipeline Integration

**Files:**
- Create: `src/core/language_detector.rs`
- Modify: `src/core/mod.rs`
- Modify: `src/core/ports.rs`
- Modify: `src/adapters/ocr/windows_native_ocr_adapter.rs`
- Modify: `src/adapters/ocr/manga_ocr_onnx_adapter.rs`
- Modify: `src/core/usecases/pipeline_ocr.rs`
- Modify: `src/core/pipeline_execution_result.rs`
- Modify: `src/core/usecases/pipeline.rs`
- Modify: `src/core/background_result_dispatcher.rs`
- Modify: `src/core/region_slot_state.rs`
- Modify: `src/user_interface/components/region_slot_panel.rs`

**Interfaces:**
- Produces:
  - `core::language_detector::detect_language(text: &str, engine_hint: Option<&str>) -> Option<LanguageTag>`
  - `core::language_detector::score_ocr_quality(lines: &[OcrTextLine], engine_tag: &str) -> OcrQuality`
  - `OcrEngine::recognize_lines_with_lang(&self, frame: FrameRgba, lang_hint: Option<&LanguageTag>) -> Result<(Vec<OcrTextLine>, Option<LanguageTag>)>`

- [ ] **Step 1: Write unit tests for `src/core/language_detector.rs`**
Test:
- Hiragana/Katakana + Kanji -> `Some("ja")`
- Hangul -> `Some("ko")`
- Thai -> `Some("th")`
- Chinese Hanzi without Kana -> `Some("zh-Hans")` / `Some("zh-Hant")`
- Cyrillic -> `Some("ru")` / `Some("uk")`
- Latin sentences (English vs German/French/Spanish) vs ambiguous 2-char token (`None`)
- `score_ocr_quality` scoring native Japanese output higher than ASCII mojibake from wrong engine.

- [ ] **Step 2: Run test to verify it fails**
Run: `cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator language_detector::tests`
Expected: FAIL (`language_detector` module does not exist).

- [ ] **Step 3: Implement `language_detector.rs`, `WindowsOcr` probing, `pipeline_ocr`, and pipeline/UI status wiring**
- Create `src/core/language_detector.rs` and declare `pub mod language_detector;` in `src/core/mod.rs`.
- Add default `recognize_lines_with_lang` to `OcrEngine` in `src/core/ports.rs` (and implement `Some(LanguageTag("ja"))` on `OnnxMangaRecognizer`).
- Refactor `src/adapters/ocr/windows_native_ocr_adapter.rs`:
  - Remove `Language::CurrentInputMethodLanguageTag()`.
  - Enumerate distinct installed recognizer languages once (`init_distinct_engines`), reuse a single `SoftwareBitmap` per frame, try `last_auto_tag` fast-path first, fall back to multi-language probing + `score_ocr_quality` when empty/low confidence, return `(lines, Some(LanguageTag(best_tag)))`.
- Update `pipeline_ocr::perform_ocr` to return detected OCR language hint alongside lines & bubbles.
- Update `pipeline.rs`: when `source_lang.is_none()`, compute `effective_source_lang` via `language_detector::detect_language`; pass `effective_source_lang.as_ref()` to `correct_text` and `translate_text`; skip redundant API call if detected source confidently matches `target_lang`; store `detected_source_lang` in caches and `BgResult`.
- Update `background_result_dispatcher.rs`, `region_slot_state.rs`, and `region_slot_panel.rs` to show `[LANG]` badge in status text when Auto Detect resolves a source language.

- [ ] **Step 4: Run full `cargo check` and `cargo test --bin ktranslator`**
Run:
`cargo check --manifest-path "e:\Rust language\KTranslator\Cargo.toml"`
`cargo test --manifest-path "e:\Rust language\KTranslator\Cargo.toml" --bin ktranslator`
Expected: 0 warnings, 0 errors, all unit tests PASS.
