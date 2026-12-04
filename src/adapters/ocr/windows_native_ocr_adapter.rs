use image::{ImageBuffer, Rgba};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::future::IntoFuture;
use std::sync::{Arc, LazyLock};
use windows::Media::Ocr::OcrEngine;

use crate::core::{
    language_detector::{normalize_base_tag, score_ocr_quality},
    ports::{FrameRgba, OcrEngine as OcrEngineTrait, OcrTextLine},
    types::LanguageTag,
};

struct AutoEngineEntry {
    raw_tag: String,
    base_tag: String,
    engine: Arc<OcrEngine>,
}

pub struct WindowsOcr {
    /// Cached engines resolved for explicit `lang_hint` calls.
    manual_engines: Mutex<HashMap<String, Arc<OcrEngine>>>,
    /// Ordered distinct installed recognizer engines for true Auto-Detect probing.
    auto_catalog: Mutex<Option<Vec<AutoEngineEntry>>>,
    /// Last language base tag that produced confident OCR results during Auto-Detect.
    last_auto_tag: Mutex<Option<String>>,
}

impl WindowsOcr {
    pub fn new() -> Self {
        Self {
            manual_engines: Mutex::new(HashMap::new()),
            auto_catalog: Mutex::new(None),
            last_auto_tag: Mutex::new(None),
        }
    }

    /// Resolve a specific requested language pack (explicit non-auto mode).
    fn get_manual_engine(&self, requested_tag: &str) -> anyhow::Result<Arc<OcrEngine>> {
        let key = requested_tag.to_lowercase();
        if let Some(cached) = self.manual_engines.lock().get(&key) {
            return Ok(cached.clone());
        }

        let available_langs = OcrEngine::AvailableRecognizerLanguages()
            .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;

        let mut all_tags = Vec::new();
        for lang in &available_langs {
            if let Ok(tag) = lang.LanguageTag() {
                all_tags.push(tag.to_string().to_lowercase());
            }
        }

        let requested_base = normalize_base_tag(&key).to_lowercase();
        let mut best_match = None;

        // 1. Exact tag match
        for lang in &available_langs {
            if let Ok(tag) = lang.LanguageTag() {
                if tag.to_string().to_lowercase() == key {
                    best_match = Some(lang.clone());
                    break;
                }
            }
        }

        // 2. Prefix or canonical base-tag match (e.g. "ru" -> "ru-ru", "zh-Hans" -> "zh-cn")
        if best_match.is_none() {
            for lang in &available_langs {
                if let Ok(tag) = lang.LanguageTag() {
                    let tag_str = tag.to_string().to_lowercase();
                    if tag_str.starts_with(&key)
                        || key.starts_with(&tag_str)
                        || normalize_base_tag(&tag_str).to_lowercase() == requested_base
                    {
                        best_match = Some(lang.clone());
                        break;
                    }
                }
            }
        }

        let final_lang = best_match.ok_or_else(|| {
            let available = all_tags.join(", ");
            anyhow::anyhow!(format!(
                "Windows OCR does not have the language pack for '{}' installed.\n\nAvailable languages: {}\n\nPlease go to Windows Settings -> Time & Language -> Language & Region and add the language pack for '{}' (ensure Optical Character Recognition is installed).",
                key, available, key
            ))
        })?;

        let final_tag = final_lang
            .LanguageTag()
            .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?
            .to_string();
        tracing::info!("WindowsOCR selected engine language: {}", final_tag);

        let engine = OcrEngine::TryCreateFromLanguage(&final_lang).map_err(|e| {
            anyhow::anyhow!(format!(
                "Failed to create Windows OCR engine for {}: {}",
                final_tag, e
            ))
        })?;

        let engine_arc = Arc::new(engine);
        self.manual_engines.lock().insert(key, engine_arc.clone());
        Ok(engine_arc)
    }

