use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::{
    ports::{FrameRgba, OcrEngine, OcrTextLine},
    types::LanguageTag,
};
use crate::infrastructure::settings::PpocrModelSuite;

/// Built-in PaddleOCR adapter using oar-ocr ONNX pipeline.
/// Unlike PaddleOcr (subprocess), this runs the detection+recognition models
/// directly in-process via ONNX Runtime, eliminating IPC overhead (~125ms).
pub struct BuiltinPaddleOcr {
    pipeline: Arc<Mutex<Option<oar_ocr::oarocr::OAROCR>>>,
    models_dir: String,
    model_suite: PpocrModelSuite,
    gpu_backend: crate::infrastructure::settings::GpuBackend,
    vram_limit_mb: u32,
    worker_threads: usize,
}

impl BuiltinPaddleOcr {
    pub fn new(
        models_dir: String,
        model_suite: PpocrModelSuite,
        gpu_backend: crate::infrastructure::settings::GpuBackend,
        vram_limit_mb: u32,
        worker_threads: usize,
    ) -> Self {
        Self {
            pipeline: Arc::new(Mutex::new(None)),
            models_dir,
            model_suite,
            gpu_backend,
            vram_limit_mb,
            worker_threads,
        }
    }

    fn ensure_pipeline(&self) -> anyhow::Result<()> {
        let current_suite = self.model_suite;
        let mut guard = self.pipeline.lock();

        if guard.is_some() {
            return Ok(());
        }

        let folder_name = current_suite.folder_name();

        let target_suite_dir = Path::new(&self.models_dir).join(folder_name);

        // Robust per-file resolver targeting the specific combination subfolder
        let resolve_file = |file_name: &str| -> PathBuf {
            let p = target_suite_dir.join(file_name);
            if p.exists() {
                return p;
            }
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let target_p = dir.join(&target_suite_dir).join(file_name);
                    if target_p.exists() {
                        return target_p;
                    }
                }
            }
            target_suite_dir.join(file_name)
        };

        let det_path = resolve_file("det.onnx");
        let rec_path = resolve_file("rec.onnx");
        let dict_path = resolve_file("dict.txt");

        if !det_path.exists() {
            return Err(anyhow::anyhow!(format!(
                "PP-OCR detection model not found at {:?}\n\
                 Please place the required models in '{}' or use the Download button in settings.",
                det_path, self.models_dir
            )));
        }
        if !rec_path.exists() {
            return Err(anyhow::anyhow!(format!(
                "PP-OCR recognition model not found at {:?}",
                rec_path
            )));
        }
        if !dict_path.exists() {
            return Err(anyhow::anyhow!(format!(
                "PP-OCR dictionary file not found at {:?}",
                dict_path
            )));
        }

        tracing::info!(
            "Initializing Built-in PaddleOCR pipeline from {:?}",
            det_path.parent()
        );

        let det_str = det_path.to_string_lossy().to_string();
        let rec_str = rec_path.to_string_lossy().to_string();
        let dict_str = dict_path.to_string_lossy().to_string();

        let vram_bytes = if self.vram_limit_mb > 0 {
            Some(self.vram_limit_mb as usize * 1024 * 1024)
        } else {
            None
        };

        let mut execution_providers = Vec::new();
        match self.gpu_backend {
            crate::infrastructure::settings::GpuBackend::Cuda => {
                execution_providers.push(oar_ocr::core::config::OrtExecutionProvider::CUDA {
                    device_id: Some(0),
                    gpu_mem_limit: vram_bytes,
                    arena_extend_strategy: None,
                    cudnn_conv_algo_search: None,
                    cudnn_conv_use_max_workspace: None,
                });
            }
            crate::infrastructure::settings::GpuBackend::TensorRt => {
                execution_providers.push(oar_ocr::core::config::OrtExecutionProvider::TensorRT {
                    device_id: Some(0),
                    max_workspace_size: None,
                    min_subgraph_size: None,
                    fp16_enable: Some(true),
                    timing_cache: None,
                    timing_cache_path: None,
                    force_timing_cache: None,
                    engine_cache: None,
                    engine_cache_path: None,
                    dump_ep_context_model: None,
                    ep_context_file_path: None,
                });
            }
            crate::infrastructure::settings::GpuBackend::DirectMl => {
                execution_providers.push(oar_ocr::core::config::OrtExecutionProvider::DirectML {
                    device_id: Some(0),
                });
            }
            crate::infrastructure::settings::GpuBackend::Cpu => {}
        }
        execution_providers.push(oar_ocr::core::config::OrtExecutionProvider::CPU);

        let ort_config = oar_ocr::core::config::OrtSessionConfig::new()
            .with_intra_threads(self.worker_threads.max(1))
            .with_execution_providers(execution_providers);

        // PP-OCRv6's recommended thresholds are less aggressive than the
        // generic OCR defaults. A bounded 1600px detector input also preserves
        // more small page text than the generic 960px limit.
        let detector_config = oar_ocr::domain::tasks::TextDetectionConfig {
            score_threshold: 0.2,
            box_threshold: 0.45,
            unclip_ratio: 1.4,
            max_candidates: 3000,
            limit_side_len: Some(1600),
            limit_type: Some(oar_ocr::processors::LimitType::Max),
            max_side_len: Some(4000),
            ..Default::default()
        };
        let pipeline = oar_ocr::oarocr::OAROCRBuilder::new(det_str.as_str(), rec_str.as_str(), dict_str.as_str())
            .ort_session(ort_config)
            .text_detection_config(detector_config)
            .build()
            .map_err(|e| {
                anyhow::anyhow!(format!(
                    "Failed to initialize Built-in PaddleOCR pipeline: {}",
                    e
                ))
            })?;

        *guard = Some(pipeline);
        tracing::info!(
            "Built-in PaddleOCR pipeline ready with {:?} GPU backend for {:?}",
            self.gpu_backend,
            current_suite
        );
        Ok(())
    }
}

