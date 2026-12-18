use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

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
    pipeline_ready: OnceLock<()>,
    models_dir: String,
    model_suite: PpocrModelSuite,
    gpu_backend: crate::infrastructure::settings::GpuBackend,
    vram_limit_mb: u32,
    worker_threads: usize,
    page_tiling: bool,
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
            pipeline_ready: OnceLock::new(),
            models_dir,
            model_suite,
            gpu_backend,
            vram_limit_mb,
            worker_threads,
            page_tiling: false,
        }
    }

    pub fn with_page_tiling(mut self, enabled: bool) -> Self {
        self.page_tiling = enabled;
        self
    }

    fn ensure_pipeline(&self) -> anyhow::Result<()> {
        // Once initialized, preparing another frame need not wait for an
        // inference that currently owns the pipeline lock.
        if self.pipeline_ready.get().is_some() {
            return Ok(());
        }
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

        // A lower box threshold retains faint or closely spaced dialogue that
        // otherwise disappears at page scale. Keep the detector input bounded
        // so larger captures do not cause unbounded inference cost.
        let detector_config = oar_ocr::domain::tasks::TextDetectionConfig {
            score_threshold: 0.2,
            box_threshold: 0.35,
            unclip_ratio: 1.4,
            max_candidates: 3000,
            limit_side_len: Some(1600),
            limit_type: Some(oar_ocr::processors::LimitType::Max),
            max_side_len: Some(4000),
            ..Default::default()
        };
        let pipeline = oar_ocr::oarocr::OAROCRBuilder::new(
            det_str.as_str(),
            rec_str.as_str(),
            dict_str.as_str(),
        )
        .ort_session(ort_config)
        .text_detection_config(detector_config)
        .build()
        .map_err(|e| {
            anyhow::Error::new(e).context("Failed to initialize Built-in PaddleOCR pipeline")
        })?;

        *guard = Some(pipeline);
        let _ = self.pipeline_ready.set(());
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
        self.recognize_frame(frame, 1.0)
    }

    fn recognize_lines_with_scale(
        &self,
        frame: FrameRgba,
        _lang_hint: Option<&LanguageTag>,
        input_scale: f32,
    ) -> anyhow::Result<(Vec<OcrTextLine>, Option<LanguageTag>)> {
        Ok((self.recognize_frame(frame, input_scale)?, None))
    }
}