    /// Build a cached catalog containing one engine per distinct base language installed on Windows.
    fn ensure_auto_catalog(&self) -> anyhow::Result<Vec<(String, String, Arc<OcrEngine>)>> {
        {
            let guard = self.auto_catalog.lock();
            if let Some(entries) = guard.as_ref() {
                return Ok(entries
                    .iter()
                    .map(|e| (e.raw_tag.clone(), e.base_tag.clone(), e.engine.clone()))
                    .collect());
            }
        }

        let available_langs = OcrEngine::AvailableRecognizerLanguages()
            .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;

        let mut entries: Vec<AutoEngineEntry> = Vec::new();
        for lang in &available_langs {
            let Ok(raw) = lang.LanguageTag() else {
                continue;
            };
            let raw_tag = raw.to_string();
            let base_tag = normalize_base_tag(&raw_tag);

            // Dedupe regional variants (e.g. keep first of en-US / en-GB, while preserving zh-Hans vs zh-Hant)
            if entries.iter().any(|e| e.base_tag == base_tag) {
                continue;
            }

            match OcrEngine::TryCreateFromLanguage(&lang) {
                Ok(engine) => {
                    entries.push(AutoEngineEntry {
                        raw_tag,
                        base_tag,
                        engine: Arc::new(engine),
                    });
                }
                Err(e) => {
                    tracing::warn!(
                        "Failed to initialize installed Windows OCR engine {}: {}",
                        raw_tag,
                        e
                    );
                }
            }
        }

        if entries.is_empty() {
            return Err(anyhow::anyhow!(
                "No Windows OCR languages installed. Please install a Language Pack in Windows Settings."
            ));
        }

        let installed_summary: Vec<&str> = entries.iter().map(|e| e.raw_tag.as_str()).collect();
        tracing::info!(
            "WindowsOCR auto-detect initialized {} distinct installed language packs: {:?}",
            entries.len(),
            installed_summary
        );

        let snapshot: Vec<(String, String, Arc<OcrEngine>)> = entries
            .iter()
            .map(|e| (e.raw_tag.clone(), e.base_tag.clone(), e.engine.clone()))
            .collect();
        *self.auto_catalog.lock() = Some(entries);
        Ok(snapshot)
    }

    fn preprocess(frame: FrameRgba, input_scale: f32, max_dimension: u32) -> (FrameRgba, f32) {
        let Some(img) = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(
            frame.width,
            frame.height,
            (*frame.data).clone(),
        ) else {
            return (
                FrameRgba {
                    width: frame.width,
                    height: frame.height,
                    data: std::sync::Arc::new(Vec::new()),
                },
                1.0,
            );
        };

        let gray_img_base = image::DynamicImage::ImageRgba8(img).into_luma8();

        let (processed_img, final_scale) = if frame.height < 1000 {
            let scale = (3.0 / input_scale.max(1.0))
                .min(max_dimension as f32 / frame.width.max(frame.height).max(1) as f32)
                .max(1.0);
            let new_w = (frame.width as f32 * scale) as u32;
            let new_h = (frame.height as f32 * scale) as u32;
            if scale > 1.0 {
                let resized = image::imageops::resize(
                    &gray_img_base,
                    new_w,
                    new_h,
                    image::imageops::FilterType::Triangle,
                );
                (resized, scale)
            } else {
                (gray_img_base, 1.0)
            }
        } else {
            (gray_img_base, 1.0)
        };

        let mut final_img = processed_img;
        let mut min_v = 255u8;
        let mut max_v = 0u8;
        let mut sum_v = 0u64;

        for pixel in final_img.pixels() {
            let v = pixel.0[0];
            if v < min_v {
                min_v = v;
            }
            if v > max_v {
                max_v = v;
            }
            sum_v += v as u64;
        }

        let total_pixels = final_img.width() as u64 * final_img.height() as u64;
        let avg_v = sum_v.checked_div(total_pixels).map_or(128, |avg| avg as u8);
        let should_invert = avg_v < 100;

        if max_v > min_v {
            let range = (max_v - min_v) as f32;
            for pixel in final_img.pixels_mut() {
                let v = pixel.0[0];
                let mut normalized = ((v - min_v) as f32 / range * 255.0) as u8;
                if should_invert {
                    normalized = 255 - normalized;
                }
                pixel.0[0] = normalized;
            }
        }

        let width = final_img.width();
        let height = final_img.height();
        let final_rgba = image::DynamicImage::ImageLuma8(final_img).to_rgba8();

        (
            FrameRgba {
                width,
                height,
                data: std::sync::Arc::new(final_rgba.into_raw()),
            },
            final_scale,
        )
    }