impl OcrEngine for BuiltinPaddleOcr {
    fn recognize_lines(
        &self,
        frame: FrameRgba,
        _lang_hint: Option<&LanguageTag>,
    ) -> anyhow::Result<Vec<OcrTextLine>> {
        self.ensure_pipeline()?;

        let start_time = std::time::Instant::now();

        // Convert RGBA frame directly to RGB drop alpha channel blazingly fast in a single linear vector pass
        let src_data = &frame.data;
        let pixel_count = (frame.width * frame.height) as usize;
        let mut rgb_data = Vec::with_capacity(pixel_count * 3);

        for chunk in src_data.as_chunks::<4>().0 {
            rgb_data.push(chunk[0]);
            rgb_data.push(chunk[1]);
            rgb_data.push(chunk[2]);
        }

        let rgb_img = image::ImageBuffer::<image::Rgb<u8>, Vec<u8>>::from_raw(
            frame.width,
            frame.height,
            rgb_data,
        )
        .ok_or_else(|| {
            anyhow::anyhow!("Failed to construct high-speed RGB buffer".to_string())
        })?;

        let prep_duration = start_time.elapsed();
        let infer_start = std::time::Instant::now();

        // Run OCR pipeline — predict() takes Vec<ImageBuffer<Rgb<u8>>>
        let guard = self.pipeline.lock();
        let pipeline = guard.as_ref().ok_or_else(|| {
            anyhow::anyhow!("BuiltinPaddleOcr pipeline not initialized".to_string())
        })?;
        let results = pipeline.predict(vec![rgb_img]).map_err(|e| {
            anyhow::anyhow!(format!("Built-in PaddleOCR inference failed: {}", e))
        })?;

        let infer_duration = infer_start.elapsed();

        let mut out = Vec::new();

        for page_result in &results {
            for region in &page_result.text_regions {
                // text is Option<Arc<str>>
                let text = match &region.text {
                    Some(t) if !t.trim().is_empty() => t.trim().to_string(),
                    _ => continue,
                };

                // Extract bounding box using BoundingBox helper methods
                let bbox = &region.bounding_box;
                let min_x = bbox.x_min();
                let min_y = bbox.y_min();
                let max_x = bbox.x_max();
                let max_y = bbox.y_max();

                out.push(OcrTextLine {
                    text,
                    x: min_x,
                    y: min_y,
                    w: (max_x - min_x).max(1.0),
                    h: (max_y - min_y).max(1.0),
                    bubble_idx: None,
                });
            }
        }

        let total_duration = start_time.elapsed();
        tracing::info!(
            "Built-in PaddleOCR processed frame: {} lines found. [Prep: {:.1}ms, Inference: {:.1}ms, Total: {:.1}ms]",
            out.len(),
            prep_duration.as_secs_f64() * 1000.0,
            infer_duration.as_secs_f64() * 1000.0,
            total_duration.as_secs_f64() * 1000.0
        );

        Ok(out)
    }
}

