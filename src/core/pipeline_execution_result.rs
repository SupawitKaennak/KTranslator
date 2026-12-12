use crate::core::ports::OcrTextLine;
use std::sync::mpsc;

/// Machine-readable worker phase; presentation text is derived at the UI boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerPhase {
    Scanning,
    CorrectingOcr,
    Translating,
}

impl WorkerPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scanning => "Scanning Text...",
            Self::CorrectingOcr => "Correcting OCR with LLM...",
            Self::Translating => "AI Translating...",
        }
    }

    pub fn shows_processing(self) -> bool {
        matches!(self, Self::Scanning | Self::Translating)
    }
}

/// Background workers run outside an egui pass, where the current viewport is
/// unspecified. Wake the root explicitly so it drains worker results and then
/// schedules the affected popup and overlay viewports.
pub(crate) fn wake_root(ctx: &egui::Context) {
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

#[derive(Debug)]
pub struct WorkerMessage {
    pub task_id: u64,
    pub result: BgResult,
}

#[derive(Clone)]
pub struct WorkerSender {
    tx: mpsc::Sender<WorkerMessage>,
    task_id: u64,
}

impl WorkerSender {
    pub fn new(tx: mpsc::Sender<WorkerMessage>, task_id: u64) -> Self {
        Self { tx, task_id }
    }

    pub fn send(&self, result: BgResult) -> Result<(), mpsc::SendError<WorkerMessage>> {
        self.tx.send(WorkerMessage { task_id: self.task_id, result })
    }
}

/// Results from background worker threads sent back to the main UI loop.
#[derive(Debug)]
pub enum BgResult {
    /// Combined OCR + Translation completed successfully.
    Done {
        slot_idx: usize,
        language_version: u32,
        ocr_text: String,
        translated: String,
        frame_hash: u64,
        /// Per-line OCR bounding boxes for positional overlay rendering.
        ocr_lines: Vec<OcrTextLine>,
        /// Translation split by newline, matching ocr_lines length.
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
        /// Auto-detected source language code (present when source_lang = None).
        detected_source_lang: Option<String>,
    },
    /// The captured frame is identical to the previous one — skip API call.
    Unchanged { slot_idx: usize, language_version: u32 },
    /// The screen is changing. Update the stable hash tracker and skip API.
    HashChanged { slot_idx: usize, language_version: u32, new_hash: u64 },
    /// The screen is stable but we are waiting for the debounce duration.
    WaitingDebounce { slot_idx: usize, language_version: u32 },
    /// The frame matches a cached translation.
    CacheHit {
        slot_idx: usize,
        language_version: u32,
        ocr_text: String,
        translated: String,
        frame_hash: u64,
        ocr_lines: Vec<OcrTextLine>,
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
        detected_source_lang: Option<String>,
    },
    /// Recognized source text is available while this task continues translating.
    OcrPreview { slot_idx: usize, language_version: u32, ocr_text: String },
    /// Direct status update for the UI spinner/label
    StatusUpdate { slot_idx: usize, language_version: u32, phase: WorkerPhase },
    /// An error occurred during OCR / Translation.
    Error {
        slot_idx: usize,
        language_version: u32,
        err: crate::core::provider_error::ProviderError,
    },
}

impl BgResult {
    pub fn set_slot_idx(&mut self, index: usize) {
        match self {
            Self::Done { slot_idx, .. } | Self::Unchanged { slot_idx, .. }
            | Self::HashChanged { slot_idx, .. } | Self::WaitingDebounce { slot_idx, .. }
            | Self::CacheHit { slot_idx, .. } | Self::OcrPreview { slot_idx, .. } | Self::StatusUpdate { slot_idx, .. }
            | Self::Error { slot_idx, .. } => *slot_idx = index,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn worker_wakes_root_even_after_a_child_viewport_was_rendered() {
        let ctx = egui::Context::default();
        let child = egui::ViewportId::from_hash_of("popup_test");
        let mut input = egui::RawInput { viewport_id: child, ..Default::default() };
        input.viewports.insert(child, Default::default());
        let _ = ctx.run(input, |_| {});

        let requested = Arc::new(Mutex::new(Vec::new()));
        let recorded = requested.clone();
        ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.viewport_id));
        std::thread::spawn(move || wake_root(&ctx)).join().unwrap();
        assert_eq!(*requested.lock().unwrap(), vec![egui::ViewportId::ROOT]);
    }

    #[test]
    fn background_wake_does_not_create_a_closed_settings_viewport() {
        fn render_child(wake_settings: bool) -> egui::FullOutput {
            let ctx = egui::Context::default();
            ctx.set_embed_viewports(false);
            let child = egui::ViewportId::from_hash_of("frame_live_0");
            let settings = egui::ViewportId::from_hash_of("settings_viewport");
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                ctx.show_viewport_deferred(child, egui::ViewportBuilder::default().with_visible(false), |_, _| {});
            });
            if wake_settings {
                ctx.request_repaint_of(settings);
            } else {
                wake_root(&ctx);
            }
            let mut input = egui::RawInput { viewport_id: child, ..Default::default() };
            input.viewports.insert(child, Default::default());
            ctx.run(input, |_| {})
        }
        let settings = egui::ViewportId::from_hash_of("settings_viewport");
        let ghost = render_child(true);
        assert!(ghost.viewport_output.contains_key(&settings), "repainting a closed viewport exposes the ghost window");
        assert!(ghost.viewport_output[&settings].builder.visible.is_none(), "the ghost uses default visibility");
        assert!(!render_child(false).viewport_output.contains_key(&settings), "waking only the root avoids creating the ghost");
    }
}
