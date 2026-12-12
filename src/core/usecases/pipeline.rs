use anyhow::Context;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;

use crate::core::{
    pipeline_execution_result::BgResult,
    ports::{FrameSource, OcrEngine, Translator},
    text_cleaning_pipeline::TextCleaner,
    types::{
        BlockTranslationCache, CachedTextTranslation, LanguageTag, Rect, TextTranslationCache,
        TranslationCache,
    },
    usecases::pipeline_cache::{align_blocks_to_lines, build_joined_translation, store_frame_cache},
    utils::{fnv_hash_str, smart_hash},
};

/// Force-proceed threshold: if a frame has been unstable for this long, proceed anyway.
const FORCE_PROCEED_MS: u64 = 800;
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
    pub platform: Arc<dyn crate::infrastructure::platform::PlatformServices>,
    pub yolo_detector:
        Option<Arc<crate::adapters::ocr::yolo_bubble_detector_adapter::YoloBubbleDetector>>,
    pub text_detector_mode: crate::infrastructure::settings::TextDetectorMode,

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

    pub smart_merge: bool,
    pub manga_layout: bool,
    pub debounce_timeout_ms: u64,
    pub img_proc_cfg: crate::infrastructure::settings::ImageProcessingSettings,
    pub txt_proc_cfg: crate::infrastructure::settings::TextProcessingSettings,
    pub regex_rules: Vec<crate::infrastructure::settings::RegexRule>,
    pub glossary_entries: Vec<crate::infrastructure::settings::GlossaryEntry>,
    pub jp_merge_vertical: bool,
    pub th_segmentation: crate::infrastructure::settings::ThaiSegmentationMode,
    pub enable_batching: bool,
    pub enable_llm_ocr_correction: bool,

    // --- Context/history ---
    pub context_segments: Vec<String>,
    pub contextual_translation: bool,
    pub context_window_size: u32,

    // --- UI handles ---
    pub last_frame_arc: Arc<Mutex<Option<crate::core::ports::FrameRgba>>>,
    pub status_tx: crate::core::pipeline_execution_result::WorkerSender,
    pub ctx: egui::Context,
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
            smart_merge,
            manga_layout,
            debounce_timeout_ms,
            img_proc_cfg,
            txt_proc_cfg,
            regex_rules,
            glossary_entries,
            jp_merge_vertical,
            th_segmentation,
            enable_batching,
            enable_llm_ocr_correction,
            context_segments,
            contextual_translation,
            context_window_size,
            last_frame_arc,
            status_tx,
            ctx,
        } = p;
        let _span = tracing::info_span!("execute_slot", slot = slot_idx).entered();
        let capture_started = std::time::Instant::now();
        let frame = capture.capture_rect(rect, display_id)?;
        tracing::debug!(slot = slot_idx, elapsed_ms = capture_started.elapsed().as_millis(), width = frame.width, height = frame.height, "Capture completed");

        {
            let mut last = last_frame_arc.lock();
            if last.as_ref().is_none_or(|old| old.width != frame.width || old.height != frame.height || old.data != frame.data) {
                *last = Some(frame.clone());
            }
        }
        crate::core::pipeline_execution_result::wake_root(&ctx);
        let hash = smart_hash(&frame.data);
        let now = crate::core::utils::now_ms();

        tracing::debug!(slot = slot_idx, hash = %hash, "Frame captured and hashed");

        // Stability Logic
        let is_changing = hash != stable_hash || stable_since_ms == 0;
        let unstable_dur = if stable_since_ms == 0 {
            0
        } else {
            now.saturating_sub(stable_since_ms)
        };

        // If we've been unstable for a long time (e.g. 1.5s), FORCE proceed.
        let unstable_since_start = if first_unstable_at == 0 {
            0
        } else {
            now.saturating_sub(first_unstable_at)
        };
        let force_proceed = unstable_since_start > FORCE_PROCEED_MS;

        let configured_src = source_lang.as_ref().map(|l| l.0.clone());
        let frame_size = (frame.width, frame.height);
        let cache_key = (
            hash,
            frame_size,
            configured_src.clone(),
            target_lang.0.clone(),
        );

        // 1. Unchanged Check
        if hash == prev_hash && prev_hash != 0 && !force_proceed {
            return Ok(BgResult::Unchanged { slot_idx, language_version });
        }

        // 2. Stability Hash Tracking
        if is_changing && !force_proceed && debounce_timeout_ms != 0 {
            return Ok(BgResult::HashChanged {
                slot_idx,
                language_version,
                new_hash: hash,
            });
        }

        // 3. Stable Debounce check
        if unstable_dur < debounce_timeout_ms && !force_proceed {
            return Ok(BgResult::WaitingDebounce { slot_idx, language_version });
        }

        if let Some(cache_hit) = crate::core::usecases::pipeline_cache::check_cache(
            &cache_arc,
            &cache_key,
            slot_idx,
            language_version,
            hash,
        ) {
            return Ok(cache_hit);
        }

        tracing::info!(slot = slot_idx, "Proceeding with OCR/Translation");
        let _ = status_tx.send(BgResult::StatusUpdate {
            slot_idx,
            language_version,
            status: "Scanning Text...".to_string(),
        });
        crate::core::pipeline_execution_result::wake_root(&ctx);

        let ocr_started = std::time::Instant::now();
        let (mut grouped_ocr_lines, yolo_bubbles, detected_ocr_lang) =
            crate::core::usecases::pipeline_ocr::perform_ocr(
                &frame,
                &ocr_engine,
                source_lang.as_ref(),
                yolo_detector.as_ref(),
                text_detector_mode,
                &img_proc_cfg,
                jp_merge_vertical,
            )?;
        tracing::debug!(slot = slot_idx, elapsed_ms = ocr_started.elapsed().as_millis(), groups = grouped_ocr_lines.len(), bubbles = yolo_bubbles.len(), "Detection and OCR completed");

        // Line-level Garbage Filtering per group
        for group in &mut grouped_ocr_lines {
            group.retain(|l| TextCleaner::is_line_valid(&l.text, &txt_proc_cfg));
        }
        grouped_ocr_lines.retain(|g| !g.is_empty());

        let mut blocks = Vec::new();
        for group in grouped_ocr_lines {
            let mut group_blocks = if manga_layout {
                crate::core::text_layout_analyzer::build_manga_blocks(group, smart_merge, jp_merge_vertical, &txt_proc_cfg.layout)
            } else {
                crate::core::text_layout_analyzer::build_blocks(group, smart_merge, jp_merge_vertical, &txt_proc_cfg.layout)
            };
            blocks.append(&mut group_blocks);
        }

        let mut ocr_lines = Vec::new();
        let mut block_sizes = Vec::new();
        for block in &blocks {
            block_sizes.push(block.lines.len());
            for line in &block.lines {
                ocr_lines.push(line.clone());
            }
        }

        let raw_ocr_text = blocks
            .iter()
            .map(|b| b.source_text.replace('\n', " "))
            .collect::<Vec<_>>()
            .join("\n");
        let mut ocr_text_base = TextCleaner::clean(&raw_ocr_text, &txt_proc_cfg);

        // Publish OCR immediately, independently of any cache lookup or network call.
        let _ = status_tx.send(BgResult::OcrPreview {
            slot_idx,
            language_version,
            ocr_text: ocr_text_base.clone(),
        });
        crate::core::pipeline_execution_result::wake_root(&ctx);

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
        {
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
                    status: "Correcting OCR with LLM...".to_string(),
                });
                tracing::info!(slot = slot_idx, "Applying LLM OCR correction");
                let corr_hint = source_lang.as_ref().or(detected_source_tag.as_ref());
                match translator_arc.correct_text(&ocr_text_base, corr_hint) {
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
                        if detail.contains("429") || detail.contains("Too Many Requests") {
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
        {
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
                let final_detected = detected_source_str.or(cached_entry.detected_source_lang.clone());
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
        let machine_ocr_text = if translator.as_ref().is_some_and(|provider| !provider.supports_glossary_guidance()) {
            crate::core::usecases::glossary_replacement_engine::GlossaryEngine::apply_machine_glossary(&ocr_text, &glossary_entries)
        } else {
            ocr_text.clone()
        };
        let pre_block_lines: Vec<&str> = ocr_text.lines().collect();
        let provider_block_lines: Vec<&str> = machine_ocr_text.lines().collect();
        // Use the cleaned original text as the history key, before glossary placeholders.
        let history_source_lines: Vec<&str> = ocr_text_base.lines().collect();
        let history_lang = effective_source_lang.map(|lang| lang.as_str()).unwrap_or("und");
        let history_aligned = history_source_lines.len() == blocks.len();
        let can_use_block_cache = !contextual_translation
            && pre_block_lines.len() == blocks.len()
            && !blocks.is_empty();

        let mut resolved_blocks: Vec<Option<String>> = vec![None; blocks.len()];
        let mut missing_indices: Vec<usize> = Vec::new();
        if can_use_block_cache {
            let bc = block_cache_arc.lock();
            for (b_idx, line) in pre_block_lines.iter().enumerate() {
                if history_aligned {
                    if let Ok(history) = crate::infrastructure::translation_history::shared() {
                        if let Some(hit) = history.lock().approved(history_lang, target_lang.as_str(), history_source_lines[b_idx]) {
                            resolved_blocks[b_idx] = Some(hit);
                            continue;
                        }
                    }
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
                status: "AI Translating...".to_string(),
            });
            crate::core::pipeline_execution_result::wake_root(&ctx);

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
            let subset_segments: Vec<&str> = missing_indices.iter().map(|&idx| provider_block_lines[idx]).collect();
            let translator_output = crate::core::usecases::translation_runner_usecase::translate_segments(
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
            let subset_translated: Vec<String> = translator_output.iter().zip(&missing_indices)
                .map(|(text, &idx)| post_process_blocks(text, &[idx]).into_iter().next().unwrap_or_default())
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
                status: "AI Translating...".to_string(),
            });
            crate::core::pipeline_execution_result::wake_root(&ctx);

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
            let translator = translator.as_deref().context("No translator provider selected")?;
            let translated_blocks = if pre_block_lines.len() == blocks.len() {
                let outputs = crate::core::usecases::translation_runner_usecase::translate_segments(
                    translator, &provider_block_lines, &glossary_guidance_str,
                    effective_source_lang, &target_lang, enable_batching, context_hint.as_deref(),
                )?;
                outputs.iter().enumerate()
                    .map(|(idx, text)| post_process_blocks(text, &[idx]).into_iter().next().unwrap_or_default())
                    .collect()
            } else {
                // A user-defined regex may intentionally alter block boundaries.
                // Keep its existing behavior rather than guessing a new mapping.
                let output = crate::core::usecases::translation_runner_usecase::translate_text(
                    translator, &machine_ocr_text, effective_source_lang, &target_lang,
                    enable_batching, context_hint.as_deref(), &glossary_guidance_str,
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
            if let Ok(history) = crate::infrastructure::translation_history::shared() {
                let pairs: Vec<_> = history_source_lines.iter().copied().zip(block_translations.iter().map(String::as_str)).collect();
                if let Err(error) = history.lock().record(history_lang, target_lang.as_str(), &pairs) {
                    tracing::warn!("Failed to save translation history: {error:#}");
                }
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
        config: &crate::infrastructure::settings::TextProcessingSettings,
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
mod tests {
    use super::*;
    use crate::core::ports::{FrameRgba, OcrTextLine};
    use crate::infrastructure::platform::PlatformServices;
    use crate::infrastructure::settings::{
        ImageProcessingSettings, TextDetectorMode, TextProcessingSettings, ThaiSegmentationMode,
    };
    use indexmap::IndexMap;
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use crate::core::pipeline_execution_result::WorkerSender;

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

    struct MockTranslator {
        calls: AtomicUsize,
        seen_inputs: Mutex<Vec<String>>,
        seen_sources: Mutex<Vec<Option<String>>>,
        responses: Mutex<Vec<String>>,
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
            self.seen_sources
                .lock()
                .push(source.map(|s| s.0.clone()));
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
    fn reviewed_history_replaces_matching_block_without_calling_translator() {
        let source_text = "Reviewed memory pipeline unique sample";
        let frame = mk_frame(67);
        let translator = Arc::new(MockTranslator {
            calls: AtomicUsize::new(0), seen_inputs: Mutex::new(Vec::new()),
            seen_sources: Mutex::new(Vec::new()), responses: Mutex::new(vec!["machine result".into()]),
        });
        let build_context = || PipelineContext {
            slot_idx: 0, rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 }, display_id: 0,
            source_lang: Some(LanguageTag("en".into())), target_lang: LanguageTag("th".into()), language_version: 0,
            capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
            ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line(source_text, 10.0, 10.0, 250.0, 20.0)]]))),
            translator: Some(translator.clone()), platform: Arc::new(MockPlatform), yolo_detector: None,
            text_detector_mode: TextDetectorMode::None, prev_hash: 0, stable_hash: 0, stable_since_ms: 0, first_unstable_at: 0,
            cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
            text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
            block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())), max_cache_entries: 100,
            smart_merge: false, manga_layout: false, debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(), txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![], glossary_entries: vec![], jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard, enable_batching: true,
            enable_llm_ocr_correction: false, context_segments: vec![], contextual_translation: false,
            context_window_size: 0, last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(mpsc::channel().0, 1), ctx: egui::Context::default(),
        };
        assert!(matches!(TranslationPipeline::execute_slot(build_context()).unwrap(), BgResult::Done { .. }));
        let history = crate::infrastructure::translation_history::shared().unwrap();
        let entry = history.lock().recent(source_text, 1).pop().unwrap();
        assert!(!entry.approved);
        history.lock().review(&entry, "reviewed translation", true).unwrap();
        let result = TranslationPipeline::execute_slot(build_context()).unwrap();
        assert!(matches!(result, BgResult::Done { translated, .. } if translated == "reviewed translation"));
        assert_eq!(translator.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn rate_limited_ocr_correction_does_not_send_a_second_request() {
        struct LimitedTranslator(AtomicUsize);
        impl Translator for LimitedTranslator {
            fn translate(&self, _: &str, _: Option<&LanguageTag>, _: &LanguageTag, _: Option<&str>) -> anyhow::Result<String> {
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
            slot_idx: 0, rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 }, display_id: 0,
            source_lang: Some(LanguageTag("en".into())), target_lang: LanguageTag("th".into()), language_version: 0,
            capture: Arc::new(MockCapture(Mutex::new(vec![frame]))),
            ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line("Hello", 10.0, 10.0, 100.0, 20.0)]]))),
            translator: Some(translator.clone()), platform: Arc::new(MockPlatform), yolo_detector: None,
            text_detector_mode: TextDetectorMode::None, prev_hash: 0, stable_hash: 0, stable_since_ms: 0, first_unstable_at: 0,
            cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
            text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
            block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())), max_cache_entries: 100,
            smart_merge: false, manga_layout: false, debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(), txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![], glossary_entries: vec![], jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard, enable_batching: true,
            enable_llm_ocr_correction: true, context_segments: vec![], contextual_translation: false,
            context_window_size: 0, last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(mpsc::channel().0, 1), ctx: egui::Context::default(),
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
            fn translate(&self, _: &str, _: Option<&LanguageTag>, _: &LanguageTag, _: Option<&str>) -> anyhow::Result<String> {
                self.started.send(()).unwrap();
                self.release.lock().recv_timeout(std::time::Duration::from_secs(5))?;
                Ok("แปลแล้ว".into())
            }
        }
        let frame = mk_frame(19);
        let (progress_tx, progress_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let translator = Arc::new(BlockingTranslator { started: started_tx, release: Mutex::new(release_rx) });
        let build_context = |debounce_timeout_ms| PipelineContext {
            slot_idx: 0, rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 }, display_id: 0,
            source_lang: Some(LanguageTag("en".into())), target_lang: LanguageTag("th".into()), language_version: 1,
            capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))),
            ocr_engine: Arc::new(MockOcr(Mutex::new(vec![vec![mk_line("Hello", 10.0, 10.0, 100.0, 20.0)]]))),
            translator: Some(translator.clone()),
            platform: Arc::new(MockPlatform), yolo_detector: None, text_detector_mode: TextDetectorMode::None,
            prev_hash: 0, stable_hash: 0, stable_since_ms: 0, first_unstable_at: 0,
            cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
            text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
            block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())), max_cache_entries: 100,
            smart_merge: false, manga_layout: false, debounce_timeout_ms,
            img_proc_cfg: ImageProcessingSettings::default(), txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![], glossary_entries: vec![], jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard, enable_batching: true,
            enable_llm_ocr_correction: false, context_segments: vec![], contextual_translation: false,
            context_window_size: 0, last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(progress_tx.clone(), 1), ctx: egui::Context::default(),
        };
        assert!(matches!(TranslationPipeline::execute_slot(build_context(150)).unwrap(), BgResult::HashChanged { .. }));
        assert!(progress_rx.try_recv().is_err(), "nonzero delay should wait before OCR");
        let ctx = build_context(0);
        let worker = std::thread::spawn(move || TranslationPipeline::execute_slot(ctx));
        let mut saw_preview = false;
        while !saw_preview {
            let event = progress_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            if let BgResult::OcrPreview { ocr_text, .. } = event.result {
                assert_eq!(ocr_text, "Hello");
                saw_preview = true;
            }
        }
        started_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(!worker.is_finished(), "OCR must be published before translation completes");
        release_tx.send(()).unwrap();
        assert!(matches!(worker.join().unwrap().unwrap(), BgResult::Done { .. }));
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
            calls: AtomicUsize::new(0), seen_inputs: Mutex::new(Vec::new()),
            seen_sources: Mutex::new(Vec::new()), responses: Mutex::new(vec!["merged".into(), "first".into(), "second".into()]),
        });
        let ctx = PipelineContext {
            slot_idx: 0, rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 }, display_id: 0,
            source_lang: Some(LanguageTag("ja".into())), target_lang: LanguageTag("en".into()), language_version: 0,
            capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))), ocr_engine: ocr,
            translator: Some(translator.clone()), platform: Arc::new(MockPlatform), yolo_detector: None,
            text_detector_mode: TextDetectorMode::None, prev_hash: 0, stable_hash: smart_hash(&frame.data),
            stable_since_ms: 1, first_unstable_at: 1,
            cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
            text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
            block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())), max_cache_entries: 100,
            smart_merge: true, manga_layout: true, debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(), txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![], glossary_entries: vec![crate::infrastructure::settings::GlossaryEntry {
                enabled: true, source: "別です".into(), target: "OTHER".into(),
                entry_type: crate::infrastructure::settings::GlossaryType::CharacterName, priority: 0,
            }], jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard, enable_batching: true,
            enable_llm_ocr_correction: false, context_segments: vec![], contextual_translation: false,
            context_window_size: 0, last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(mpsc::channel().0, 1), ctx: egui::Context::default(),
        };
        let result = TranslationPipeline::execute_slot(ctx).unwrap();
        let input = translator.seen_inputs.lock()[0].clone();
        assert_eq!(input.lines().count(), 2);
        assert_eq!(translator.calls.load(Ordering::SeqCst), 3);
        assert!(input.lines().any(|line| line == "これです"));
        assert!(input.lines().any(|line| line == "OTHER"));
        assert!(!input.contains("GLOSSARY"));
        match result {
            BgResult::Done { ocr_lines, trans_lines, .. } => {
                assert_eq!(ocr_lines.len(), 3);
                assert_eq!(trans_lines.iter().filter(|line| !line.is_empty()).count(), 2);
                assert_eq!(trans_lines[0], "first");
                assert_eq!(trans_lines.iter().filter(|line| line.as_str() == "second").count(), 1);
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
            calls: AtomicUsize::new(0), seen_inputs: Mutex::new(Vec::new()),
            seen_sources: Mutex::new(Vec::new()), responses: Mutex::new(vec!["first|||second".into()]),
        });
        let ctx = PipelineContext {
            slot_idx: 0, rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 }, display_id: 0,
            source_lang: Some(LanguageTag("en".into())), target_lang: LanguageTag("th".into()), language_version: 0,
            capture: Arc::new(MockCapture(Mutex::new(vec![frame.clone()]))), ocr_engine: ocr,
            translator: Some(translator.clone()), platform: Arc::new(MockPlatform), yolo_detector: None,
            text_detector_mode: TextDetectorMode::None, prev_hash: 0, stable_hash: smart_hash(&frame.data),
            stable_since_ms: 1, first_unstable_at: 1,
            cache_arc: Arc::new(Mutex::new(TranslationCache::new())),
            text_cache_arc: Arc::new(Mutex::new(TextTranslationCache::new())),
            block_cache_arc: Arc::new(Mutex::new(BlockTranslationCache::new())), max_cache_entries: 100,
            smart_merge: false, manga_layout: true, debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(), txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![], glossary_entries: vec![], jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard, enable_batching: true,
            enable_llm_ocr_correction: false, context_segments: vec![], contextual_translation: false,
            context_window_size: 0, last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(mpsc::channel().0, 1), ctx: egui::Context::default(),
        };
        match TranslationPipeline::execute_slot(ctx).unwrap() {
            BgResult::Done { ocr_lines, trans_lines, .. } => {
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
        let (tx, _rx) = mpsc::channel();
        let ctx = egui::Context::default();

        let make_ctx = |prev_hash: u64, stable_hash: u64| PipelineContext {
            slot_idx: 0,
            rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 },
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
            smart_merge: true,
            manga_layout: false,
            debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(),
            txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![],
            glossary_entries: vec![],
            jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard,
            enable_batching: true,
            enable_llm_ocr_correction: false,
            context_segments: vec![],
            contextual_translation: false,
            context_window_size: 2,
            last_frame_arc: last_frame_arc.clone(),
            status_tx: WorkerSender::new(tx.clone(), 1),
            ctx: ctx.clone(),
        };

        // Run Frame 1 (fresh API call)
        let res1 = TranslationPipeline::execute_slot(make_ctx(0, smart_hash(&mk_frame(0).data))).unwrap();
        let h1 = match res1 {
            BgResult::Done { frame_hash, ocr_lines, trans_lines, .. } => {
                assert_eq!(ocr_lines[0].y, 10.0);
                assert_eq!(trans_lines, vec!["สวัสดี\nชาวโลก", "", "ป้องกัน"]);
                frame_hash
            }
            _ => panic!("expected BgResult::Done on frame 1"),
        };
        assert_eq!(translator_impl.calls.load(Ordering::SeqCst), 1);

        // Run Frame 2 (same text moved down; hits full-text cache without API call & preserves new boxes!)
        let res2 = TranslationPipeline::execute_slot(make_ctx(h1, smart_hash(&mk_frame(96).data))).unwrap();
        let h2 = match res2 {
            BgResult::Done { frame_hash, ocr_lines, trans_lines, .. } => {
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
        let res3 = TranslationPipeline::execute_slot(make_ctx(h2, smart_hash(&mk_frame(192).data))).unwrap();
        match res3 {
            BgResult::Done { ocr_lines, trans_lines, .. } => {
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
        let ocr: Arc<dyn OcrEngine> = Arc::new(MockOcr(Mutex::new(vec![vec![
            mk_line("こんにちは世界", 10.0, 10.0, 150.0, 30.0),
        ]])));
        let translator_impl = Arc::new(MockTranslator {
            calls: AtomicUsize::new(0),
            seen_inputs: Mutex::new(Vec::new()),
            seen_sources: Mutex::new(Vec::new()),
            responses: Mutex::new(vec!["สวัสดีโลก".to_string()]),
        });
        let ctx = PipelineContext {
            slot_idx: 0,
            rect: Rect { x: 0.0, y: 0.0, w: 500.0, h: 600.0 },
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
            smart_merge: true,
            manga_layout: false,
            debounce_timeout_ms: 0,
            img_proc_cfg: ImageProcessingSettings::default(),
            txt_proc_cfg: TextProcessingSettings::default(),
            regex_rules: vec![],
            glossary_entries: vec![],
            jp_merge_vertical: false,
            th_segmentation: ThaiSegmentationMode::Standard,
            enable_batching: true,
            enable_llm_ocr_correction: false,
            context_segments: vec![],
            contextual_translation: false,
            context_window_size: 2,
            last_frame_arc: Arc::new(Mutex::new(None)),
            status_tx: WorkerSender::new(mpsc::channel().0, 1),
            ctx: egui::Context::default(),
        };

        let res = TranslationPipeline::execute_slot(ctx).unwrap();
        match res {
            BgResult::Done { detected_source_lang, .. } => {
                assert_eq!(detected_source_lang.as_deref(), Some("ja"));
            }
            _ => panic!("expected BgResult::Done"),
        }
        assert_eq!(translator_impl.seen_sources.lock()[0].as_deref(), Some("ja"));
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
}
