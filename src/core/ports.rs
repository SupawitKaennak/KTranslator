use crate::core::types::{LanguageTag, Rect};

#[derive(Debug, Clone)]
pub struct FrameRgba {
    pub width: u32,
    pub height: u32,
    pub data: std::sync::Arc<Vec<u8>>, // RGBA8
}

/// One line of OCR-recognised text together with its bounding box in
/// image-pixel coordinates (origin = top-left of the captured frame).
/// Used by the positional overlay to render translated text at the same
/// position as the original source text.
#[derive(Debug, Clone, Default)]
pub struct OcrTextLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub bubble_idx: Option<usize>, // Track parent YOLO bubble to prevent background merging
}

/// A block of OCR text grouped together (e.g. a paragraph or speech bubble).
#[derive(Debug, Clone, Default)]
pub struct OcrTextBlock {
    pub lines: Vec<OcrTextLine>,
    pub source_text: String,
}

pub trait FrameSource: Send + Sync {
    fn capture_rect(&self, rect: Rect, display_id: u32) -> anyhow::Result<FrameRgba>;
}

pub trait OcrEngine: Send + Sync {
    fn recognize_lines(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<Vec<OcrTextLine>>;

    /// Recognize OCR lines and optionally return the language tag detected by the OCR engine.
    fn recognize_lines_with_lang(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        Ok((self.recognize_lines(frame, lang_hint)?, None))
    }

    /// `input_scale` is the upscale already applied by the image pipeline.
    /// Returned coordinates remain relative to the supplied frame.
    fn recognize_lines_with_scale(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
        _input_scale: f32,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        self.recognize_lines_with_lang(frame, lang_hint)
    }
}

pub trait Translator: Send + Sync {
    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
    ) -> anyhow::Result<String>;

    /// Optional separator suitable for passing distinct blocks through a
    /// provider that translates raw text without its own structured prompt.
    fn batch_segment_separator(&self) -> Option<&'static str> { None }

    /// LLM providers can receive glossary instructions separately from source text.
    fn supports_glossary_guidance(&self) -> bool { false }

    fn translate_with_guidance(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
        _guidance: &str,
    ) -> anyhow::Result<String> {
        self.translate(text, source, target, context_hint)
    }

    /// Optional: Post-process OCR text to fix character recognition errors based on language context.
    /// Default implementation simply returns the input text unmodified.
    fn correct_text(&self, text: &str, _lang_hint: Option<&LanguageTag>) -> anyhow::Result<String> {
        Ok(text.to_string())
    }

}
