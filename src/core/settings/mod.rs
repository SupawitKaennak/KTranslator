pub mod enums;
pub mod image_processing;
pub mod performance;
pub mod rules;
pub mod text_processing;
pub mod translation;

pub use enums::*;
pub use image_processing::*;
pub use performance::*;
pub use rules::*;
pub use text_processing::*;
pub use translation::*;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider: TranslationProvider,
    pub ocr_mode: OcrMode,
    pub game_ocr_engine: OcrEngineType,
    pub manga_ocr_engine: OcrEngineType,
    pub document_ocr_engine: OcrEngineType,
    #[serde(skip)]
    // Legacy field — engine is now selected per-mode (game/manga/document_ocr_engine)
    pub ocr_engine: OcrEngineType,
    pub ppocr_model: PpocrModelSuite,
    pub paddle_page_tiling: bool,
    #[serde(skip_serializing)]
    pub gemini_api_key: String,
    pub gemini_model: String,
    #[serde(skip_serializing)]
    pub groq_api_key: String,
    pub groq_model: String,
    pub groq_base_url: String,
    pub ollama_url: String,
    pub ollama_model: String,
    pub custom_openai_url: String,
    #[serde(skip_serializing)]
    pub custom_openai_api_key: String,
    pub custom_openai_model: String,
    pub custom_openai_use_list: bool,
    #[serde(skip_serializing)]
    pub claude_api_key: String,
    pub claude_model: String,
    pub claude_base_url: String,
    #[serde(skip_serializing)]
    pub deepseek_api_key: String,
    pub deepseek_model: String,
    pub deepseek_base_url: String,
    #[serde(skip_serializing)]
    pub deepl_api_key: String,
    pub deepl_base_url: String,
    pub lm_studio_url: String,
    pub lm_studio_model: String,
    pub azure_openai_url: String,
    #[serde(skip_serializing)]
    pub azure_openai_api_key: String,
    pub azure_deployment_name: String,
    pub azure_api_version: String,
    pub dark_mode: bool,
    pub smart_merge: bool,
    /// Manga previously always merged, independently of `smart_merge`.
    pub manga_smart_merge: bool,
    pub enable_llm_ocr_correction: bool,
    // Overlay Customization
    pub overlay_bg_color: [u8; 4],
    pub overlay_text_color: [u8; 4],
    pub overlay_text_outline_enabled: bool,
    pub overlay_text_outline_color: [u8; 4],
    pub overlay_text_outline_width: f32,
    pub overlay_font_size: f32,
    pub overlay_auto_font_size: bool,
    pub overlay_keep_source_position: bool,
    pub overlay_follow_text_geometry: bool,
    pub overlay_padding: f32,
    pub overlay_corner_radius: f32,
    pub overlay_text_align: TextAlign,
    pub inpaint_mode: InpaintMode,

    pub use_yolo_bubble: bool,
    pub show_yolo_debug_borders: bool,
    pub text_detector: TextDetectorMode,
    pub bubble_yolo_model: BubbleYoloModel,

    pub ui_language: UiLanguage,
    pub hide_from_capture: bool,
    pub capture_method: CaptureMethod,

    pub img_proc: ImageProcessingSettings,
    pub txt_proc: TextProcessingSettings,
    pub regex_rules: Vec<RegexRule>,
    pub glossary_entries: Vec<GlossaryEntry>,
    /// Whether newly translated text is written to the local history journal.
    pub history_recording_enabled: bool,
    /// Runtime-only notification that an approved history entry changed.
    #[serde(skip)]
    pub translation_history_revision: u64,
    pub trans_behavior: TranslationBehaviorSettings,
    pub realtime: RealtimeStabilitySettings,
    pub perf: PerformanceSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: TranslationProvider::Gemini,
            ocr_mode: OcrMode::Game,
            game_ocr_engine: OcrEngineType::Windows,
            manga_ocr_engine: OcrEngineType::BuiltinPaddle,
            document_ocr_engine: OcrEngineType::Windows,
            ocr_engine: OcrEngineType::Windows,
            ppocr_model: PpocrModelSuite::CnEnMobile,
            paddle_page_tiling: false,
            gemini_api_key: String::new(),
            gemini_model: "gemini-2.0-flash".to_string(),
            groq_api_key: String::new(),
            groq_model: "llama-3.3-70b-versatile".to_string(),
            groq_base_url: "https://api.groq.com/openai/v1".to_string(),
            ollama_url: "http://localhost:11434".to_string(),
            ollama_model: "llama3.2:1b".to_string(),
            custom_openai_url: "https://api.openai.com/v1".to_string(),
            custom_openai_api_key: String::new(),
            custom_openai_model: "gpt-4o-mini".to_string(),
            custom_openai_use_list: false,
            claude_api_key: String::new(),
            claude_model: "claude-3-5-sonnet-latest".to_string(),
            claude_base_url: "https://api.anthropic.com/v1".to_string(),
            deepseek_api_key: String::new(),
            deepseek_model: "deepseek-chat".to_string(),
            deepseek_base_url: "https://api.deepseek.com".to_string(),
            deepl_api_key: String::new(),
            deepl_base_url: "https://api-free.deepl.com/v2".to_string(),
            lm_studio_url: "http://localhost:1234/v1".to_string(),
            lm_studio_model: String::new(),
            azure_openai_url: String::new(),
            azure_openai_api_key: String::new(),
            azure_deployment_name: String::new(),
            azure_api_version: "2024-02-01".to_string(),
            dark_mode: true,
            smart_merge: false,
            manga_smart_merge: true,
            enable_llm_ocr_correction: false,
            overlay_bg_color: [0, 0, 0, 180], // Semi-transparent black
            overlay_text_color: [255, 255, 255, 255], // White
            overlay_text_outline_enabled: false,
            overlay_text_outline_color: [255, 255, 255, 255],
            overlay_text_outline_width: 1.0,
            overlay_font_size: 14.0,
            overlay_auto_font_size: true,
            overlay_keep_source_position: true,
            overlay_follow_text_geometry: false,
            overlay_padding: 4.0,
            overlay_corner_radius: 4.0,
            overlay_text_align: TextAlign::Center,
            inpaint_mode: InpaintMode::Manual,
            use_yolo_bubble: false,
            show_yolo_debug_borders: false,
            text_detector: TextDetectorMode::None,
            bubble_yolo_model: BubbleYoloModel::default(),
            ui_language: UiLanguage::System,
            hide_from_capture: true,
            capture_method: CaptureMethod::default(),
            img_proc: ImageProcessingSettings::default(),
            txt_proc: TextProcessingSettings::default(),
            regex_rules: vec![],
            glossary_entries: vec![],
            history_recording_enabled: true,
            translation_history_revision: 0,
            trans_behavior: TranslationBehaviorSettings::default(),
            realtime: RealtimeStabilitySettings::default(),
            perf: PerformanceSettings::default(),
        }
    }
}

