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

/// Notify the presentation layer when a background result becomes available.
pub type RepaintCallback = std::sync::Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub struct WorkerMessage {
    pub task_id: u64,
    pub result: BgResult,
    pub sent_at: std::time::Instant,
}

#[derive(Clone)]
pub struct WorkerSender {
    tx: mpsc::Sender<WorkerMessage>,
    task_id: u64,
    diagnostics:
        Option<std::sync::Arc<parking_lot::Mutex<super::pipeline_diagnostics::RegionDiagnostics>>>,
}

impl WorkerSender {
    #[cfg(test)]
    pub fn new(tx: mpsc::Sender<WorkerMessage>, task_id: u64) -> Self {
        Self {
            tx,
            task_id,
            diagnostics: None,
        }
    }

    pub fn tracked(
        tx: mpsc::Sender<WorkerMessage>,
        task_id: u64,
        diagnostics: std::sync::Arc<
            parking_lot::Mutex<super::pipeline_diagnostics::RegionDiagnostics>,
        >,
    ) -> Self {
        diagnostics.lock().queued(task_id);
        Self {
            tx,
            task_id,
            diagnostics: Some(diagnostics),
        }
    }

    pub fn started(&self) {
        if let Some(d) = &self.diagnostics {
            d.lock().started(self.task_id);
        }
    }

    pub fn captured(&self, elapsed: std::time::Duration) {
        if let Some(d) = &self.diagnostics {
            d.lock().captured(self.task_id, elapsed);
        }
    }

    pub fn corrected(&self, elapsed: std::time::Duration) {
        if let Some(d) = &self.diagnostics {
            d.lock().corrected(self.task_id, elapsed);
        }
    }

    pub fn stability_wait(&self, elapsed: std::time::Duration) {
        if let Some(d) = &self.diagnostics {
            d.lock().stability_wait(self.task_id, elapsed);
        }
    }

    pub fn send(&self, result: BgResult) -> Result<(), mpsc::SendError<WorkerMessage>> {
        if let Some(d) = &self.diagnostics {
            d.lock().sent(self.task_id, &result);
        }
        self.tx.send(WorkerMessage {
            task_id: self.task_id,
            result,
            sent_at: std::time::Instant::now(),
        })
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
    Unchanged {
        slot_idx: usize,
        language_version: u32,
    },
    /// The screen is changing. Update the stable hash tracker and skip API.
    HashChanged {
        slot_idx: usize,
        language_version: u32,
        new_hash: u64,
    },
    /// The screen is stable but we are waiting for the debounce duration.
    WaitingDebounce {
        slot_idx: usize,
        language_version: u32,
    },
    /// OCR text is still changing or has not been stable for long enough.
    WaitingTextStable {
        slot_idx: usize,
        language_version: u32,
        snapshot: crate::core::text_stability::TextWaitSnapshot,
    },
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
    OcrPreview {
        slot_idx: usize,
        language_version: u32,
        ocr_text: String,
    },
    /// Previously translated blocks with their current OCR positions, while new blocks translate.
    CachedBlocksPreview {
        slot_idx: usize,
        language_version: u32,
        frame_hash: u64,
        ocr_text: String,
        translated: String,
        ocr_lines: Vec<OcrTextLine>,
        trans_lines: Vec<String>,
        yolo_bubbles: Vec<OcrTextLine>,
    },
    /// Direct status update for the UI spinner/label
    StatusUpdate {
        slot_idx: usize,
        language_version: u32,
        phase: WorkerPhase,
    },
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
            Self::Done { slot_idx, .. }
            | Self::Unchanged { slot_idx, .. }
            | Self::HashChanged { slot_idx, .. }
            | Self::WaitingDebounce { slot_idx, .. }
            | Self::WaitingTextStable { slot_idx, .. }
            | Self::CacheHit { slot_idx, .. }
            | Self::OcrPreview { slot_idx, .. }
            | Self::CachedBlocksPreview { slot_idx, .. }
            | Self::StatusUpdate { slot_idx, .. }
            | Self::Error { slot_idx, .. } => *slot_idx = index,
        }
    }
}