impl BuiltinPaddleOcr {
    fn recognize_frame(
        &self,
        frame: FrameRgba,
        input_scale: f32,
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
        .ok_or_else(|| anyhow::anyhow!("Failed to construct high-speed RGB buffer".to_string()))?;

        let prep_duration = start_time.elapsed();
        let queue_start = std::time::Instant::now();

        // Run OCR pipeline — predict() takes Vec<ImageBuffer<Rgb<u8>>>
        let guard = self.pipeline.lock();
        let queue_duration = queue_start.elapsed();
        let pipeline = guard.as_ref().ok_or_else(|| {
            anyhow::anyhow!("BuiltinPaddleOcr pipeline not initialized".to_string())
        })?;
        let infer_start = std::time::Instant::now();
        let tiles = if self.page_tiling {
            super::paddle_tiling::plan(frame.width, frame.height, input_scale)
        } else {
            super::paddle_tiling::plan(frame.width, frame.height, 1.0)
        };
        let mut candidates = Vec::new();
        let mut rgb_img = Some(rgb_img);
        for (tile_index, tile) in tiles.iter().copied().enumerate() {
            let tile_image = if tiles.len() == 1 {
                rgb_img.take().expect("single OCR tile is read once")
            } else {
                image::imageops::crop_imm(
                    rgb_img.as_ref().expect("OCR page remains available"),
                    tile.x,
                    tile.y,
                    tile.width,
                    tile.height,
                )
                .to_image()
            };
            let results = pipeline.predict(vec![tile_image]).map_err(|e| {
                anyhow::Error::new(e).context("Built-in PaddleOCR inference failed")
            })?;
            for page_result in &results {
                for region in &page_result.text_regions {
                    // text is Option<Arc<str>>
                    let text = match &region.text {
                        Some(t) if !t.trim().is_empty() => t.trim().to_string(),
                        _ => continue,
                    };

                    // Preserve the detector's four corners for angled overlay layout.
                    let bbox = &region.bounding_box;
                    let min_x = bbox.x_min();
                    let min_y = bbox.y_min();
                    let max_x = bbox.x_max();
                    let max_y = bbox.y_max();
                    let quad = ordered_text_quad(
                        &bbox.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
                    );

                    let mut line = OcrTextLine {
                        text,
                        x: min_x,
                        y: min_y,
                        w: (max_x - min_x).max(1.0),
                        h: (max_y - min_y).max(1.0),
                        quad,
                        bubble_idx: None,
                    };
                    let edge_margin =
                        super::paddle_tiling::edge_margin(&line, tile, frame.width, frame.height);
                    line.remap(1.0, 1.0, tile.x as f32, tile.y as f32);
                    #[cfg(test)]
                    if std::env::var_os("KTRANSLATOR_TEST_TILES_DIAG").is_some() {
                        eprintln!(
                            "tile={tile_index} x={:.0} y={:.0} w={:.0} h={:.0} margin={edge_margin:.1} score={:?} text={:?}",
                            line.x / input_scale,
                            line.y / input_scale,
                            line.w / input_scale,
                            line.h / input_scale,
                            region.confidence,
                            line.text
                        );
                    }
                    candidates.push(super::paddle_tiling::Candidate {
                        line,
                        tile: tile_index,
                        edge_margin,
                        confidence: region.confidence.unwrap_or(0.0),
                    });
                }
            }
        }

        let infer_duration = infer_start.elapsed();
        drop(guard);
        let out = super::paddle_tiling::merge(candidates);

        let total_duration = start_time.elapsed();
        tracing::info!(
            "Built-in PaddleOCR processed frame: {} lines in {} tile(s). [Prep: {:.1}ms, Queue: {:.1}ms, Inference: {:.1}ms, Total: {:.1}ms]",
            out.len(),
            tiles.len(),
            prep_duration.as_secs_f64() * 1000.0,
            queue_duration.as_secs_f64() * 1000.0,
            infer_duration.as_secs_f64() * 1000.0,
            total_duration.as_secs_f64() * 1000.0
        );

        Ok(out)
    }
}

fn ordered_text_quad(points: &[[f32; 2]]) -> Option<[[f32; 2]; 4]> {
    if points.len() != 4 || points.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let mut sorted = [points[0], points[1], points[2], points[3]];
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    if sorted[0][1] > sorted[1][1] {
        sorted.swap(0, 1);
    }
    if sorted[2][1] > sorted[3][1] {
        sorted.swap(2, 3);
    }
    Some([sorted[0], sorted[2], sorted[3], sorted[1]])
}

