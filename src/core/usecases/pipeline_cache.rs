use crate::core::pipeline_execution_result::BgResult;
use crate::core::types::{
    BlockTranslationCache, CachedFrame, CachedTextTranslation, TextTranslationCache,
    TranslationCache,
};
use parking_lot::Mutex;
use std::sync::Arc;

/// Expand per-block translations into per-OCR-line `trans_lines` (`trans_lines.len() == block_sizes.iter().sum()`).
///
/// The overlay renderer groups consecutive OCR lines into one block whenever subsequent indices
/// in `trans_lines` are empty (`""`). Preserving one entry per block followed by `size - 1` empty
/// markers guarantees cached translations render onto the exact latest OCR bounding boxes even
/// when a block's translation contains `\n`.
pub fn align_blocks_to_lines(block_translations: &[String], block_sizes: &[usize]) -> Vec<String> {
    let total_lines: usize = block_sizes.iter().sum();
    let mut trans_lines = Vec::with_capacity(total_lines);
    for (block_idx, &size) in block_sizes.iter().enumerate() {
        if size == 0 {
            continue;
        }
        let text = block_translations
            .get(block_idx)
            .cloned()
            .unwrap_or_default();
        let non_empty = if text.trim().is_empty() {
            "\u{200B}".to_string()
        } else {
            text
        };
        trans_lines.push(non_empty);
        for _ in 1..size {
            trans_lines.push(String::new());
        }
    }
    trans_lines
}

/// Join non-empty block translations for popup / slot summary display.
pub fn build_joined_translation(block_translations: &[String]) -> String {
    block_translations
        .iter()
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn check_cache(
    cache_arc: &Arc<Mutex<TranslationCache>>,
    cache_key: &(u64, (u32, u32), Option<String>, String),
    slot_idx: usize,
    language_version: u32,
    hash: u64,
) -> Option<BgResult> {
    let cache = cache_arc.lock();
    if let Some(cached) = cache.get(cache_key) {
        tracing::debug!(slot = slot_idx, hash = %hash, "Cache hit for whole frame");
        return Some(BgResult::CacheHit {
            slot_idx,
            language_version,
            ocr_text: cached.ocr_text.clone(),
            translated: cached.translated.clone(),
            frame_hash: hash,
            ocr_lines: cached.ocr_lines.clone(),
            trans_lines: cached.trans_lines.clone(),
            yolo_bubbles: cached.yolo_bubbles.clone(),
            detected_source_lang: cached.detected_source_lang.clone(),
        });
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn store_frame_cache(
    cache_arc: &Arc<Mutex<TranslationCache>>,
    cache_key: (u64, (u32, u32), Option<String>, String),
    ocr_text: String,
    translated: String,
    ocr_lines: Vec<crate::core::ports::OcrTextLine>,
    trans_lines: Vec<String>,
    yolo_bubbles: Vec<crate::core::ports::OcrTextLine>,
    detected_source_lang: Option<String>,
    max_cache_entries: usize,
) {
    let mut frame_cache = cache_arc.lock();
    crate::core::utils::enforce_cache_limit(&mut frame_cache, max_cache_entries);
    frame_cache.insert(
        cache_key,
        CachedFrame {
            ocr_text,
            translated,
            ocr_lines,
            trans_lines,
            yolo_bubbles,
            detected_source_lang,
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub fn update_cache(
    cache_arc: &Arc<Mutex<TranslationCache>>,
    text_cache_arc: &Arc<Mutex<TextTranslationCache>>,
    block_cache_arc: &Arc<Mutex<BlockTranslationCache>>,
    frame_cache_key: (u64, (u32, u32), Option<String>, String),
    text_cache_keys: Vec<(u64, usize, Option<String>, String)>,
    block_cache_entries: Vec<((u64, Option<String>, String), String)>,
    ocr_text: String,
    translated: String,
    ocr_lines: Vec<crate::core::ports::OcrTextLine>,
    trans_lines: Vec<String>,
    yolo_bubbles: Vec<crate::core::ports::OcrTextLine>,
    block_translations: Vec<String>,
    detected_source_lang: Option<String>,
    max_cache_entries: usize,
) {
    store_frame_cache(
        cache_arc,
        frame_cache_key,
        ocr_text,
        translated,
        ocr_lines,
        trans_lines,
        yolo_bubbles,
        detected_source_lang.clone(),
        max_cache_entries,
    );

    if !text_cache_keys.is_empty() {
        let mut text_cache = text_cache_arc.lock();
        let entry = CachedTextTranslation {
            block_translations,
            detected_source_lang,
        };
        for key in text_cache_keys {
            crate::core::utils::enforce_cache_limit(&mut text_cache, max_cache_entries);
            text_cache.insert(key, entry.clone());
        }
    }

    if !block_cache_entries.is_empty() {
        let mut block_cache = block_cache_arc.lock();
        for (key, val) in block_cache_entries {
            crate::core::utils::enforce_cache_limit(&mut block_cache, max_cache_entries);
            block_cache.insert(key, val);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_blocks_preserves_multiline_translations_per_block() {
        // Two OCR blocks: block 0 spans 2 OCR lines, block 1 spans 3 OCR lines.
        // Block 0's cached translation itself contains a '\n' — must stay in index 0
        // and leave empty continuation markers so overlay renderer groups lines properly.
        let blocks = vec![
            "สวัสดี\nเพื่อน".to_string(),
            "ไปกันเถอะ".to_string(),
        ];
        let sizes = vec![2, 3];
        let aligned = align_blocks_to_lines(&blocks, &sizes);
        assert_eq!(
            aligned,
            vec!["สวัสดี\nเพื่อน", "", "ไปกันเถอะ", "", ""]
        );
    }

    #[test]
    fn build_joined_translation_skips_empty_segments() {
        let blocks = vec!["First".to_string(), String::new(), "Third".to_string()];
        assert_eq!(build_joined_translation(&blocks), "First\nThird");
    }
}
