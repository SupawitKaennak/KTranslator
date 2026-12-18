use serde::{Deserialize, Serialize};

use crate::core::{
    ports::OcrTextLine,
    types::{LanguageTag, Rect, RegionId},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionSlot {
    pub id: RegionId,
    pub display_id: u32,
    pub enabled: bool,
    pub show_frame: bool,
    pub rect: Option<Rect>,
    /// Partially entered manual coordinates before a valid capture area exists.
    #[serde(skip)]
    pub(crate) manual_rect_draft: Option<Rect>,
    pub source_lang: Option<LanguageTag>, // None = auto
    pub target_lang: LanguageTag,
    #[serde(skip)]
    pub stable_hash: u64,
    #[serde(skip)]
    pub stable_since_ms: u64,
    pub refresh_ms: u64,
    pub last_ocr_text: String,
    pub last_translation: String,
    /// Per-line OCR results with bounding boxes (image-pixel coordinates).
    /// Used by the positional overlay to place translated text at the right position.
    #[serde(skip)]
    pub last_ocr_lines: Vec<OcrTextLine>,
    #[serde(skip)]
    pub displayed_frame_hash: u64,
    /// Translation split by newline, matched index-for-index with last_ocr_lines.
    #[serde(skip)]
    pub last_trans_lines: Vec<String>,
    #[serde(skip)]
    pub last_yolo_bubbles: Vec<OcrTextLine>,
    /// OCR preview is transient and may not yet have a translation.
    #[serde(skip)]
    pub pending_text: String,
    #[serde(skip)]
    pub pending_translation: bool,
    pub next_tick_at_ms: u64,
    pub translate_backoff_ms: u64,
    pub translate_next_try_at_ms: u64,
    pub popup_open: bool,
    pub overlay_mode: bool,
    #[serde(skip)]
    pub language_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppModel {
    pub running: bool,
    pub slots: Vec<RegionSlot>,
    #[serde(skip)]
    pub download_progress: crate::core::types::DownloadProgress,
}

impl Default for RegionSlot {
    fn default() -> Self {
        Self {
            id: RegionId(0),
            display_id: 0,
            enabled: false,
            show_frame: false,
            rect: None,
            manual_rect_draft: None,
            source_lang: None,
            target_lang: LanguageTag("en".to_string()),
            stable_hash: 0,
            stable_since_ms: 0,
            refresh_ms: 0,
            last_ocr_text: String::new(),
            last_translation: String::new(),
            last_ocr_lines: Vec::new(),
            displayed_frame_hash: 0,
            last_trans_lines: Vec::new(),
            last_yolo_bubbles: Vec::new(),
            pending_text: String::new(),
            pending_translation: false,
            next_tick_at_ms: 0,
            translate_backoff_ms: 0,
            translate_next_try_at_ms: 0,
            popup_open: false,
            overlay_mode: false,
            language_version: 0,
        }
    }
}

impl RegionSlot {
    /// Schedule a fresh capture for a moved/resized region and reject old worker results.
    pub fn set_capture_rect(&mut self, rect: Rect) -> bool {
        let rect = rect.snap_to_pixels();
        if self.rect == Some(rect) {
            return false;
        }
        self.rect = Some(rect);
        self.language_version = self.language_version.wrapping_add(1);
        self.stable_hash = 0;
        self.stable_since_ms = 0;
        self.next_tick_at_ms = 0;
        self.pending_text.clear();
        self.pending_translation = false;
        true
    }
}

#[cfg(test)]
mod capture_rect_tests {
    use super::*;

    #[test]
    fn changed_region_schedules_immediately_and_invalidates_previous_work() {
        let mut slot = RegionSlot::default();
        let first = Rect {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 50.0,
        };
        assert!(slot.set_capture_rect(first));
        slot.next_tick_at_ms = 99_999;
        slot.stable_hash = 123;
        slot.stable_since_ms = 456;
        slot.pending_text = "old region".into();
        slot.pending_translation = true;
        let old_version = slot.language_version;
        assert!(slot.set_capture_rect(Rect { x: 40.0, ..first }));
        assert_eq!(slot.language_version, old_version.wrapping_add(1));
        assert_eq!(slot.next_tick_at_ms, 0);
        assert_eq!(slot.stable_hash, 0);
        assert_eq!(slot.stable_since_ms, 0);
        assert!(!slot.pending_translation);
        assert!(slot.pending_text.is_empty());
        slot.next_tick_at_ms = 321;
        assert!(!slot.set_capture_rect(Rect { x: 40.0, ..first }));
        assert_eq!(slot.next_tick_at_ms, 321);
    }
}

impl AppModel {
    pub fn new_default() -> Self {
        Self {
            running: false,
            slots: vec![RegionSlot::default()],
            download_progress: crate::core::types::DownloadProgress::default(),
        }
    }
    pub fn add_slot(&mut self) -> usize {
        let new_idx = self.slots.len();
        self.slots.push(RegionSlot {
            id: RegionId(new_idx),
            ..RegionSlot::default()
        });
        new_idx
    }
}

// ---------------------------------------------------------------------------
// Runtime state for each translation slot
// ---------------------------------------------------------------------------

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicIsize;

/// Translation result waiting for `stability_threshold_frames` identical checks before rendering.
#[derive(Debug, Clone)]
pub struct PendingStableResult {
    pub ocr_text: String,
    pub translated: String,
    pub frame_hash: u64,
    pub ocr_lines: Vec<OcrTextLine>,
    pub trans_lines: Vec<String>,
    pub yolo_bubbles: Vec<OcrTextLine>,
    pub detected_source_lang: Option<String>,
}

pub struct SlotRuntimeState {
    pub diagnostics: Arc<Mutex<crate::core::pipeline_diagnostics::RegionDiagnostics>>,
    /// True if the slot has a background task running (capture or API)
    pub busy: bool,
    /// Timestamp (ms) when `busy` was last set to true — used for timeout recovery
    pub busy_since_ms: u64,
    pub busy_timeout_reported: bool,
    pub active_version: Option<u32>,
    pub active_task: Option<u64>,
    /// True if the slot is currently waiting for an AI response
    pub processing: bool,
    /// Bypass cached and reviewed translations until this region has been translated again.
    pub force_retranslate: bool,
    /// Whether the current task reached the translation provider.
    pub retranslation_started: bool,
    /// Human-readable status shown in the UI
    pub status: String,
    /// Last auto-detected source language tag when slot.source_lang is None
    pub last_detected_source_lang: Option<String>,
    /// Hash of the last captured frame to detect changes
    pub last_hash: u64,
    /// Native HWND of the overlay window for Win32 transparency
    pub overlay_hwnd: Arc<AtomicIsize>,
    /// Native HWND of the live frame border window
    pub frame_live_hwnd: Arc<AtomicIsize>,
    /// Track language changes to invalidate caches
    pub last_langs: (Option<String>, String),
    pub last_ppocr_model: Option<crate::core::settings::PpocrModelSuite>,
    /// Time when the screen first became unstable.
    /// Used to force a translation if it never settles (e.g. in games).
    pub first_unstable_at: u64,
    /// Pristine copy of the last captured frame buffer stored locally in RAM for real-time Preview rendering
    pub last_frame: Arc<Mutex<Option<crate::core::ports::FrameRgba>>>,
    pub adaptive_inpaint: Arc<Mutex<crate::core::usecases::adaptive_inpaint::AdaptiveState>>,

    // ── Realtime Stability Trackers ──
    pub last_stable_ocr_text: String,
    pub identical_frames_count: u32,
    pub pending_result: Option<PendingStableResult>,
    pub text_stability: Option<crate::core::text_stability::TextWaitSnapshot>,
    pub last_seen_text_at_ms: u64,
    pub persistent_translation: Arc<Mutex<Option<String>>>,
    pub persistent_ocr_lines: Arc<Mutex<Vec<OcrTextLine>>>,
    pub persistent_trans_lines: Arc<Mutex<Vec<String>>>,
    /// Number of consecutive errors for exponential backoff calculation
    pub error_streak: u32,
    /// Recent translated segments for low-token contextual translation
    pub recent_translations: VecDeque<String>,
    /// ID of the active error shown in the UI for this slot
    pub active_error_id: Option<usize>,
    /// The visual rectangle of the frame, updated continuously during dragging
    pub visual_rect: Arc<Mutex<Option<Rect>>>,
}

impl SlotRuntimeState {
    pub fn new() -> Self {
        Self {
            diagnostics: Arc::new(Mutex::new(
                crate::core::pipeline_diagnostics::RegionDiagnostics::default(),
            )),
            busy: false,
            busy_since_ms: 0,
            busy_timeout_reported: false,
            active_version: None,
            active_task: None,
            processing: false,
            force_retranslate: false,
            retranslation_started: false,
            status: "Idle".to_string(),
            last_detected_source_lang: None,
            last_hash: 0,
            overlay_hwnd: Arc::new(AtomicIsize::new(0)),
            frame_live_hwnd: Arc::new(AtomicIsize::new(0)),
            last_langs: (None, String::new()),
            last_ppocr_model: None,
            first_unstable_at: 0,
            last_frame: Arc::new(Mutex::new(None)),
            adaptive_inpaint: Arc::new(Mutex::new(
                crate::core::usecases::adaptive_inpaint::AdaptiveState::default(),
            )),
            last_stable_ocr_text: String::new(),
            identical_frames_count: 0,
            pending_result: None,
            text_stability: None,
            last_seen_text_at_ms: 0,
            persistent_translation: Arc::new(Mutex::new(None)),
            persistent_ocr_lines: Arc::new(Mutex::new(Vec::new())),
            persistent_trans_lines: Arc::new(Mutex::new(Vec::new())),
            error_streak: 0,
            recent_translations: VecDeque::new(),
            active_error_id: None,
            visual_rect: Arc::new(Mutex::new(None)),
        }
    }
}