    fn frame_to_bitmap(
        processed: FrameRgba,
    ) -> anyhow::Result<windows::Graphics::Imaging::SoftwareBitmap> {
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Storage::Streams::DataWriter;

        let width = processed.width as i32;
        let height = processed.height as i32;
        let raw_data = Arc::try_unwrap(processed.data).unwrap_or_else(|arc| (*arc).clone());

        let writer = DataWriter::new()
            .map_err(|e| anyhow::anyhow!(format!("DataWriter::new failed: {:?}", e)))?;
        writer
            .WriteBytes(&raw_data)
            .map_err(|e| anyhow::anyhow!(format!("WriteBytes failed: {:?}", e)))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| anyhow::anyhow!(format!("DetachBuffer failed: {:?}", e)))?;

        let bitmap =
            SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Rgba8, width, height)
                .map_err(|e| anyhow::anyhow!(format!("CreateCopyFromBuffer failed: {:?}", e)))?;

        Ok(bitmap)
    }

    fn run_engine_on_bitmap(
        engine: &OcrEngine,
        bitmap: &windows::Graphics::Imaging::SoftwareBitmap,
        scale: f32,
    ) -> anyhow::Result<Vec<OcrTextLine>> {
        let result = wait_for(
            engine
                .RecognizeAsync(bitmap)
                .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?
                .into_future(),
        )
        .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;
        let lines_api = result
            .Lines()
            .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;

        let mut out_lines = Vec::new();
        for line in lines_api {
            let text = line
                .Text()
                .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?
                .to_string();

            let words = line
                .Words()
                .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;

            let mut has_words = false;
            for word in words {
                let rect = word
                    .BoundingRect()
                    .map_err(|e| anyhow::anyhow!(format!("WinRT error: {:?}", e)))?;
                min_x = min_x.min(rect.X);
                min_y = min_y.min(rect.Y);
                max_x = max_x.max(rect.X + rect.Width);
                max_y = max_y.max(rect.Y + rect.Height);
                has_words = true;
            }

            if has_words {
                out_lines.push(OcrTextLine {
                    text,
                    x: min_x / scale,
                    y: min_y / scale,
                    w: (max_x - min_x) / scale,
                    h: (max_y - min_y) / scale,
                    bubble_idx: None,
                });
            }
        }

        Ok(out_lines)
    }
}

static GLOBAL_RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Failed to create global OCR tokio runtime")
});

fn wait_for<F: std::future::Future>(f: F) -> F::Output {
    GLOBAL_RUNTIME.block_on(f)
}

