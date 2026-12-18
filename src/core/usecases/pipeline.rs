use anyhow::Context;
use parking_lot::Mutex;
use std::sync::Arc;

use crate::core::{
    pipeline_execution_result::{BgResult, WorkerPhase},
    ports::{FrameSource, OcrEngine, Translator},
    text_cleaning_pipeline::TextCleaner,
    types::{
        BlockTranslationCache, CachedTextTranslation, LanguageTag, Rect, TextTranslationCache,
        TranslationCache,
    },
    usecases::{
        pipeline_cache::{align_blocks_to_lines, build_joined_translation, store_frame_cache},
        pipeline_stability::{FrameStability, StabilityDecision},
    },
    utils::{fnv_hash_str, smart_hash},
};

/// Orchestrates the end-to-end screen translation flow for a single frame.
/// Decouples raw infrastructure access and hashing from task concurrency.
pub struct TranslationPipeline;

/// Groups all parameters needed by `TranslationPipeline::execute_slot`.
///
/// Replaces the previous 33-parameter function signature with a structured context
/// that organizes parameters by their role in the pipeline.
pub struct PipelineContext {
    // --- Slot identity ---
    pub slot_idx: usize,
    pub rect: Rect,
    pub display_id: u32,
    pub source_lang: Option<LanguageTag>,
    pub target_lang: LanguageTag,
    pub language_version: u32,

    // --- Services ---
    pub capture: Arc<dyn FrameSource>,
    pub ocr_engine: Arc<dyn OcrEngine>,
    pub translator: Option<Arc<dyn Translator + Send + Sync>>,
    pub platform: Arc<dyn crate::core::ports::PlatformServices>,
    pub yolo_detector: Option<Arc<dyn crate::core::ports::BubbleDetector>>,
    pub text_detector_mode: crate::core::settings::TextDetectorMode,

    // --- Hash/stability state ---
    pub prev_hash: u64,
    pub stable_hash: u64,
    pub stable_since_ms: u64,
    pub first_unstable_at: u64,

    // --- Caches ---
    pub cache_arc: Arc<Mutex<TranslationCache>>,
    pub text_cache_arc: Arc<Mutex<TextTranslationCache>>,
    pub block_cache_arc: Arc<Mutex<BlockTranslationCache>>,
    pub max_cache_entries: usize,
    pub force_retranslate: bool,

    pub smart_merge: bool,
    pub manga_layout: bool,
    pub debounce_timeout_ms: u64,
    pub max_unstable_wait_ms: u64,
    pub text_wait: Option<crate::core::text_stability::TextWaitSnapshot>,
    pub img_proc_cfg: crate::core::settings::ImageProcessingSettings,
    pub txt_proc_cfg: crate::core::settings::TextProcessingSettings,
    pub regex_rules: Vec<crate::core::settings::RegexRule>,
    pub glossary_entries: Vec<crate::core::settings::GlossaryEntry>,
    pub jp_merge_vertical: bool,
    pub th_segmentation: crate::core::settings::ThaiSegmentationMode,
    pub enable_batching: bool,
    pub enable_llm_ocr_correction: bool,
    pub history: Arc<dyn crate::core::ports::TranslationHistory>,
    pub history_recording_token: Option<u64>,

    // --- Context/history ---
    pub context_segments: Vec<String>,
    pub contextual_translation: bool,
    pub context_window_size: u32,

    // --- UI handles ---
    pub last_frame_arc: Arc<Mutex<Option<crate::core::ports::FrameRgba>>>,
    pub status_tx: crate::core::pipeline_execution_result::WorkerSender,
    pub wake: crate::core::pipeline_execution_result::RepaintCallback,
}