#[cfg(test)]
mod model_validation_tests {
    use super::*;

    #[test]
    #[ignore = "requires target/ocr-model-check models"]
    fn manga_page_detects_text_across_regions_at_each_upscale() {
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let img = image::open("tests/fixtures/ocr-layout-synthetic.png").unwrap().to_rgba8();
        let frame = FrameRgba { width: img.width(), height: img.height(), data: Arc::new(img.into_raw()) };
        let backend = if std::env::var("KTRANSLATOR_TEST_DIRECTML").as_deref() == Ok("1") {
            crate::infrastructure::settings::GpuBackend::DirectMl
        } else {
            crate::infrastructure::settings::GpuBackend::Cpu
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(), PpocrModelSuite::CnEnMobile,
            backend, 0, 2,
        ));
        for scale in [1.0, 4.0] {
            let config = ImageProcessingSettings { grayscale: true, resize_scale: scale, ..Default::default() };
            let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
                &frame, &engine, None, None, TextDetectorMode::None, &config, false,
            ).unwrap();
            let lines: Vec<_> = groups.iter().flatten().collect();
            eprintln!("scale={scale} detections={}", lines.len());
            for line in &lines { eprintln!("  {:.0},{:.0} {:.0}x{:.0}: {}", line.x, line.y, line.w, line.h, line.text); }
            assert!(lines.iter().any(|line| line.text.to_uppercase().contains("CONFIDENT")));
            assert!(lines.iter().any(|line| line.text.to_uppercase().contains("CHANNEL")));
            let blocks = crate::core::text_layout_analyzer::build_manga_blocks(
                lines.into_iter().cloned().collect(), true, false, &Default::default(),
            );
            eprintln!("blocks: {:?}", blocks.iter().map(|block| block.source_text.as_str()).collect::<Vec<_>>());
            assert_eq!(blocks.len(), 4, "each speech bubble should form one translation block");
        }
    }

    #[test]
    #[ignore = "requires target/ocr-model-check models and generated test images"]
    fn installed_language_models_read_their_scripts() {
        let root = "target/ocr-model-check";
        let models = format!("{root}/models");
        for (suite, image_name, expected) in [
            (PpocrModelSuite::ThaiMobile, "thai", "สวัสดีครับ"),
            (PpocrModelSuite::KoreanMobile, "korean", "안녕하세요"),
            (PpocrModelSuite::CyrillicMobile, "cyrillic", "Приветмир"),
            (PpocrModelSuite::LatinMobile, "latin", "Bonjourmonde"),
            (PpocrModelSuite::CnEnMobile, "japanese", "こんにちは"),
            (PpocrModelSuite::JapaneseMobile, "japanese", "こんにちは"),
        ] {
            let image = image::open(format!("{root}/{image_name}.png")).unwrap().to_rgba8();
            let frame = FrameRgba {
                width: image.width(),
                height: image.height(),
                data: Arc::new(image.into_raw()),
            };
            let engine = BuiltinPaddleOcr::new(
                models.clone(), suite, crate::infrastructure::settings::GpuBackend::Cpu, 0, 2,
            );
            let result = engine.recognize_lines(frame, None).unwrap();
            let actual: String = result.iter().flat_map(|line| line.text.chars())
                .filter(|c| !c.is_whitespace()).collect();
            assert!(actual.contains(expected), "{suite:?}: expected {expected:?}, got {actual:?}");
        }
    }
}
