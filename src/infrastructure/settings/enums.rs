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
    pub fn folder_name(&self) -> &'static str {
        match self {
            PpocrModelSuite::CnEnMobile => "cn_en_mobile",
            PpocrModelSuite::JapaneseMobile => "mobile_japanese",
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
            PpocrModelSuite::CnEnMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_dict.txt",
            ),
            PpocrModelSuite::JapaneseMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/japan_pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_japan_dict.txt",
            ),
            PpocrModelSuite::KoreanMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/korean_pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_korean_dict.txt",
            ),
            PpocrModelSuite::ThaiMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/th_pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_th_dict.txt",
            ),
            PpocrModelSuite::LatinMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/latin_pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_latin_dict.txt",
            ),
            PpocrModelSuite::CyrillicMobile => (
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/cyrillic_pp-ocrv6_small_rec.onnx",
                "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_cyrillic_dict.txt",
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
}

impl<'de> Deserialize<'de> for TextDetectorMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "None" | "CraftRegion" => Ok(Self::None),
            "YoloBubble" | "YoloFullPageHybrid" => Ok(Self::YoloBubble),
            _ => Err(serde::de::Error::unknown_variant(&value, &["None", "YoloBubble"])),
        }
    }
}

#[cfg(test)]
mod detector_mode_tests {
    use super::TextDetectorMode;

    #[test]
    fn old_detector_settings_migrate_without_losing_other_settings() {
        let craft: crate::infrastructure::settings::Settings = serde_json::from_str(
            r#"{"text_detector":"CraftRegion","dark_mode":false}"#,
        ).unwrap();
        assert_eq!(craft.text_detector, TextDetectorMode::None);
        assert!(!craft.dark_mode);
        let hybrid: TextDetectorMode = serde_json::from_str(r#""YoloFullPageHybrid""#).unwrap();
        assert_eq!(hybrid, TextDetectorMode::YoloBubble);
    }
}