impl TranslationPipeline {
    pub fn execute_slot(p: PipelineContext) -> anyhow::Result<BgResult> {
        // Destructure for convenient local access (preserves all original variable names)
        let PipelineContext {
            slot_idx,
            rect,
            display_id,
            source_lang,
            target_lang,
            language_version,
            capture,
            ocr_engine,
            translator,
            platform,
            yolo_detector,
            text_detector_mode,
            prev_hash,
            stable_hash,
            stable_since_ms,
            first_unstable_at,
            cache_arc,
            text_cache_arc,
            block_cache_arc,
            max_cache_entries,
            force_retranslate,
            smart_merge,
            manga_layout,
            debounce_timeout_ms,
            max_unstable_wait_ms,
            mut text_wait,
            img_proc_cfg,
            txt_proc_cfg,
            regex_rules,
            glossary_entries,
            jp_merge_vertical,
            th_segmentation,
            enable_batching,
            enable_llm_ocr_correction,
            history,
            history_recording_token,
            context_segments,
            contextual_translation,
            context_window_size,
            last_frame_arc,
            status_tx,
            wake,
        } = p;
        let _span = tracing::info_span!("execute_slot", slot = slot_idx).entered();
        let capture_started = std::time::Instant::now();
        let captured = capture.capture_rect(rect, display_id);
        status_tx.captured(capture_started.elapsed());
        let frame = captured?;
        tracing::debug!(
            slot = slot_idx,
            elapsed_ms = capture_started.elapsed().as_millis(),
            width = frame.width,
            height = frame.height,
            "Capture completed"
        );

        let frame_changed = {
            let mut last = last_frame_arc.lock();
            if last.as_ref().is_none_or(|old| {
                old.width != frame.width || old.height != frame.height || old.data != frame.data
            }) {
                *last = Some(frame.clone());
                true
            } else {
                false
            }
        };
        if frame_changed {
            wake();
        }
        let hash = smart_hash(&frame.data);
        let now = crate::core::utils::now_ms();

        tracing::debug!(slot = slot_idx, hash = %hash, "Frame captured and hashed");

        let configured_src = source_lang.as_ref().map(|l| l.0.clone());
        let frame_size = (frame.width, frame.height);
        let cache_key = (
            hash,
            frame_size,
            configured_src.clone(),
            target_lang.0.clone(),
        );

        let decision = if let Some(wait) = &text_wait {
            if hash == prev_hash && prev_hash != 0 && wait.state.started_ms.is_none() {
                StabilityDecision::Unchanged
            } else {
                StabilityDecision::Ready
            }
        } else {
            (FrameStability {
                hash,
                previous_hash: prev_hash,
                stable_hash,
                stable_since_ms,
                first_unstable_at,
                now_ms: now,
                debounce_ms: debounce_timeout_ms,
                max_unstable_ms: max_unstable_wait_ms,
            })
            .decide()
        };
        match decision {
            StabilityDecision::Unchanged => {
                return Ok(BgResult::Unchanged {
                    slot_idx,
                    language_version,
                });
            }
            StabilityDecision::HashChanged => {
                return Ok(BgResult::HashChanged {
                    slot_idx,
                    language_version,
                    new_hash: hash,
                });
            }
            StabilityDecision::WaitingDebounce => {
                return Ok(BgResult::WaitingDebounce {
                    slot_idx,
                    language_version,
                });
            }
            StabilityDecision::Ready => {}
        }
        if first_unstable_at != 0 {
            status_tx.stability_wait(std::time::Duration::from_millis(
                now.saturating_sub(first_unstable_at),
            ));
        }

        if text_wait.is_none()
            && !force_retranslate
            && let Some(cache_hit) = crate::core::usecases::pipeline_cache::check_cache(
                &cache_arc,
                &cache_key,
                slot_idx,
                language_version,
                hash,
            )
        {
            return Ok(cache_hit);
        }

        tracing::info!(slot = slot_idx, "Proceeding with OCR/Translation");
        let _ = status_tx.send(BgResult::StatusUpdate {
            slot_idx,
            language_version,
            phase: WorkerPhase::Scanning,
        });
        wake();

        let reused_ocr = text_wait
            .as_ref()
            .filter(|wait| wait.frame_hash == Some(hash))
            .and_then(|wait| wait.ocr.clone());
        let cached_ocr = if let Some(ocr) = reused_ocr {
            ocr
        } else {
            let ocr_started = std::time::Instant::now();
            let (grouped_ocr_lines, yolo_bubbles, detected_ocr_lang) =
                crate::core::usecases::pipeline_ocr::perform_ocr(
                    &frame,
                    &ocr_engine,
                    source_lang.as_ref(),
                    yolo_detector.as_deref(),
                    text_detector_mode,
                    &img_proc_cfg,
                    jp_merge_vertical,
                )?;
            tracing::debug!(
                slot = slot_idx,
                elapsed_ms = ocr_started.elapsed().as_millis(),
                groups = grouped_ocr_lines.len(),
                bubbles = yolo_bubbles.len(),
                "Detection and OCR completed"
            );
            let prepared = crate::core::usecases::pipeline_ocr::prepare_layout(
                grouped_ocr_lines,
                manga_layout,
                smart_merge,
                jp_merge_vertical,
                &txt_proc_cfg,
            );
            crate::core::text_stability::CachedOcr {
                blocks: prepared.blocks,
                lines: prepared.lines,
                block_sizes: prepared.block_sizes,
                text: prepared.text,
                bubbles: yolo_bubbles,
                language: detected_ocr_lang,
            }
        };
        if let Some(wait) = &mut text_wait {
            wait.frame_hash = Some(hash);
            wait.ocr = Some(cached_ocr.clone());
        }
        let crate::core::text_stability::CachedOcr {
            blocks,
            lines: ocr_lines,
            block_sizes,
            text: mut ocr_text_base,
            bubbles: yolo_bubbles,
            language: detected_ocr_lang,
        } = cached_ocr;

        // Publish OCR immediately, independently of any cache lookup or network call.
        let _ = status_tx.send(BgResult::OcrPreview {
            slot_idx,
            language_version,
            ocr_text: ocr_text_base.clone(),
        });
        wake();

        if let Some(wait) = &mut text_wait {
            if ocr_text_base.trim().is_empty() {
                return Ok(BgResult::Done {
                    slot_idx,
                    language_version,
                    ocr_text: String::new(),
                    translated: String::new(),
                    frame_hash: hash,
                    ocr_lines: Vec::new(),
                    trans_lines: Vec::new(),
                    yolo_bubbles,
                    detected_source_lang: None,
                });
            }
            if !wait.state.observe(
                &ocr_text_base,
                crate::core::utils::now_ms(),
                wait.scope.delay_ms,
                wait.scope.max_wait_ms,
            ) {
                return Ok(BgResult::WaitingTextStable {
                    slot_idx,
                    language_version,
                    snapshot: wait.clone(),
                });
            }
        }

        // Detect actual source language from recognized text when slot is in Auto Detect mode (`source_lang == None`).
        let mut detected_source_tag = if source_lang.is_none() {
            crate::core::language_detector::detect_language(
                &ocr_text_base,
                detected_ocr_lang.as_ref().map(|l| l.as_str()),
            )
            .or_else(|| {
                if !ocr_text_base.trim().is_empty() {
                    detected_ocr_lang.clone()
                } else {
                    None
                }
            })
        } else {
            None
        };
        let mut detected_source_str = detected_source_tag.as_ref().map(|l| l.0.clone());

        // Early text-cache check BEFORE LLM OCR correction.
        // Uses structured block translations mapped onto this frame's freshly detected `block_sizes`
        // so overlay boxes stay aligned with original source text positions.
        if !force_retranslate {
            let tc_key = (
                fnv_hash_str(&ocr_text_base),
                blocks.len(),
                configured_src.clone(),
                target_lang.0.clone(),
            );
            let cached = {
                let tc = text_cache_arc.lock();
                tc.get(&tc_key).cloned()
            };
            if let Some(cached_entry) = cached {
                let final_detected = detected_source_str.or(cached_entry.detected_source_lang);
                let trans_lines =
                    align_blocks_to_lines(&cached_entry.block_translations, &block_sizes);
                let translated = build_joined_translation(&cached_entry.block_translations);
                store_frame_cache(
                    &cache_arc,
                    cache_key,
                    ocr_text_base.clone(),
                    translated.clone(),
                    ocr_lines.clone(),
                    trans_lines.clone(),
                    yolo_bubbles.clone(),
                    final_detected.clone(),
                    max_cache_entries,
                );
                return Ok(BgResult::Done {
                    slot_idx,
                    language_version,
                    ocr_text: ocr_text_base,
                    translated,
                    frame_hash: hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles: yolo_bubbles.clone(),
                    detected_source_lang: final_detected,
                });
            }
        }

        // Optional: LLM OCR Correction (only runs when no early cache hit above)
        if enable_llm_ocr_correction {
            if let Some(translator_arc) = &translator {
                let _ = status_tx.send(BgResult::StatusUpdate {
                    slot_idx,
                    language_version,
                    phase: WorkerPhase::CorrectingOcr,
                });
                tracing::info!(slot = slot_idx, "Applying LLM OCR correction");
                let corr_hint = source_lang.as_ref().or(detected_source_tag.as_ref());
                let correction_started = std::time::Instant::now();
                let correction = translator_arc.correct_text(&ocr_text_base, corr_hint);
                status_tx.corrected(correction_started.elapsed());
                match correction {
                    Ok(corrected) => {
                        tracing::debug!(
                            slot = slot_idx,
                            "OCR Corrected: {} -> {}",
                            ocr_text_base,
                            corrected
                        );
                        ocr_text_base = corrected;
                        if source_lang.is_none() {
                            detected_source_tag = crate::core::language_detector::detect_language(
                                &ocr_text_base,
                                detected_ocr_lang.as_ref().map(|l| l.as_str()),
                            )
                            .or(detected_source_tag);
                            detected_source_str = detected_source_tag.as_ref().map(|l| l.0.clone());
                        }
                    }
                    Err(e) => {
                        let detail = format!("{e:#}");
                        // A second request cannot fix an exhausted quota or a
                        // rate limit. Preserve the error for the dispatcher so
                        // it can pause or back off instead of sending again.
                        if crate::core::provider_error::is_rate_limited(&detail) {
                            return Err(e.context("OCR correction request failed"));
                        }
                        tracing::warn!(slot = slot_idx, "LLM OCR Correction failed: {:?}", e);
                    }
                }
            }
        }

        // Helper check: Perfect Translation Memory Hit
        if let Some(memory_trans) =
            crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_translation_memory(
                &ocr_text_base,
                &glossary_entries,
            )
        {
            tracing::info!(slot = slot_idx, "Translation Memory perfect match hit");
            let mut block_translations =
                Self::parse_numbered_lines(&memory_trans, blocks.len(), &txt_proc_cfg);
            for (idx, b) in blocks.iter().enumerate() {
                if block_translations.get(idx).map(|s| s.trim().is_empty()).unwrap_or(true) {
                    if idx < block_translations.len() {
                        block_translations[idx] = b.source_text.clone();
                    } else {
                        block_translations.push(b.source_text.clone());
                    }
                }
            }
            let trans_lines = align_blocks_to_lines(&block_translations, &block_sizes);
            return Ok(BgResult::Done {
                slot_idx,
                language_version,
                ocr_text: ocr_text_base,
                translated: memory_trans,
                frame_hash: hash,
                ocr_lines,
                trans_lines,
                yolo_bubbles: yolo_bubbles.clone(),
                detected_source_lang: detected_source_str,
            });
        }

        // 1. Apply Pre-Translation Regex Engine Rules FIRST
        // This ensures space-separated words like "HA NAZO NO" are merged to "HANAZONO" BEFORE glossary looks for it.
        let (ocr_text_regex, regex_protected_map) =
            crate::core::usecases::regex_replacement_engine::RegexEngine::apply_pre_rules(
                &ocr_text_base,
                &regex_rules,
            );

        // 2. Apply Glossary Engine Overrides and Protected words SECOND
        // Now Glossary will successfully catch "HANAZONO" and apply protection or guidance correctly!
        let (ocr_text, gloss_protected_map) =
            crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_pre_override(
                &ocr_text_regex,
                &glossary_entries,
            );

        // Helper to decode masks, apply post-rules & Thai segmentation, returning one String per block.
        let post_process_blocks = |raw_translated: &str, block_indices: &[usize]| -> Vec<String> {
            let decoded_gloss =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_post_override(
                    raw_translated,
                    &gloss_protected_map,
                );
            let mut post_trans =
                crate::core::usecases::regex_replacement_engine::RegexEngine::apply_post_rules(
                    &decoded_gloss,
                    &regex_rules,
                    &regex_protected_map,
                );
            post_trans =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_post_glossary_overrides(
                    &post_trans,
                    &glossary_entries,
                );

            let mut parsed =
                Self::parse_numbered_lines(&post_trans, block_indices.len(), &txt_proc_cfg);

            if target_lang.0 == "th" || target_lang.0 == "Thai" {
                for text in parsed.iter_mut() {
                    *text = platform.segment_thai(text, th_segmentation);
                }
            }

            let mut out = Vec::with_capacity(block_indices.len());
            for (pos, &orig_idx) in block_indices.iter().enumerate() {
                let mut trans_str = parsed.get(pos).cloned().unwrap_or_default();
                if trans_str.trim().is_empty() {
                    if let Some(b) = blocks.get(orig_idx) {
                        trans_str = b.source_text.clone();
                    }
                    if trans_str.trim().is_empty() {
                        trans_str = "\u{200B}".to_string();
                    }
                }
                out.push(trans_str);
            }
            out
        };

        if ocr_text.is_empty() {
            return Ok(BgResult::Done {
                slot_idx,
                language_version,
                ocr_text: String::new(),
                translated: String::new(),
                frame_hash: hash,
                ocr_lines: Vec::new(),
                trans_lines: Vec::new(),
                yolo_bubbles: yolo_bubbles.clone(),
                detected_source_lang: None,
            });
        }

        // --- Second Text-Level Cache Check (Post-Regex / Post-Glossary) ---
        if !force_retranslate {
            let text_hash = fnv_hash_str(&ocr_text);
            let tc_key = (
                text_hash,
                blocks.len(),
                configured_src.clone(),
                target_lang.0.clone(),
            );
            let cached = {
                let tc = text_cache_arc.lock();
                tc.get(&tc_key).cloned()
            };

            if let Some(cached_entry) = cached {
                let final_detected =
                    detected_source_str.or(cached_entry.detected_source_lang.clone());
                let trans_lines =
                    align_blocks_to_lines(&cached_entry.block_translations, &block_sizes);
                let translated = build_joined_translation(&cached_entry.block_translations);

                store_frame_cache(
                    &cache_arc,
                    cache_key,
                    ocr_text.clone(),
                    translated.clone(),
                    ocr_lines.clone(),
                    trans_lines.clone(),
                    yolo_bubbles.clone(),
                    final_detected.clone(),
                    max_cache_entries,
                );

                if !enable_llm_ocr_correction {
                    let early_key = (
                        fnv_hash_str(&ocr_text_base),
                        blocks.len(),
                        configured_src.clone(),
                        target_lang.0.clone(),
                    );
                    let mut tc = text_cache_arc.lock();
                    crate::core::utils::enforce_cache_limit(&mut tc, max_cache_entries);
                    tc.insert(
                        early_key,
                        CachedTextTranslation {
                            block_translations: cached_entry.block_translations,
                            detected_source_lang: final_detected.clone(),
                        },
                    );
                }

                return Ok(BgResult::Done {
                    slot_idx,
                    language_version,
                    ocr_text,
                    translated,
                    frame_hash: hash,
                    ocr_lines,
                    trans_lines,
                    yolo_bubbles: yolo_bubbles.clone(),
                    detected_source_lang: final_detected,
                });
            }
        }

        let all_indices: Vec<usize> = (0..blocks.len()).collect();
        let effective_source_lang = source_lang.as_ref().or(detected_source_tag.as_ref());

        // Only auto-skip same language when configured explicitly or detected with unambiguous non-Latin script.
        let same_as_target = if let Some(explicit) = source_lang.as_ref() {
            explicit.0.eq_ignore_ascii_case(&target_lang.0)
        } else if let Some(detected) = detected_source_tag.as_ref() {
            detected.0.eq_ignore_ascii_case(&target_lang.0)
        } else {
            false
        };

        if same_as_target {
            let block_translations = post_process_blocks(&ocr_text, &all_indices);
            let trans_lines = align_blocks_to_lines(&block_translations, &block_sizes);
            let translated = build_joined_translation(&block_translations);
            store_frame_cache(
                &cache_arc,
                cache_key,
                ocr_text.clone(),
                translated.clone(),
                ocr_lines.clone(),
                trans_lines.clone(),
                yolo_bubbles.clone(),
                detected_source_str.clone(),
                max_cache_entries,
            );
            return Ok(BgResult::Done {
                slot_idx,
                language_version,
                ocr_text,
                translated,
                frame_hash: hash,
                ocr_lines,
                trans_lines,
                yolo_bubbles: yolo_bubbles.clone(),
                detected_source_lang: detected_source_str,
            });
        }

        // --- Pre-Translation Validation Heuristics ---
        let is_trivial = ocr_text.chars().all(|c| {
            c.is_ascii_digit() || c.is_ascii_punctuation() || c.is_whitespace() || c == '…'
        });
        if is_trivial {
            let block_translations = post_process_blocks(&ocr_text, &all_indices);
            let trans_lines = align_blocks_to_lines(&block_translations, &block_sizes);
            let translated = build_joined_translation(&block_translations);
            store_frame_cache(
                &cache_arc,
                cache_key,
                ocr_text.clone(),
                translated.clone(),
                ocr_lines.clone(),
                trans_lines.clone(),
                yolo_bubbles.clone(),
                detected_source_str.clone(),
                max_cache_entries,
            );
            return Ok(BgResult::Done {
                slot_idx,
                language_version,
                ocr_text,
                translated,
                frame_hash: hash,
                ocr_lines,
                trans_lines,
                yolo_bubbles: yolo_bubbles.clone(),
                detected_source_lang: detected_source_str,
            });
        }

        // --- Per-Block Cache Lookup (reuses previously translated blocks at new OCR positions) ---
        let machine_ocr_text = if translator
            .as_ref()
            .is_some_and(|provider| !provider.supports_glossary_guidance())
        {
            crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_machine_glossary(&ocr_text, &glossary_entries)
        } else {
            ocr_text.clone()
        };
        let pre_block_lines: Vec<&str> = ocr_text.lines().collect();
        let provider_block_lines: Vec<&str> = machine_ocr_text.lines().collect();
        // Use the cleaned original text as the history key, before glossary placeholders.
        let history_source_lines: Vec<&str> = ocr_text_base.lines().collect();
        let history_lang = effective_source_lang
            .map(|lang| lang.as_str())
            .unwrap_or("und");
        let history_aligned = history_source_lines.len() == blocks.len();
        let can_use_block_cache =
            !contextual_translation && pre_block_lines.len() == blocks.len() && !blocks.is_empty();

        let mut resolved_blocks: Vec<Option<String>> = vec![None; blocks.len()];
        let mut missing_indices: Vec<usize> = Vec::new();
        if can_use_block_cache && !force_retranslate {
            // Do not hold the block-cache lock while waiting for a history write.
            let approved = if history_aligned {
                history.approved(history_lang, target_lang.as_str(), &history_source_lines)
            } else {
                None
            };
            let bc = block_cache_arc.lock();
            for (b_idx, line) in pre_block_lines.iter().enumerate() {
                if let Some(hit) = approved
                    .as_ref()
                    .and_then(|entries| entries.get(b_idx))
                    .and_then(Option::as_ref)
                {
                    resolved_blocks[b_idx] = Some(hit.clone());
                    continue;
                }
                let is_unmasked = !line.trim().is_empty()
                    && !line.contains("[[PROT_")
                    && !line.contains("[[GPROT_");
                if is_unmasked {
                    let b_key = (
                        fnv_hash_str(line),
                        configured_src.clone(),
                        target_lang.0.clone(),
                    );
                    if let Some(hit) = bc.get(&b_key) {
                        resolved_blocks[b_idx] = Some(hit.clone());
                        continue;
                    }
                }
                missing_indices.push(b_idx);
            }
        } else {
            missing_indices = all_indices.clone();
        }

        // Show known manga blocks at their newly detected positions while the provider
        // translates the newly visible blocks. Do not render unresolved blocks.
        if manga_layout && !missing_indices.is_empty() && missing_indices.len() < blocks.len() {
            let mut preview_lines = Vec::new();
            let mut preview_sizes = Vec::new();
            let mut preview_translations = Vec::new();
            let mut offset = 0;
            for (index, &size) in block_sizes.iter().enumerate() {
                if let Some(Some(translation)) = resolved_blocks.get(index)
                    && !translation.trim().is_empty()
                    && let Some(lines) = ocr_lines.get(offset..offset + size)
                {
                    preview_lines.extend_from_slice(lines);
                    preview_sizes.push(size);
                    preview_translations.push(translation.clone());
                }
                offset += size;
            }
            if !preview_lines.is_empty() {
                let preview_text = preview_lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = status_tx.send(BgResult::CachedBlocksPreview {
                    slot_idx,
                    language_version,
                    frame_hash: hash,
                    ocr_text: preview_text,
                    translated: build_joined_translation(&preview_translations),
                    ocr_lines: preview_lines,
                    trans_lines: align_blocks_to_lines(&preview_translations, &preview_sizes),
                    yolo_bubbles: yolo_bubbles.clone(),
                });
                wake();
            }
        }

        let mut new_block_cache_entries = Vec::new();
        let block_translations = if can_use_block_cache && missing_indices.is_empty() {
            // Every block hit per-block cache — zero API calls needed!
            resolved_blocks
                .into_iter()
                .map(|b| b.unwrap_or_default())
                .collect::<Vec<_>>()
        } else if can_use_block_cache && missing_indices.len() < blocks.len() {
            // Translate ONLY the uncached blocks and merge cleanly in exact block index order.
            let _ = status_tx.send(BgResult::StatusUpdate {
                slot_idx,
                language_version,
                phase: WorkerPhase::Translating,
            });
            wake();

            let subset_text = missing_indices
                .iter()
                .map(|&idx| pre_block_lines[idx])
                .collect::<Vec<_>>()
                .join("\n");
            let subset_glossary =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::filter_active_entries(
                    &subset_text,
                    &glossary_entries,
                );
            let subset_guidance =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::build_glossary_guidance(
                    &subset_glossary,
                );
            let subset_segments: Vec<&str> = missing_indices
                .iter()
                .map(|&idx| provider_block_lines[idx])
                .collect();
            let translator_output =
                crate::core::usecases::translation_runner_usecase::translate_segments(
                    translator
                        .as_deref()
                        .context("No translator provider selected")?,
                    &subset_segments,
                    &subset_guidance,
                    effective_source_lang,
                    &target_lang,
                    enable_batching,
                    None,
                )?;
            let subset_translated: Vec<String> = translator_output
                .iter()
                .zip(&missing_indices)
                .map(|(text, &idx)| {
                    post_process_blocks(text, &[idx])
                        .into_iter()
                        .next()
                        .unwrap_or_default()
                })
                .collect();
            for (pos, &b_idx) in missing_indices.iter().enumerate() {
                let translated_block = subset_translated[pos].clone();
                let line = pre_block_lines[b_idx];
                if !line.trim().is_empty()
                    && !line.contains("[[PROT_")
                    && !line.contains("[[GPROT_")
                {
                    new_block_cache_entries.push((
                        (
                            fnv_hash_str(line),
                            configured_src.clone(),
                            target_lang.0.clone(),
                        ),
                        translated_block.clone(),
                    ));
                }
                resolved_blocks[b_idx] = Some(translated_block);
            }
            resolved_blocks
                .into_iter()
                .map(|b| b.unwrap_or_default())
                .collect::<Vec<_>>()
        } else {
            let _ = status_tx.send(BgResult::StatusUpdate {
                slot_idx,
                language_version,
                phase: WorkerPhase::Translating,
            });
            wake();

            let active_glossary_entries =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::filter_active_entries(
                    &ocr_text,
                    &glossary_entries,
                );
            let glossary_guidance_str =
                crate::core::usecases::glossary_replacement_engine::GlossaryEngine::build_glossary_guidance(
                    &active_glossary_entries,
                );
            let context_hint = if contextual_translation {
                crate::core::usecases::translation_runner_usecase::build_context_hint(
                    &context_segments,
                    context_window_size,
                )
            } else {
                None
            };
            let translator = translator
                .as_deref()
                .context("No translator provider selected")?;
            let translated_blocks = if pre_block_lines.len() == blocks.len() {
                let outputs =
                    crate::core::usecases::translation_runner_usecase::translate_segments(
                        translator,
                        &provider_block_lines,
                        &glossary_guidance_str,
                        effective_source_lang,
                        &target_lang,
                        enable_batching,
                        context_hint.as_deref(),
                    )?;
                outputs
                    .iter()
                    .enumerate()
                    .map(|(idx, text)| {
                        post_process_blocks(text, &[idx])
                            .into_iter()
                            .next()
                            .unwrap_or_default()
                    })
                    .collect()
            } else {
                // A user-defined regex may intentionally alter block boundaries.
                // Keep its existing behavior rather than guessing a new mapping.
                let output = crate::core::usecases::translation_runner_usecase::translate_text(
                    translator,
                    &machine_ocr_text,
                    effective_source_lang,
                    &target_lang,
                    enable_batching,
                    context_hint.as_deref(),
                    &glossary_guidance_str,
                )?;
                post_process_blocks(&output, &all_indices)
            };
            if can_use_block_cache {
                for (b_idx, &line) in pre_block_lines.iter().enumerate() {
                    if !line.trim().is_empty()
                        && !line.contains("[[PROT_")
                        && !line.contains("[[GPROT_")
                    {
                        if let Some(tb) = translated_blocks.get(b_idx) {
                            new_block_cache_entries.push((
                                (
                                    fnv_hash_str(line),
                                    configured_src.clone(),
                                    target_lang.0.clone(),
                                ),
                                tb.clone(),
                            ));
                        }
                    }
                }
            }
            translated_blocks
        };

        if history_aligned && block_translations.len() == history_source_lines.len() {
            let pairs: Vec<_> = history_source_lines
                .iter()
                .copied()
                .zip(block_translations.iter().map(String::as_str))
                .collect();
            let repaint = wake.clone();
            if let Err(error) = history.record(
                history_recording_token,
                history_lang,
                target_lang.as_str(),
                &pairs,
                Box::new(move || repaint()),
            ) {
                tracing::warn!("Failed to queue translation history: {error:#}");
            }
        }

        let trans_lines = align_blocks_to_lines(&block_translations, &block_sizes);
        let translated = build_joined_translation(&block_translations);

        let mut text_cache_keys = vec![(
            fnv_hash_str(&ocr_text),
            blocks.len(),
            configured_src.clone(),
            target_lang.0.clone(),
        )];
        if !enable_llm_ocr_correction && ocr_text_base != ocr_text {
            text_cache_keys.push((
                fnv_hash_str(&ocr_text_base),
                blocks.len(),
                configured_src,
                target_lang.0.clone(),
            ));
        }

        crate::core::usecases::pipeline_cache::update_cache(
            &cache_arc,
            &text_cache_arc,
            &block_cache_arc,
            cache_key,
            text_cache_keys,
            new_block_cache_entries,
            ocr_text.clone(),
            translated.clone(),
            ocr_lines.clone(),
            trans_lines.clone(),
            yolo_bubbles.clone(),
            block_translations,
            detected_source_str.clone(),
            max_cache_entries,
        );
        Ok(BgResult::Done {
            slot_idx,
            language_version,
            ocr_text,
            translated,
            frame_hash: hash,
            ocr_lines,
            trans_lines,
            yolo_bubbles,
            detected_source_lang: detected_source_str,
        })
    }

    fn parse_numbered_lines(
        raw: &str,
        ocr_count: usize,
        config: &crate::core::settings::TextProcessingSettings,
    ) -> Vec<String> {
        let mut result =
            crate::core::llm_prompt_builder::parse_translation_response(raw, ocr_count);
        for s in result.iter_mut() {
            *s = TextCleaner::clean(s, config);
        }
        result
    }
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod tests;
