use crate::core::ports::OcrTextLine;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegionId(pub usize); // 0..5

/// Smallest selectable capture region, in physical screen pixels.
pub const MIN_REGION_WIDTH_PX: f32 = 32.0;
pub const MIN_REGION_HEIGHT_PX: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Whole physical pixels — avoids jitter between Win32, egui logical space, and the model.
    #[must_use]
    pub fn snap_to_pixels(self) -> Self {
        Self {
            x: self.x.round(),
            y: self.y.round(),
            w: self.w.round().max(1.0),
            h: self.h.round().max(1.0),
        }
    }
}

/// Physical screen pixels → egui logical points, rounded (stable window placement on HiDPI).
#[inline]
pub fn physical_px_to_logical_points(px: f32, ppp: f32) -> f32 {
    (px / ppp).round()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageTag(pub String); // BCP-47-ish: "en", "th", "ja", ...

impl LanguageTag {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadKind {
    MangaOcr,
    Paddle(crate::core::settings::PpocrModelSuite),
    BubbleYolo(crate::core::settings::BubbleYoloModel),
    ComicTextBubble,
    Inpaint,
}

#[derive(Clone, Default, Debug)]
pub struct DownloadProgress {
    pub current_file: String,
    pub progress: f32, // 0.0 to 1.0
    pub is_downloading: bool,
    pub error: Option<String>,
    pub kind: Option<DownloadKind>,
}

#[derive(Debug, Clone)]
pub struct CachedFrame {
    pub ocr_text: String,
    pub translated: String,
    pub ocr_lines: Vec<OcrTextLine>,
    pub trans_lines: Vec<String>,
    pub yolo_bubbles: Vec<OcrTextLine>,
    pub detected_source_lang: Option<String>,
}

/// Cached full-screen text translation preserving per-block boundaries (`block_translations`).
#[derive(Debug, Clone)]
pub struct CachedTextTranslation {
    pub block_translations: Vec<String>,
    pub detected_source_lang: Option<String>,
}

/// Frame cache key: (frame_hash, (width, height), configured_source_lang, target_lang).
pub type TranslationCache =
    indexmap::IndexMap<(u64, (u32, u32), Option<String>, String), CachedFrame>;
/// Text cache key: (text_hash, block_count, configured_source_lang, target_lang).
pub type TextTranslationCache =
    indexmap::IndexMap<(u64, usize, Option<String>, String), CachedTextTranslation>;
/// Per-block cache key: (block_text_hash, configured_source_lang, target_lang) -> block translation.
pub type BlockCacheKey = (u64, Option<String>, String);
pub type BlockTranslationCache = indexmap::IndexMap<BlockCacheKey, String>;