#[cfg(test)]
mod model_validation_tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    #[ignore = "requires installed CUDA, cuDNN, CUDA execution provider, and PaddleOCR models"]
    fn cuda_provider_runs_paddle_on_text_and_blank_images() {
        crate::infrastructure::cuda_runtime::prepare_dll_search_path();
        let models = "target/ocr-model-check/models";
        let model = format!("{models}/cn_en_mobile/det.onnx");
        let env = oar_ocr::core::inference::initialize_ort_environment().unwrap();
        let _strict_session = ort::session::Session::builder(&env)
            .unwrap()
            .with_execution_providers([ort::ep::CUDA::default().build().error_on_failure()])
            .unwrap()
            .commit_from_file(model)
            .expect("CUDA execution provider failed to register");

        let engine = BuiltinPaddleOcr::new(
            models.into(),
            PpocrModelSuite::CnEnMobile,
            crate::infrastructure::settings::GpuBackend::Cuda,
            0,
            2,
        );
        let image = image::open("tests/fixtures/ocr-layout-synthetic.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let lines = engine
            .recognize_lines(frame, None)
            .unwrap_or_else(|e| panic!("CUDA OCR failed: {e:#}"));
        assert!(
            !lines.is_empty(),
            "CUDA OCR returned no text for the test image"
        );
        let blank = FrameRgba {
            width: 256,
            height: 128,
            data: Arc::new(vec![255; 256 * 128 * 4]),
        };
        assert!(
            engine
                .recognize_lines(blank, None)
                .unwrap_or_else(|e| panic!("CUDA OCR failed on blank image: {e:#}"))
                .is_empty()
        );
    }

    #[test]
    #[ignore = "requires KTRANSLATOR_OCR_FIXTURE and local PaddleOCR models"]
    fn compare_tiled_reported_page() {
        use crate::core::usecases::pipeline_ocr::perform_ocr;
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let path =
            std::env::var_os("KTRANSLATOR_OCR_FIXTURE").expect("set KTRANSLATOR_OCR_FIXTURE");
        let image = image::open(path).unwrap().to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        for tiled in [false, true] {
            let engine: Arc<dyn OcrEngine> = Arc::new(
                BuiltinPaddleOcr::new(
                    "target/ocr-model-check/models".into(),
                    PpocrModelSuite::CnEnMobile,
                    crate::infrastructure::settings::GpuBackend::Cpu,
                    0,
                    4,
                )
                .with_page_tiling(tiled),
            );
            let settings = ImageProcessingSettings {
                resize_scale: 4.0,
                ..Default::default()
            };
            let start = std::time::Instant::now();
            let (groups, _, _) = perform_ocr(
                &frame,
                &engine,
                None,
                None,
                TextDetectorMode::None,
                &settings,
                false,
            )
            .unwrap();
            let lines: Vec<_> = groups.into_iter().flatten().collect();
            eprintln!(
                "tiled={tiled} time={:?} lines={}",
                start.elapsed(),
                lines.len()
            );
            for line in &lines {
                eprintln!(
                    "  x={:.0} y={:.0} w={:.0} h={:.0}: {}",
                    line.x, line.y, line.w, line.h, line.text
                );
            }
            let blocks = crate::core::text_layout_analyzer::build_manga_blocks(
                lines,
                true,
                false,
                &Default::default(),
            );
            eprintln!(
                "blocks: {:?}",
                blocks
                    .iter()
                    .map(|b| b.source_text.as_str())
                    .collect::<Vec<_>>()
            );
            assert!(blocks.iter().any(|b| {
                b.source_text
                    .to_uppercase()
                    .contains("YOUR HIGHNESS, CROWN PRINCE ERNEST")
            }));
            if tiled {
                assert!(
                    !blocks.iter().any(|b| b.source_text.contains("WAT WAT")),
                    "overlap duplicated text"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires KTRANSLATOR_OCR_FIXTURE and local PaddleOCR models"]
    fn reported_page_retains_closely_spaced_dialogue() {
        use crate::core::usecases::pipeline_ocr::perform_ocr;
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let path =
            std::env::var_os("KTRANSLATOR_OCR_FIXTURE").expect("set KTRANSLATOR_OCR_FIXTURE");
        let image = image::open(path).unwrap().to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(),
            PpocrModelSuite::CnEnMobile,
            crate::infrastructure::settings::GpuBackend::Cpu,
            0,
            4,
        ));
        for scale in [1.0, 4.0] {
            let settings = ImageProcessingSettings {
                resize_scale: scale,
                ..Default::default()
            };
            let (groups, _, _) = perform_ocr(
                &frame,
                &engine,
                None,
                None,
                TextDetectorMode::None,
                &settings,
                false,
            )
            .unwrap();
            let lines: Vec<_> = groups.into_iter().flatten().collect();
            for expected in ["YOUR", "HIGHNESS", "CROWN", "PRINCE", "ERNEST"] {
                assert!(
                    lines.iter().any(|line| line.x < 250.0
                        && (600.0..750.0).contains(&line.y)
                        && line.text.to_uppercase().contains(expected)),
                    "missing {expected} at scale {scale}: {lines:?}"
                );
            }
            let blocks = crate::core::text_layout_analyzer::build_manga_blocks(
                lines,
                true,
                false,
                &Default::default(),
            );
            assert!(
                blocks.iter().any(|block| block
                    .source_text
                    .to_uppercase()
                    .contains("YOUR HIGHNESS, CROWN PRINCE ERNEST")),
                "dialogue was split or reordered at scale {scale}: {blocks:?}"
            );
            eprintln!(
                "scale={scale} blocks: {:?}",
                blocks
                    .iter()
                    .map(|b| b.source_text.as_str())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    #[ignore = "requires the reported screenshot in KTRANSLATOR_OCR_FIXTURE and local PaddleOCR models"]
    fn reported_screenshot_grouping_keeps_comments_separate() {
        use crate::core::ports::OcrEngine;
        use crate::infrastructure::settings::{
            ImageProcessingSettings, TextDetectorMode, TextLayoutSettings,
        };
        let path =
            std::env::var_os("KTRANSLATOR_OCR_FIXTURE").expect("set KTRANSLATOR_OCR_FIXTURE");
        let image = image::open(path).unwrap().to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(),
            PpocrModelSuite::CnEnMobile,
            crate::infrastructure::settings::GpuBackend::DirectMl,
            0,
            4,
        ));
        let settings = ImageProcessingSettings {
            grayscale: true,
            resize_scale: 4.0,
            ..Default::default()
        };
        let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            None,
            None,
            TextDetectorMode::None,
            &settings,
            false,
        )
        .unwrap();
        let lines: Vec<_> = groups.into_iter().flatten().collect();
        eprintln!(
            "fixture={}x{} detected={}",
            frame.width,
            frame.height,
            lines.len()
        );
        for (index, line) in lines.iter().enumerate() {
            eprintln!(
                "LINE {index} x={:.0} y={:.0} w={:.0} h={:.0}: {}",
                line.x, line.y, line.w, line.h, line.text
            );
        }
        let blocks = crate::core::text_layout_analyzer::build_manga_blocks(
            lines,
            true,
            false,
            &TextLayoutSettings::default(),
        );
        eprintln!("BLOCKS {}", blocks.len());
        for (index, block) in blocks.iter().enumerate() {
            let x = block
                .lines
                .iter()
                .map(|line| line.x)
                .fold(f32::INFINITY, f32::min);
            let y = block
                .lines
                .iter()
                .map(|line| line.y)
                .fold(f32::INFINITY, f32::min);
            eprintln!(
                "BLOCK {index} x={x:.0} y={y:.0} lines={}: {}",
                block.lines.len(),
                block.source_text
            );
        }
        let caption = blocks
            .iter()
            .find(|block| {
                block.lines.iter().any(|line| {
                    (540.0..690.0).contains(&line.x) && (285.0..315.0).contains(&line.y)
                })
            })
            .expect("caption was not detected");
        assert!(
            caption.lines.len() >= 8,
            "caption lines should remain together"
        );
        assert!(
            caption.lines.iter().all(|line| line.y < 470.0),
            "caption must not absorb the comments below"
        );
        let comment_blocks = blocks
            .iter()
            .filter(|block| {
                block
                    .lines
                    .iter()
                    .any(|line| line.x > 590.0 && (475.0..805.0).contains(&line.y))
            })
            .count();
        assert!(
            comment_blocks >= 5,
            "nearby comments and controls should not become one paragraph"
        );
        let angled_dialogue = blocks
            .iter()
            .find(|block| {
                block.lines.iter().any(|line| {
                    (100.0..180.0).contains(&line.x) && (635.0..655.0).contains(&line.y)
                })
            })
            .expect("angled dialogue was not detected");
        assert!(
            angled_dialogue.lines.len() >= 2,
            "adjacent angled dialogue should stay together"
        );
    }

    #[test]
    #[ignore = "benchmark requires target/ocr-model-check models and DirectML"]
    fn benchmark_paddle_cpu_and_directml() {
        use crate::infrastructure::settings::GpuBackend;
        use ort::ep::ExecutionProvider;

        assert!(
            ort::ep::DirectML::is_available().unwrap(),
            "DirectML provider is unavailable"
        );
        let image = image::open("tests/fixtures/ocr-layout-synthetic.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        for backend in [GpuBackend::Cpu, GpuBackend::DirectMl] {
            let engine = BuiltinPaddleOcr::new(
                "target/ocr-model-check/models".into(),
                PpocrModelSuite::CnEnMobile,
                backend,
                0,
                4,
            );
            let cold_start = std::time::Instant::now();
            let cold_lines = engine.recognize_lines(frame.clone(), None).unwrap();
            let cold_ms = cold_start.elapsed().as_secs_f64() * 1000.0;
            let mut samples = Vec::new();
            for _ in 0..6 {
                let start = std::time::Instant::now();
                let lines = engine.recognize_lines(frame.clone(), None).unwrap();
                assert_eq!(lines.len(), cold_lines.len());
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "{backend:?}: {}x{}, {} lines, cold={cold_ms:.1}ms, warm median={:.1}ms, range={:.1}–{:.1}ms (6 runs)",
                frame.width,
                frame.height,
                cold_lines.len(),
                (samples[2] + samples[3]) / 2.0,
                samples[0],
                samples[5]
            );
        }
    }

    #[test]
    #[ignore = "requires target/ocr-model-check models"]
    fn compare_paddle_latin_and_japanese_inference() {
        let load = |name: &str| {
            let path = if name == "english-bench" {
                "target/ocr-model-check/english-bench.png".to_owned()
            } else {
                format!("tests/fixtures/ocr-{name}.png")
            };
            let image = image::open(path).unwrap().to_rgba8();
            FrameRgba {
                width: image.width(),
                height: image.height(),
                data: Arc::new(image.into_raw()),
            }
        };
        // An optional generated English sample takes priority over the existing
        // Latin-script fixture, which is in French.
        let latin_name =
            if std::path::Path::new("target/ocr-model-check/english-bench.png").exists() {
                "english-bench"
            } else {
                "latin"
            };
        let latin = load(latin_name);
        let japanese = load("japanese");
        assert_eq!(
            (latin.width, latin.height),
            (japanese.width, japanese.height)
        );
        let engine = BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(),
            PpocrModelSuite::CnEnMobile,
            crate::infrastructure::settings::GpuBackend::Cpu,
            0,
            2,
        );
        for frame in [&latin, &japanese] {
            engine.recognize_lines(frame.clone(), None).unwrap();
        }
        let mut times = [Vec::new(), Vec::new()];
        let mut counts = [(0, 0), (0, 0)];
        for iteration in 0..12 {
            for index in if iteration % 2 == 0 { [0, 1] } else { [1, 0] } {
                let frame = if index == 0 { &latin } else { &japanese };
                let start = std::time::Instant::now();
                let lines = engine.recognize_lines(frame.clone(), None).unwrap();
                times[index].push(start.elapsed().as_secs_f64() * 1000.0);
                counts[index] = (
                    lines.len(),
                    lines.iter().map(|line| line.text.chars().count()).sum(),
                );
            }
        }
        for (index, label) in [
            if latin_name == "english-bench" {
                "English"
            } else {
                "Latin-script (French)"
            },
            "Japanese",
        ]
        .into_iter()
        .enumerate()
        {
            times[index].sort_by(f64::total_cmp);
            eprintln!(
                "{label}: {}x{}, {} lines, {} recognized chars, median={:.1}ms, range={:.1}–{:.1}ms (12 warm CPU runs)",
                latin.width,
                latin.height,
                counts[index].0,
                counts[index].1,
                (times[index][5] + times[index][6]) * 0.5,
                times[index][0],
                times[index][11]
            );
        }
    }

    #[test]
    fn orders_shuffled_detector_corners_and_rejects_invalid_points() {
        let points = [[110.0, 40.0], [10.0, 10.0], [8.0, 30.0], [108.0, 60.0]];
        assert_eq!(
            ordered_text_quad(&points),
            Some([[10.0, 10.0], [110.0, 40.0], [108.0, 60.0], [8.0, 30.0]])
        );
        assert!(ordered_text_quad(&points[..3]).is_none());
        assert!(ordered_text_quad(&[[f32::NAN, 0.0]; 4]).is_none());
    }

    #[test]
    #[ignore = "requires target/ocr-model-check models"]
    fn real_paddle_reports_corners_for_a_rotated_page() {
        let source = image::open("tests/fixtures/ocr-layout-synthetic.png")
            .unwrap()
            .to_rgba8();
        let (width, height) = source.dimensions();
        let angle = 12.0_f32.to_radians();
        let (sin, cos) = angle.sin_cos();
        let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
        let rotated = image::RgbaImage::from_fn(width, height, |x, y| {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let sx = (cos * dx + sin * dy + cx).round() as i32;
            let sy = (-sin * dx + cos * dy + cy).round() as i32;
            if sx >= 0 && sy >= 0 && sx < width as i32 && sy < height as i32 {
                *source.get_pixel(sx as u32, sy as u32)
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let engine = BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(),
            PpocrModelSuite::CnEnMobile,
            crate::infrastructure::settings::GpuBackend::Cpu,
            0,
            2,
        );
        let lines = engine
            .recognize_lines(
                FrameRgba {
                    width,
                    height,
                    data: Arc::new(rotated.into_raw()),
                },
                None,
            )
            .unwrap();
        assert!(
            lines.iter().filter_map(|line| line.quad).any(|q| {
                let angle = (q[1][1] - q[0][1]).atan2(q[1][0] - q[0][0]);
                angle.abs() > 0.08 && angle.abs() < 0.5
            }),
            "PaddleOCR should preserve the detected text angle"
        );
    }

    #[test]
    #[ignore = "requires target/ocr-model-check models"]
    fn manga_page_detects_text_across_regions_at_each_upscale() {
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let img = image::open("tests/fixtures/ocr-layout-synthetic.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: img.width(),
            height: img.height(),
            data: Arc::new(img.into_raw()),
        };
        let backend = if std::env::var("KTRANSLATOR_TEST_DIRECTML").as_deref() == Ok("1") {
            crate::infrastructure::settings::GpuBackend::DirectMl
        } else {
            crate::infrastructure::settings::GpuBackend::Cpu
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            BuiltinPaddleOcr::new(
                "target/ocr-model-check/models".into(),
                PpocrModelSuite::CnEnMobile,
                backend,
                0,
                2,
            )
            .with_page_tiling(true),
        );
        for scale in [1.0, 4.0] {
            let config = ImageProcessingSettings {
                grayscale: true,
                resize_scale: scale,
                ..Default::default()
            };
            let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
                &frame,
                &engine,
                None,
                None,
                TextDetectorMode::None,
                &config,
                false,
            )
            .unwrap();
            let lines: Vec<_> = groups.iter().flatten().collect();
            eprintln!("scale={scale} detections={}", lines.len());
            for line in &lines {
                eprintln!(
                    "  {:.0},{:.0} {:.0}x{:.0}: {}",
                    line.x, line.y, line.w, line.h, line.text
                );
            }
            assert!(
                lines
                    .iter()
                    .any(|line| line.text.to_uppercase().contains("CONFIDENT"))
            );
            assert!(
                lines
                    .iter()
                    .any(|line| line.text.to_uppercase().contains("OUR CHANNEL"))
            );
            let blocks = crate::core::text_layout_analyzer::build_manga_blocks(
                lines.into_iter().cloned().collect(),
                true,
                false,
                &Default::default(),
            );
            eprintln!(
                "blocks: {:?}",
                blocks
                    .iter()
                    .map(|block| block.source_text.as_str())
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                blocks.len(),
                4,
                "each speech bubble should form one translation block"
            );
        }
    }

    #[test]
    #[ignore = "requires target/ocr-model-check models"]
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
            let image = image::open(format!("tests/fixtures/ocr-{image_name}.png"))
                .unwrap()
                .to_rgba8();
            let frame = FrameRgba {
                width: image.width(),
                height: image.height(),
                data: Arc::new(image.into_raw()),
            };
            let engine = BuiltinPaddleOcr::new(
                models.clone(),
                suite,
                crate::infrastructure::settings::GpuBackend::Cpu,
                0,
                2,
            );
            let result = engine.recognize_lines(frame, None).unwrap();
            let actual: String = result
                .iter()
                .flat_map(|line| line.text.chars())
                .filter(|c| !c.is_whitespace())
                .collect();
            assert!(
                actual.contains(expected),
                "{suite:?}: expected {expected:?}, got {actual:?}"
            );
        }
    }
}
