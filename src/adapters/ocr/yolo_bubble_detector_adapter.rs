use crate::infrastructure::settings::{BubbleYoloModel, GpuBackend};
use anyhow::Result;
use image::DynamicImage;
use ndarray::Array4;
use ort::session::Session;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;

use super::non_max_suppression_utils::{DetectionBox, nms};

/// Type alias for backwards compatibility with callers expecting BubbleBox
pub type BubbleBox = DetectionBox;

pub struct YoloBubbleDetector {
    session: Arc<Mutex<Option<Session>>>,
    gpu_backend: GpuBackend,
    vram_limit_mb: u32,
    worker_threads: usize,
    model: BubbleYoloModel,
}

impl YoloBubbleDetector {
    pub fn new(
        gpu_backend: GpuBackend,
        vram_limit_mb: u32,
        worker_threads: usize,
        model: BubbleYoloModel,
    ) -> Self {
        Self {
            session: Arc::new(Mutex::new(None)),
            gpu_backend,
            vram_limit_mb,
            worker_threads,
            model,
        }
    }

    fn ensure_session(&self) -> Result<()> {
        let mut session_guard = self.session.lock();
        if session_guard.is_some() {
            return Ok(());
        }

        let relative_path = PathBuf::from("models/bubble-yolo").join(self.model.file_name());
        let mut resolved_path = relative_path.clone();
        if !resolved_path.exists() {
            if let Ok(exe_path) = std::env::current_exe() {
                if let Some(exe_dir) = exe_path.parent() {
                    let exe_relative = exe_dir.join(&relative_path);
                    if exe_relative.exists() {
                        resolved_path = exe_relative;
                    }
                }
            }
        }

        if !resolved_path.exists() {
            anyhow::bail!(
                "YOLO Speech Bubble detector model not found at {}. Please download it in settings first.",
                resolved_path.display()
            );
        }

        let session = super::onnx_inference_engine::OnnxEngine::create_session(
            &resolved_path,
            self.gpu_backend,
            self.vram_limit_mb,
            self.worker_threads,
        )?;
        *session_guard = Some(session);
        Ok(())
    }

    pub fn detect_bubbles(&self, img: &DynamicImage) -> Result<Vec<BubbleBox>> {
        self.ensure_session()?;

        let mut session_guard = self.session.lock();
        let session = session_guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("YOLO session not initialized"))?;
        let shape = session
            .inputs()
            .first()
            .and_then(|input| input.dtype().tensor_shape())
            .ok_or_else(|| anyhow::anyhow!("YOLO model does not have a tensor input"))?;
        if shape.len() != 4 || (shape[1] > 0 && shape[1] != 3) {
            anyhow::bail!("Unsupported YOLO input shape: {:?}", shape);
        }
        let input_h = if shape[2] > 0 { shape[2] as u32 } else { 1280 };
        let input_w = if shape[3] > 0 { shape[3] as u32 } else { 1280 };

        let orig_w = img.width() as f32;
        let orig_h = img.height() as f32;

        // Calculate letterbox scaling factor to preserve aspect ratio (crucial for ultrawide screens)
        if orig_w == 0.0 || orig_h == 0.0 {
            anyhow::bail!("Cannot detect bubbles in an empty image");
        }
        let scale = (input_w as f32 / orig_w).min(input_h as f32 / orig_h);
        let resized = img
            .resize_exact(
                (orig_w * scale).round().max(1.0) as u32,
                (orig_h * scale).round().max(1.0) as u32,
                image::imageops::FilterType::Triangle,
            )
            .to_rgb8();

        let mut input =
            Array4::<f32>::from_elem((1, 3, input_h as usize, input_w as usize), 114.0 / 255.0);

        // Center the resized image in the 1280x1280 canvas
        let pad_x = (input_w - resized.width()) / 2;
        let pad_y = (input_h - resized.height()) / 2;

