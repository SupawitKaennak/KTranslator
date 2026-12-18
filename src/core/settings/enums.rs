use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CaptureMethod {
    #[default]
    Gdi,
    Wgc,
    Dxgi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslationProvider {
    Gemini,
    Groq,
    Ollama,
    CustomOpenAI,
    Google,
    Claude,
    DeepSeek,
    DeepL,
    LmStudio,
    AzureOpenAI,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OcrEngineType {
    #[serde(alias = "CraftDetector")]
    Windows,
    /// Legacy alias — old configs with "Paddle" will deserialize to BuiltinPaddle
    #[serde(alias = "Paddle")]
    BuiltinPaddle,
    MangaOCR,
    BubbleYOLO,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[allow(clippy::enum_variant_names)] // These names are stored in existing settings files.
pub enum PpocrModelSuite {
    #[default]
    CnEnMobile,
    JapaneseMobile,
    KoreanMobile,
    ThaiMobile,
    LatinMobile,
    CyrillicMobile,
}

impl PpocrModelSuite {
    pub fn canonical(self) -> Self {
        match self {
            Self::JapaneseMobile => Self::CnEnMobile,
            other => other,
        }
    }

    pub fn folder_name(&self) -> &'static str {
        match self {
            PpocrModelSuite::CnEnMobile => "cn_en_mobile",
            // Older settings used a separate Japanese choice. PP-OCRv6 Small
            // already covers Japanese, so reuse the same installed model.
            PpocrModelSuite::JapaneseMobile => "cn_en_mobile",
            PpocrModelSuite::KoreanMobile => "mobile_korean",
            PpocrModelSuite::ThaiMobile => "mobile_thai",
            PpocrModelSuite::LatinMobile => "mobile_latin",
            PpocrModelSuite::CyrillicMobile => "mobile_cyrillic",
        }
    }

    /// Returns (rec_url, dict_url) for this model suite.
    /// The detection model URL is shared across all suites and lives in PPOCR_MOBILE_MODELS[0].
    pub fn get_urls(&self) -> (&'static str, &'static str) {
        match self {
            PpocrModelSuite::CnEnMobile | PpocrModelSuite::JapaneseMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_dict.txt",
            ),
            PpocrModelSuite::KoreanMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/korean_pp-ocrv5_mobile_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/ppocrv5_korean_dict.txt",
            ),
            PpocrModelSuite::ThaiMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/th_pp-ocrv5_mobile_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/ppocrv5_th_dict.txt",
            ),
            PpocrModelSuite::LatinMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/latin_pp-ocrv5_mobile_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/ppocrv5_latin_dict.txt",
            ),
            PpocrModelSuite::CyrillicMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/cyrillic_pp-ocrv5_mobile_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/ppocrv5_cyrillic_dict.txt",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OcrMode {
    Game,
    Manga,
    Document,
}

/// Controls how the overlay background is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InpaintMode {
    /// Use the manual bg/text color pickers (default behaviour).
    #[default]
    Manual,
    /// Sample background color from surrounding pixels — great for manga.
    /// Text color is chosen automatically for maximum contrast.
    AutoSample,
    /// Color-based text masking followed by Hayai inpainting.
    Adaptive,
    /// Blur the captured background behind the translated text.
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    System,
    Thai,
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChineseConversionMode {
    None,
    SimplifiedToTraditional,
    TraditionalToSimplified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThaiSegmentationMode {
    Standard,
    DictionaryAssisted,
    SyllableLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TextDetectorMode {
    /// No text detector — OCR runs on full frame or user-defined region
    None,
    /// YOLO Bubble Detector — optimized for manga/comic speech bubbles
    YoloBubble,
    /// RT-DETR comic bubbles and free text.
    ComicTextBubble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BubbleYoloModel {
    #[default]
    Nano,
    Small,
}

impl BubbleYoloModel {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Nano => "yolo26n.onnx",
            Self::Small => "yolo26s.onnx",
        }
    }
}

impl<'de> Deserialize<'de> for TextDetectorMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "None" | "CraftRegion" => Ok(Self::None),
            "YoloBubble" | "YoloFullPageHybrid" => Ok(Self::YoloBubble),
            "ComicTextBubble" => Ok(Self::ComicTextBubble),
            _ => Err(serde::de::Error::unknown_variant(
                &value,
                &["None", "YoloBubble", "ComicTextBubble"],
            )),
        }
    }
}

#[cfg(test)]
mod detector_mode_tests {
    use super::{BubbleYoloModel, TextDetectorMode};

    #[test]
    fn old_detector_settings_migrate_without_losing_other_settings() {
        let craft: crate::core::settings::Settings =
            serde_json::from_str(r#"{"text_detector":"CraftRegion","dark_mode":false}"#).unwrap();
        assert_eq!(craft.text_detector, TextDetectorMode::None);
        assert!(!craft.dark_mode);
        assert_eq!(craft.bubble_yolo_model, BubbleYoloModel::Nano);
        let hybrid: TextDetectorMode = serde_json::from_str(r#""YoloFullPageHybrid""#).unwrap();
        assert_eq!(hybrid, TextDetectorMode::YoloBubble);
    }

    #[test]
    fn yolo_model_selection_round_trips() {
        let settings = crate::core::settings::Settings {
            bubble_yolo_model: BubbleYoloModel::Small,
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let decoded: crate::core::settings::Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.bubble_yolo_model, BubbleYoloModel::Small);
    }

    #[test]
    fn comic_detector_selection_round_trips() {
        let value = TextDetectorMode::ComicTextBubble;
        let encoded = serde_json::to_string(&value).unwrap();
        assert_eq!(
            serde_json::from_str::<TextDetectorMode>(&encoded).unwrap(),
            value
        );
    }
}

#[cfg(test)]
mod ppocr_model_tests {
    use super::PpocrModelSuite;

    #[test]
    fn legacy_japanese_setting_reuses_multilingual_model() {
        let legacy: PpocrModelSuite = serde_json::from_str("\"JapaneseMobile\"").unwrap();
        assert_eq!(legacy.canonical(), PpocrModelSuite::CnEnMobile);
        assert_eq!(
            legacy.folder_name(),
            PpocrModelSuite::CnEnMobile.folder_name()
        );
        assert_eq!(legacy.get_urls(), PpocrModelSuite::CnEnMobile.get_urls());
    }

    #[test]
    fn language_models_use_matching_v5_dictionaries() {
        for (suite, model_name, dict_name) in [
            (
                PpocrModelSuite::ThaiMobile,
                "th_pp-ocrv5_mobile_rec.onnx",
                "ppocrv5_th_dict.txt",
            ),
            (
                PpocrModelSuite::KoreanMobile,
                "korean_pp-ocrv5_mobile_rec.onnx",
                "ppocrv5_korean_dict.txt",
            ),
            (
                PpocrModelSuite::LatinMobile,
                "latin_pp-ocrv5_mobile_rec.onnx",
                "ppocrv5_latin_dict.txt",
            ),
            (
                PpocrModelSuite::CyrillicMobile,
                "cyrillic_pp-ocrv5_mobile_rec.onnx",
                "ppocrv5_cyrillic_dict.txt",
            ),
        ] {
            let (model, dictionary) = suite.get_urls();
            assert!(model.contains("/v0.3.0/") && model.ends_with(model_name));
            assert!(dictionary.contains("/v0.3.0/") && dictionary.ends_with(dict_name));
        }
    }
}
