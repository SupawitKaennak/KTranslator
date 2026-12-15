use crate::core::ports::{FrameSource, OcrEngine, Translator};
use crate::core::types::{
    BlockTranslationCache, DownloadProgress, TextTranslationCache, TranslationCache,
};
use crate::infrastructure::platform::PlatformServices;
use crate::infrastructure::settings::PpocrModelSuite;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};

/// Serializes asynchronous saves and rejects snapshots superseded by edits.
#[derive(Default)]
pub struct SettingsSaveState {
    gate: Mutex<()>,
    revision: AtomicU64,
    saved: AtomicU64,
}

impl SettingsSaveState {
    pub fn mark_changed(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    pub fn needs_save(&self) -> bool {
        self.saved.load(Ordering::Acquire) != self.revision()
    }
    pub fn save_if_current(
        &self,
        revision: u64,
        save: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<bool> {
        let _guard = self.gate.lock();
        if self.revision() != revision {
            return Ok(false);
        }
        save()?;
        self.saved.store(revision, Ordering::Release);
        Ok(true)
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;
    #[test]
    fn stale_settings_save_cannot_overwrite_a_newer_snapshot() {
        let state = SettingsSaveState::default();
        state.mark_changed();
        let old = state.revision();
        state.mark_changed();
        assert!(
            !state
                .save_if_current(old, || panic!("stale save ran"))
                .unwrap()
        );
        assert!(state.needs_save());
        assert!(state.save_if_current(state.revision(), || Ok(())).unwrap());
        assert!(!state.needs_save());
        state.mark_changed();
        assert!(
            state
                .save_if_current(state.revision(), || Err(anyhow::anyhow!("save failed")))
                .is_err()
        );
        assert!(state.needs_save());
    }
}

pub struct PipelineServices {
    pub capture: Arc<dyn FrameSource>,
    pub platform: Arc<dyn PlatformServices>,
    pub ocr_engine: Arc<dyn OcrEngine>,
    pub translator: Option<Arc<dyn Translator + Send + Sync>>,
}

pub struct AppCaches {
    pub translation: Arc<Mutex<TranslationCache>>,
    pub text_translation: Arc<Mutex<TextTranslationCache>>,
    pub block_translation: Arc<Mutex<BlockTranslationCache>>,
}

pub struct DownloadManager {
    pub trigger_tx: mpsc::Sender<ModelDownloadRequest>,
    pub trigger_rx: mpsc::Receiver<ModelDownloadRequest>,
    pub progress_rx: tokio::sync::mpsc::UnboundedReceiver<DownloadProgress>,
    pub progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
}

#[derive(Clone, Copy, Debug)]
pub enum ModelDownloadRequest {
    MangaOcr,
    Paddle(PpocrModelSuite),
    BubbleYolo(crate::core::settings::BubbleYoloModel),
    Inpaint,
}
