use crate::core::ports::{FrameSource, OcrEngine, Translator};
use crate::core::types::{
    BlockTranslationCache, DownloadProgress, TextTranslationCache, TranslationCache,
};
use crate::infrastructure::platform::PlatformServices;
use crate::infrastructure::settings::OcrEngineType;
use parking_lot::Mutex;
use std::sync::{mpsc, Arc};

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
    pub trigger_tx: mpsc::Sender<OcrEngineType>,
    pub trigger_rx: mpsc::Receiver<OcrEngineType>,
    pub progress_rx: tokio::sync::mpsc::UnboundedReceiver<DownloadProgress>,
    pub progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
}