        for (x, y, pixel) in resized.enumerate_pixels() {
            let tx = x as usize + pad_x as usize;
            let ty = y as usize + pad_y as usize;
            if tx < input_w as usize && ty < input_h as usize {
                for c in 0..3 {
                    input[[0, c, ty, tx]] = pixel[c] as f32 / 255.0;
                }
            }
        }

        let input_tensor = ort::value::Value::from_array(input)
            .map_err(|e| anyhow::anyhow!("YOLO input tensor error: {}", e))?;

        let outputs = session
            .run(ort::inputs![input_tensor])
            .map_err(|e| anyhow::anyhow!("YOLO inference error: {}", e))?;

        let out = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| anyhow::anyhow!("YOLO output extract error: {}", e))?;

        let view = out.view();
        let shape = view.shape();

        let mut boxes = Vec::new();

        // 1. Check if End-to-End Head (e.g. YOLOv10/YOLO26 output shape: [1, 300, 6])
        if shape.len() == 3 && shape[2] == 6 {
            let num_detections = shape[1];
            for i in 0..num_detections {
                let x1 = view[[0, i, 0]];
                let y1 = view[[0, i, 1]];
                let x2 = view[[0, i, 2]];
                let y2 = view[[0, i, 3]];
                let prob = view[[0, i, 4]];
                let class_id = view[[0, i, 5]] as usize;

                if prob > 0.10 {
                    // Map back from 1280x1280 padded tensor coordinates to original image coordinates
                    let ox1 = ((x1 - pad_x as f32) / scale).clamp(0.0, orig_w);
                    let oy1 = ((y1 - pad_y as f32) / scale).clamp(0.0, orig_h);
                    let ox2 = ((x2 - pad_x as f32) / scale).clamp(0.0, orig_w);
                    let oy2 = ((y2 - pad_y as f32) / scale).clamp(0.0, orig_h);

                    let box_w = ox2 - ox1;
                    let box_h = oy2 - oy1;

                    // Smart Aspect-Ratio Aware Padding
                    // If vertical text (h > w * 1.2), pad more on top/bottom
                    let (pad_w, pad_h) = if box_h > box_w * 1.2 {
                        ((box_w * 0.06).max(6.0), (box_h * 0.12).max(12.0))
                    } else if box_w > box_h * 1.2 {
                        // Horizontal text
                        ((box_w * 0.12).max(12.0), (box_h * 0.06).max(6.0))
                    } else {
                        // Square-ish
                        ((box_w * 0.08).max(8.0), (box_h * 0.08).max(8.0))
                    };

                    let ex1 = (ox1 - pad_w).max(0.0);
                    let ey1 = (oy1 - pad_h).max(0.0);
                    let ex2 = (ox2 + pad_w).min(orig_w);
                    let ey2 = (oy2 + pad_h).min(orig_h);

                    boxes.push(BubbleBox {
                        x1: ex1,
                        y1: ey1,
                        x2: ex2,
                        y2: ey2,
                        prob,
                        class_id,
                    });
                }
            }
        } else if shape.len() == 3 && shape[1] >= 4 {
            // 2. Check if standard YOLOv8 output shape: [1, 4 + classes, anchors] (e.g. [1, 5, 8400])
            let num_anchors = shape[2];
            let num_classes = shape[1] - 4;

            for i in 0..num_anchors {
                let cx = view[[0, 0, i]];
                let cy = view[[0, 1, i]];
                let w = view[[0, 2, i]];
                let h = view[[0, 3, i]];

                let mut max_conf = 0.0;
                let mut max_class = 0;
                for c in 0..num_classes {
                    let conf = view[[0, 4 + c, i]];
                    if conf > max_conf {
                        max_conf = conf;
                        max_class = c;
                    }
                }

                if max_conf > 0.35 {
                    let x1 = cx - w / 2.0;
                    let y1 = cy - h / 2.0;
                    let x2 = cx + w / 2.0;
                    let y2 = cy + h / 2.0;

                    // Map back from 1280x1280 padded tensor coordinates to original image coordinates
                    let ox1 = ((x1 - pad_x as f32) / scale).clamp(0.0, orig_w);
                    let oy1 = ((y1 - pad_y as f32) / scale).clamp(0.0, orig_h);
                    let ox2 = ((x2 - pad_x as f32) / scale).clamp(0.0, orig_w);
                    let oy2 = ((y2 - pad_y as f32) / scale).clamp(0.0, orig_h);

                    let box_w = ox2 - ox1;
                    let box_h = oy2 - oy1;

                    // Smart Aspect-Ratio Aware Padding
                    let (pad_w, pad_h) = if box_h > box_w * 1.2 {
                        ((box_w * 0.06).max(6.0), (box_h * 0.12).max(12.0))
                    } else if box_w > box_h * 1.2 {
                        // Horizontal text
                        ((box_w * 0.12).max(12.0), (box_h * 0.06).max(6.0))
                    } else {
                        // Square-ish
                        ((box_w * 0.08).max(8.0), (box_h * 0.08).max(8.0))
                    };

                    let ex1 = (ox1 - pad_w).max(0.0);
                    let ey1 = (oy1 - pad_h).max(0.0);
                    let ex2 = (ox2 + pad_w).min(orig_w);
                    let ey2 = (oy2 + pad_h).min(orig_h);

                    boxes.push(BubbleBox {
                        x1: ex1,
                        y1: ey1,
                        x2: ex2,
                        y2: ey2,
                        prob: max_conf,
                        class_id: max_class,
                    });
                }
            }
            // YOLOv8 requires NMS post-processing
            boxes = nms(boxes, 0.45);
        } else {
            anyhow::bail!("Unsupported YOLO output tensor shape: {:?}", shape);
        }

        // Apply spatial dimension filtering to prevent oversized or microscopic boxes
        boxes.retain(|b| {
            let box_w = b.x2 - b.x1;
            let box_h = b.y2 - b.y1;
            box_w > 10.0 && box_h > 10.0 && box_w < orig_w && box_h < orig_h
        });

        Ok(boxes)
    }
}