impl Settings {
    /// All inputs consumed by TranslatorFactory. Changing any of them requires
    /// replacing the existing adapter and invalidating its cached results.
    pub fn translator_config_changed(&self, other: &Self) -> bool {
        self.provider != other.provider
            || self.trans_behavior != other.trans_behavior
            || self.gemini_api_key != other.gemini_api_key
            || self.gemini_model != other.gemini_model
            || self.groq_api_key != other.groq_api_key
            || self.groq_model != other.groq_model
            || self.groq_base_url != other.groq_base_url
            || self.ollama_url != other.ollama_url
            || self.ollama_model != other.ollama_model
            || self.custom_openai_url != other.custom_openai_url
            || self.custom_openai_api_key != other.custom_openai_api_key
            || self.custom_openai_model != other.custom_openai_model
            || self.claude_api_key != other.claude_api_key
            || self.claude_model != other.claude_model
            || self.claude_base_url != other.claude_base_url
            || self.deepseek_api_key != other.deepseek_api_key
            || self.deepseek_model != other.deepseek_model
            || self.deepseek_base_url != other.deepseek_base_url
            || self.deepl_api_key != other.deepl_api_key
            || self.deepl_base_url != other.deepl_base_url
            || self.lm_studio_url != other.lm_studio_url
            || self.lm_studio_model != other.lm_studio_model
            || self.azure_openai_url != other.azure_openai_url
            || self.azure_openai_api_key != other.azure_openai_api_key
            || self.azure_deployment_name != other.azure_deployment_name
            || self.azure_api_version != other.azure_api_version
    }

    pub fn smart_merge_enabled(&self) -> bool {
        match self.ocr_mode {
            OcrMode::Manga => self.manga_smart_merge,
            OcrMode::Game | OcrMode::Document => self.smart_merge,
        }
    }

    pub fn smart_merge_setting_mut(&mut self) -> &mut bool {
        match self.ocr_mode {
            OcrMode::Manga => &mut self.manga_smart_merge,
            OcrMode::Game | OcrMode::Document => &mut self.smart_merge,
        }
    }

    /// Reset all settings to factory defaults while keeping stored API keys.
    pub fn reset_preserving_secrets(&self) -> Self {
        Settings {
            gemini_api_key: self.gemini_api_key.clone(),
            groq_api_key: self.groq_api_key.clone(),
            custom_openai_api_key: self.custom_openai_api_key.clone(),
            claude_api_key: self.claude_api_key.clone(),
            deepseek_api_key: self.deepseek_api_key.clone(),
            deepl_api_key: self.deepl_api_key.clone(),
            azure_openai_api_key: self.azure_openai_api_key.clone(),
            ..Settings::default()
        }
    }
}
