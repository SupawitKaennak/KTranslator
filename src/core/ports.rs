use crate::core::types::{LanguageTag, Rect};

#[derive(Debug, Clone)]
pub struct FrameRgba {
    pub width: u32,
    pub height: u32,
    pub data: std::sync::Arc<Vec<u8>>, // RGBA8
}

/// A detected speech-bubble region in source-frame coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BubbleRegion {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

/// Detect speech-bubble regions without exposing a particular model to the pipeline.
pub trait BubbleDetector: Send + Sync {
    fn detect(&self, frame: &FrameRgba) -> anyhow::Result<Vec<BubbleRegion>>;
}

/// Operating-system services required by the translation workflow.
pub trait PlatformServices: Send + Sync {
    fn find_window_by_title(&self, title: &str) -> Option<isize>;
    fn boost_process_priority(&self);
    fn segment_thai(&self, text: &str, mode: crate::core::settings::ThaiSegmentationMode)
    -> String;
    fn set_window_capture_exclusion(&self, hwnd: isize, hide: bool);
}

/// Approved translation lookup and asynchronous history recording.
pub trait TranslationHistory: Send + Sync {
    fn recording_token(&self) -> Option<u64>;
    fn approved(
        &self,
        source_lang: &str,
        target_lang: &str,
        sources: &[&str],
    ) -> Option<Vec<Option<String>>>;
    fn record(
        &self,
        token: Option<u64>,
        source_lang: &str,
        target_lang: &str,
        pairs: &[(&str, &str)],
        notify: Box<dyn FnOnce() + Send>,
    ) -> anyhow::Result<()>;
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
    /// OCR polygon in image pixels, ordered top-left, top-right, bottom-right, bottom-left.
    pub quad: Option<[[f32; 2]; 4]>,
    pub bubble_idx: Option<usize>, // Track parent YOLO bubble to prevent background merging
}

impl OcrTextLine {
    /// Undo the deskew image's destination-to-source pixel mapping.
    pub fn undo_deskew(&mut self, radians: f32, width: u32, height: u32) {
        if radians == 0.0 {
            return;
        }
        let center = [width as f32 / 2.0, height as f32 / 2.0];
        let (sin, cos) = radians.sin_cos();
        let mut points = self.quad.unwrap_or([
            [self.x, self.y],
            [self.x + self.w, self.y],
            [self.x + self.w, self.y + self.h],
            [self.x, self.y + self.h],
        ]);
        for point in &mut points {
            let dx = point[0] - center[0];
            let dy = point[1] - center[1];
            *point = [
                cos * dx + sin * dy + center[0],
                -sin * dx + cos * dy + center[1],
            ];
        }
        let min_x = points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let min_y = points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_x = points
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = points
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        (self.x, self.y, self.w, self.h) = (min_x, min_y, max_x - min_x, max_y - min_y);
        if self.quad.is_some() {
            self.quad = Some(points);
        }
    }

    /// Map OCR coordinates from a resized/cropped image to the source frame.
    pub fn remap(&mut self, scale_x: f32, scale_y: f32, offset_x: f32, offset_y: f32) {
        self.x = self.x / scale_x + offset_x;
        self.y = self.y / scale_y + offset_y;
        self.w /= scale_x;
        self.h /= scale_y;
        if let Some(quad) = &mut self.quad {
            for point in quad {
                point[0] = point[0] / scale_x + offset_x;
                point[1] = point[1] / scale_y + offset_y;
            }
        }
    }
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    #[test]
    fn deskew_boxes_return_to_source_before_crop_and_scale_remapping() {
        let mut line = OcrTextLine {
            x: 60.0,
            y: 40.0,
            w: 10.0,
            h: 20.0,
            quad: Some([[60.0, 40.0], [70.0, 40.0], [70.0, 60.0], [60.0, 60.0]]),
            ..Default::default()
        };
        line.undo_deskew(std::f32::consts::FRAC_PI_2, 100, 100);
        line.remap(2.0, 2.0, 10.0, -5.0);
        for (actual, expected) in [line.x, line.y, line.w, line.h]
            .into_iter()
            .zip([30.0, 10.0, 10.0, 5.0])
        {
            assert!((actual - expected).abs() < 0.001);
        }
        let corners = line.quad.unwrap();
        assert!((corners[0][0] - 30.0).abs() < 0.001);
        assert!((corners[0][1] - 15.0).abs() < 0.001);
    }

    #[test]
    fn remap_keeps_quad_aligned_with_crop_and_upscale() {
        let mut line = OcrTextLine {
            x: 20.0,
            y: 40.0,
            w: 80.0,
            h: 40.0,
            quad: Some([[20.0, 40.0], [100.0, 40.0], [100.0, 80.0], [20.0, 80.0]]),
            ..Default::default()
        };
        line.remap(2.0, 4.0, 3.0, 5.0);
        assert_eq!((line.x, line.y, line.w, line.h), (13.0, 15.0, 40.0, 10.0));
        assert_eq!(
            line.quad.unwrap(),
            [[13.0, 15.0], [53.0, 15.0], [53.0, 25.0], [13.0, 25.0]]
        );
    }
}

/// A block of OCR text grouped together (e.g. a paragraph or speech bubble).
#[derive(Debug, Clone, Default)]
pub struct OcrTextBlock {
    pub lines: Vec<OcrTextLine>,
    pub source_text: String,
}

pub trait FrameSource: Send + Sync {
    fn capture_rect(&self, rect: Rect, display_id: u32) -> anyhow::Result<FrameRgba>;
    /// Release long-lived capture resources when translation is stopped.
    fn set_active(&self, _active: bool) {}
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
    /// Whether this provider can detect the language of each input itself.
    fn supports_source_auto_detection(&self) -> bool {
        false
    }

    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
    ) -> anyhow::Result<String>;

    /// Optional separator suitable for passing distinct blocks through a
    /// provider that translates raw text without its own structured prompt.
    fn batch_segment_separator(&self) -> Option<&'static str> {
        None
    }

    /// Maximum simultaneous individual requests, including after a failed batch.
    /// Providers opt in explicitly; the default preserves sequential behavior.
    fn batch_retry_parallelism(&self) -> usize {
        1
    }

    /// Whether this provider can translate separate inputs in one request and
    /// return an ordered result for each, without embedding separators in text.
    fn supports_separate_batch(&self) -> bool {
        false
    }

    /// None means the response could not be mapped safely and should be retried
    /// individually. Network errors must be returned instead of fanning out.
    fn translate_separate_batch(
        &self,
        _segments: &[&str],
        _source: Option<&LanguageTag>,
        _target: &LanguageTag,
        _context_hint: Option<&str>,
        _guidance: &str,
    ) -> anyhow::Result<Option<Vec<String>>> {
        Ok(None)
    }

    /// Providers may return `None` when a batch produces a confirmed empty
    /// response and should be retried as individual blocks.
    fn translate_batch_with_guidance(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
        guidance: &str,
    ) -> anyhow::Result<Option<String>> {
        self.translate_with_guidance(text, source, target, context_hint, guidance)
            .map(Some)
    }

    /// LLM providers can receive glossary instructions separately from source text.
    fn supports_glossary_guidance(&self) -> bool {
        false
    }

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