impl OcrEngineTrait for WindowsOcr {
    fn recognize_lines(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<Vec<OcrTextLine>> {
        self.recognize_lines_with_lang(frame, lang_hint)
            .map(|(lines, _)| lines)
    }

    fn recognize_lines_with_lang(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        self.recognize_lines_with_scale(frame, lang_hint, 1.0)
    }

    fn recognize_lines_with_scale(
        &self,
        frame: FrameRgba,
        lang_hint: Option<&LanguageTag>,
        input_scale: f32,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        let max_dimension = OcrEngine::MaxImageDimension()
            .map_err(|e| anyhow::anyhow!("Could not query Windows OCR image size limit: {e}"))?;
        if frame.width > max_dimension || frame.height > max_dimension {
            return Err(anyhow::anyhow!(
                "Windows OCR supports images up to {max_dimension} pixels per side. Reduce the selected region or upscale."
            ));
        }
        let (processed, scale) = Self::preprocess(frame, input_scale, max_dimension);
        let bitmap = Self::frame_to_bitmap(processed)?;

        if let Some(tag) = lang_hint {
            let engine = self.get_manual_engine(tag.0.as_str())?;
            let lines = Self::run_engine_on_bitmap(&engine, &bitmap, scale)?;
            return Ok((lines, Some(tag.clone())));
        }

        // True Auto-Detect: probe distinct installed Windows OCR language packs using quality scoring.
        let catalog = self.ensure_auto_catalog()?;
        let preferred_base = self.last_auto_tag.lock().clone();

        let mut best_lines = Vec::new();
        let mut best_score = -1.0f32;
        let mut best_base_tag: Option<String> = None;
        let mut best_meaningful = 0usize;
        let mut tried_idx: Option<usize> = None;

        // 1. Fast path: try the previously succeeding language first.
        if let Some(ref pref) = preferred_base {
            if let Some((idx, (_, base_tag, engine))) = catalog
                .iter()
                .enumerate()
                .find(|(_, (_, base, _))| base == pref)
            {
                tried_idx = Some(idx);
                if let Ok(lines) = Self::run_engine_on_bitmap(engine, &bitmap, scale) {
                    let q = score_ocr_quality(&lines, base_tag);
                    if q.is_confident {
                        return Ok((lines, Some(LanguageTag(base_tag.clone()))));
                    }
                    best_score = q.score + 0.05;
                    best_meaningful = q.meaningful_chars;
                    best_lines = lines;
                    best_base_tag = Some(base_tag.clone());
                }
            }
        }

        // 2. Probe all remaining distinct installed language packs on the same preprocessed bitmap.
        for (idx, (_raw_tag, base_tag, engine)) in catalog.iter().enumerate() {
            if tried_idx == Some(idx) {
                continue;
            }
            if let Ok(lines) = Self::run_engine_on_bitmap(engine, &bitmap, scale) {
                let q = score_ocr_quality(&lines, base_tag);
                if q.score > best_score || (q.score == best_score && q.meaningful_chars > best_meaningful)
                {
                    best_score = q.score;
                    best_meaningful = q.meaningful_chars;
                    best_lines = lines;
                    best_base_tag = Some(base_tag.clone());
                }
            }
        }

        if best_meaningful > 0 {
            if let Some(ref winner) = best_base_tag {
                if preferred_base.as_ref() != Some(winner) {
                    tracing::info!(
                        "WindowsOCR auto-detected source language: {} (score={:.1}, chars={})",
                        winner,
                        best_score,
                        best_meaningful
                    );
                }
                *self.last_auto_tag.lock() = Some(winner.clone());
            }
            Ok((best_lines, best_base_tag.map(LanguageTag)))
        } else {
            Ok((best_lines, None))
        }
    }
}

#[cfg(test)]
mod preprocessing_tests {
    use super::*;

    #[test]
    fn respects_existing_upscale_without_changing_output_coordinates() {
        for (input_scale, width, height, expected_scale) in [
            (1.0, 400, 200, 3.0),
            (2.0, 800, 400, 1.5),
            (4.0, 1600, 800, 1.0),
        ] {
            let frame = FrameRgba { width, height, data: Arc::new(vec![255; (width * height * 4) as usize]) };
            let (processed, scale) = WindowsOcr::preprocess(frame, input_scale, 4096);
            assert_eq!(scale, expected_scale);
            assert_eq!(processed.width, (width as f32 * expected_scale) as u32);
            assert_eq!(processed.height, (height as f32 * expected_scale) as u32);
        }
    }

    #[test]
    #[ignore = "requires target/ocr-model-check/latin.png and Windows English OCR"]
    fn scaled_windows_ocr_keeps_text_and_source_bounds() {
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let image = image::open("target/ocr-model-check/latin.png").unwrap().to_rgba8();
        let frame = FrameRgba { width: image.width(), height: image.height(), data: Arc::new(image.into_raw()) };
        let engine: Arc<dyn OcrEngineTrait> = Arc::new(WindowsOcr::new());
        for scale in [1.0, 2.0, 4.0] {
            let settings = ImageProcessingSettings { resize_scale: scale, ..Default::default() };
            let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
                &frame, &engine, Some(&LanguageTag("en".into())), None,
                TextDetectorMode::None, &settings, false,
            ).unwrap();
            let lines: Vec<_> = groups.iter().flatten().collect();
            assert!(!lines.is_empty(), "No text recognized at scale {scale}");
            assert!(lines.iter().all(|line| line.x >= 0.0 && line.y >= 0.0
                && line.x + line.w <= frame.width as f32 + 2.0
                && line.y + line.h <= frame.height as f32 + 2.0));
        }
    }
}