impl crate::core::ports::BubbleDetector for YoloBubbleDetector {
    fn detect(
        &self,
        frame: &crate::core::ports::FrameRgba,
    ) -> Result<Vec<crate::core::ports::BubbleRegion>> {
        let image = image::RgbaImage::from_raw(frame.width, frame.height, (*frame.data).clone())
            .ok_or_else(|| anyhow::anyhow!("Invalid frame data for YOLO detection"))?;
        let boxes = nms(self.detect_bubbles(&DynamicImage::ImageRgba8(image))?, 0.6);
        Ok(boxes
            .into_iter()
            .map(|b| crate::core::ports::BubbleRegion {
                x1: b.x1,
                y1: b.y1,
                x2: b.x2,
                y2: b.y2,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires KTRANSLATOR_OCR_FIXTURE and the Nano and Small ONNX models in target"]
    fn compare_nano_and_small_on_reported_page() {
        use crate::core::ports::{BubbleDetector, FrameRgba};
        let path =
            std::env::var_os("KTRANSLATOR_OCR_FIXTURE").expect("set KTRANSLATOR_OCR_FIXTURE");
        let image = image::open(path).unwrap().to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let points = if frame.width == 825 && frame.height == 1311 {
            [
                (445.0, 375.0),
                (610.0, 380.0),
                (410.0, 645.0),
                (690.0, 1005.0),
                (285.0, 1240.0),
                (465.0, 1240.0),
            ]
        } else {
            [
                (530.0, 413.0),
                (155.0, 675.0),
                (340.0, 952.0),
                (220.0, 1054.0),
                (835.0, 935.0),
                (750.0, 1055.0),
            ]
        };
        for (path, model) in [
            ("target/yolo-validation.onnx", BubbleYoloModel::Nano),
            ("target/yolo26s-validation.onnx", BubbleYoloModel::Small),
        ] {
            let session = super::super::onnx_inference_engine::OnnxEngine::create_session(
                path,
                GpuBackend::Cpu,
                0,
                4,
            )
            .unwrap();
            let detector = YoloBubbleDetector {
                session: Arc::new(Mutex::new(Some(session))),
                gpu_backend: GpuBackend::Cpu,
                vram_limit_mb: 0,
                worker_threads: 4,
                model,
            };
            let _ = detector.detect(&frame).unwrap();
            let mut elapsed = Vec::new();
            let mut boxes = Vec::new();
            for _ in 0..3 {
                let start = std::time::Instant::now();
                boxes = detector.detect(&frame).unwrap();
                elapsed.push(start.elapsed());
            }
            elapsed.sort();
            eprintln!("model={path} median={:?} boxes={}", elapsed[1], boxes.len());
            for (index, &(x, y)) in points.iter().enumerate() {
                eprintln!(
                    "  region {index}: {}",
                    boxes
                        .iter()
                        .any(|b| b.x1 <= x && b.x2 >= x && b.y1 <= y && b.y2 >= y)
                );
            }
            for b in &boxes {
                eprintln!("  [{:.0},{:.0},{:.0},{:.0}]", b.x1, b.y1, b.x2, b.y2);
            }
        }
    }

    #[test]
    #[ignore = "requires KTRANSLATOR_OCR_FIXTURE, YOLO models and local PaddleOCR models"]
    fn compare_nano_and_small_page_ocr() {
        use crate::core::ports::{FrameRgba, OcrEngine};
        use crate::core::settings::{ImageProcessingSettings, PpocrModelSuite, TextDetectorMode};
        let path =
            std::env::var_os("KTRANSLATOR_OCR_FIXTURE").expect("set KTRANSLATOR_OCR_FIXTURE");
        let image = image::open(path).unwrap().to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            super::super::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
                "target/ocr-model-check/models".into(),
                PpocrModelSuite::CnEnMobile,
                GpuBackend::Cpu,
                0,
                4,
            ),
        );
        let settings = ImageProcessingSettings {
            resize_scale: 2.0,
            ..Default::default()
        };
        for (path, model) in [
            ("target/yolo-validation.onnx", BubbleYoloModel::Nano),
            ("target/yolo26s-validation.onnx", BubbleYoloModel::Small),
        ] {
            let session = super::super::onnx_inference_engine::OnnxEngine::create_session(
                path,
                GpuBackend::Cpu,
                0,
                4,
            )
            .unwrap();
            let detector = YoloBubbleDetector {
                session: Arc::new(Mutex::new(Some(session))),
                gpu_backend: GpuBackend::Cpu,
                vram_limit_mb: 0,
                worker_threads: 4,
                model,
            };
            let start = std::time::Instant::now();
            let (groups, boxes, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
                &frame,
                &engine,
                None,
                Some(&detector),
                TextDetectorMode::YoloBubble,
                &settings,
                false,
            )
            .unwrap();
            eprintln!(
                "model={model:?} time={:?} boxes={} groups={}",
                start.elapsed(),
                boxes.len(),
                groups.len()
            );
            for group in &groups {
                eprintln!(
                    "  {:?}",
                    group
                        .iter()
                        .map(|line| line.text.as_str())
                        .collect::<Vec<_>>()
                );
            }
            assert!(
                groups
                    .iter()
                    .flatten()
                    .any(|line| line.text.to_uppercase().contains("PRINCE"))
            );
        }
    }

    #[test]
    #[ignore = "requires synthetic page and installed YOLO/Paddle models"]
    fn synthetic_page_preserves_text_in_each_detected_region() {
        use crate::core::ports::{FrameRgba, OcrEngine};
        use crate::infrastructure::settings::{
            ImageProcessingSettings, PpocrModelSuite, TextDetectorMode,
        };
        let session = super::super::onnx_inference_engine::OnnxEngine::create_session(
            "target/yolo-validation.onnx",
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let detector = Arc::new(YoloBubbleDetector {
            session: Arc::new(Mutex::new(Some(session))),
            gpu_backend: GpuBackend::Cpu,
            vram_limit_mb: 0,
            worker_threads: 2,
            model: BubbleYoloModel::Nano,
        });
        let image = image::open("tests/fixtures/ocr-layout-synthetic.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            super::super::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
                "target/ocr-model-check/models".into(),
                PpocrModelSuite::CnEnMobile,
                GpuBackend::Cpu,
                0,
                2,
            ),
        );
        let (groups, boxes, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            None,
            Some(detector.as_ref()),
            TextDetectorMode::YoloBubble,
            &ImageProcessingSettings::default(),
            false,
        )
        .unwrap();
        eprintln!("bubbles={} groups={}", boxes.len(), groups.len());
        for group in &groups {
            eprintln!(
                "{:?}",
                group
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
            );
        }
        assert!(
            groups
                .iter()
                .flatten()
                .any(|line| line.text.to_uppercase().contains("CONFIDENT"))
        );
        assert!(
            groups
                .iter()
                .flatten()
                .any(|line| line.text.to_uppercase().contains("CHANNEL"))
        );
    }

    #[test]
    #[ignore = "requires target/yolo-validation.onnx"]
    fn real_model_runs_on_non_square_frame() {
        let session = super::super::onnx_inference_engine::OnnxEngine::create_session(
            "target/yolo-validation.onnx",
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let detector = YoloBubbleDetector {
            session: Arc::new(Mutex::new(Some(session))),
            gpu_backend: GpuBackend::Cpu,
            vram_limit_mb: 0,
            worker_threads: 2,
            model: BubbleYoloModel::Nano,
        };
        let image = DynamicImage::new_rgb8(640, 360);
        assert!(detector.detect_bubbles(&image).is_ok());
        let example = image::open("tests/fixtures/ocr-bubbles-japanese.png").unwrap();
        let boxes = detector.detect_bubbles(&example).unwrap();
        assert!(
            !boxes.is_empty(),
            "speech bubbles should be detected in the example image"
        );
        assert!(boxes.iter().all(|b| b.x1 >= 0.0
            && b.y1 >= 0.0
            && b.x2 <= example.width() as f32
            && b.y2 <= example.height() as f32));
    }

    #[test]
    #[ignore = "requires validation assets and an English Windows OCR language pack"]
    fn real_model_and_windows_ocr_process_bubble_crops() {
        use crate::core::ports::{FrameRgba, OcrEngine};
        use crate::core::types::LanguageTag;
        use crate::infrastructure::settings::{ImageProcessingSettings, TextDetectorMode};
        let session = super::super::onnx_inference_engine::OnnxEngine::create_session(
            "target/yolo-validation.onnx",
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let detector = Arc::new(YoloBubbleDetector {
            session: Arc::new(Mutex::new(Some(session))),
            gpu_backend: GpuBackend::Cpu,
            vram_limit_mb: 0,
            worker_threads: 2,
            model: BubbleYoloModel::Nano,
        });
        let image = image::open("tests/fixtures/ocr-bubbles-japanese.png")
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> =
            Arc::new(super::super::windows_native_ocr_adapter::WindowsOcr::new());
        let (groups, boxes, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            Some(&LanguageTag("en".into())),
            Some(detector.as_ref()),
            TextDetectorMode::YoloBubble,
            &ImageProcessingSettings::default(),
            false,
        )
        .unwrap();
        assert!(!boxes.is_empty());
        assert!(
            groups
                .iter()
                .flatten()
                .any(|line| !line.text.trim().is_empty())
        );
        assert!(
            groups
                .iter()
                .flatten()
                .all(|line| line.bubble_idx.is_some())
        );
    }
}
