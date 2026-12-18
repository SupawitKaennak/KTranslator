use crate::core::ports::{BubbleDetector, BubbleRegion, FrameRgba};
use crate::infrastructure::settings::GpuBackend;
use anyhow::{Context, Result};
use ndarray::{Array2, Array4};
use ort::session::Session;
use parking_lot::Mutex;

pub struct ComicTextDetector {
    session: Mutex<DetectorSession>,
    backend: GpuBackend,
    vram_limit_mb: u32,
    threads: usize,
}

struct DetectorSession {
    session: Option<Session>,
    backend: GpuBackend,
    path: Option<std::path::PathBuf>,
}

fn retry_on_cpu<T>(
    backend: GpuBackend,
    initial: Result<T>,
    retry: impl FnOnce() -> Result<T>,
) -> Result<(T, GpuBackend)> {
    match initial {
        Ok(value) => Ok((value, backend)),
        Err(error) if backend != GpuBackend::Cpu => {
            tracing::warn!(
                ?error,
                ?backend,
                "Comic detector GPU failed; retrying on CPU"
            );
            Ok((
                retry().context("Comic detector CPU fallback failed")?,
                GpuBackend::Cpu,
            ))
        }
        Err(error) => Err(error),
    }
}

impl ComicTextDetector {
    pub fn new(backend: GpuBackend, vram_limit_mb: u32, threads: usize) -> Self {
        Self {
            session: Mutex::new(DetectorSession {
                session: None,
                backend,
                path: None,
            }),
            backend,
            vram_limit_mb,
            threads,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Detection {
    class: i64,
    score: f32,
    region: BubbleRegion,
}

fn inside_fraction(inner: BubbleRegion, outer: BubbleRegion) -> f32 {
    let w = (inner.x2.min(outer.x2) - inner.x1.max(outer.x1)).max(0.0);
    let h = (inner.y2.min(outer.y2) - inner.y1.max(outer.y1)).max(0.0);
    let area = (inner.x2 - inner.x1) * (inner.y2 - inner.y1);
    if area > 0.0 { w * h / area } else { 0.0 }
}

// Use text boxes inside a bubble to avoid reading its border and artwork.
// Combine text boxes in the same bubble so their lines remain grouped.
fn regions_from_detections(detections: &[Detection], width: u32, height: u32) -> Vec<BubbleRegion> {
    let mut valid: Vec<_> = detections
        .iter()
        .copied()
        .filter_map(|mut d| {
            if d.score < 0.3 || !d.score.is_finite() || !(0..=2).contains(&d.class) {
                return None;
            }
            let r = &mut d.region;
            if ![r.x1, r.y1, r.x2, r.y2].iter().all(|v| v.is_finite()) {
                return None;
            }
            r.x1 = r.x1.clamp(0.0, width as f32);
            r.x2 = r.x2.clamp(0.0, width as f32);
            r.y1 = r.y1.clamp(0.0, height as f32);
            r.y2 = r.y2.clamp(0.0, height as f32);
            if r.x2 - r.x1 < 5.0 || r.y2 - r.y1 < 5.0 {
                return None;
            }
            Some(d)
        })
        .collect();
    valid.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut bubbles: Vec<BubbleRegion> = Vec::new();
    for d in valid.iter().filter(|d| d.class == 0) {
        if !bubbles.iter().any(|r| inside_fraction(d.region, *r) >= 0.6) {
            bubbles.push(d.region);
        }
    }
    let mut children = vec![Vec::new(); bubbles.len()];
    let mut unattached = Vec::new();
    for d in valid.iter().filter(|d| d.class == 1 || d.class == 2) {
        let parent = bubbles
            .iter()
            .enumerate()
            .map(|(i, b)| (i, inside_fraction(d.region, *b)))
            .filter(|(_, overlap)| *overlap >= 0.6)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        if let Some(index) = parent {
            children[index].push(d.region);
        } else if !unattached
            .iter()
            .any(|r| inside_fraction(d.region, *r) >= 0.6)
        {
            unattached.push(d.region);
        }
    }
    let mut regions = Vec::new();
    for (bubble, child_boxes) in bubbles.into_iter().zip(children) {
        let Some(first) = child_boxes.first().copied() else {
            regions.push(bubble);
            continue;
        };
        let union = child_boxes.iter().skip(1).fold(first, |a, b| BubbleRegion {
            x1: a.x1.min(b.x1),
            y1: a.y1.min(b.y1),
            x2: a.x2.max(b.x2),
            y2: a.y2.max(b.y2),
        });
        let pad_x = ((union.x2 - union.x1) * 0.10).max(6.0);
        let pad_y = ((union.y2 - union.y1) * 0.10).max(6.0);
        regions.push(BubbleRegion {
            x1: (union.x1 - pad_x).max(0.0),
            y1: (union.y1 - pad_y).max(0.0),
            x2: (union.x2 + pad_x).min(width as f32),
            y2: (union.y2 + pad_y).min(height as f32),
        });
    }
    regions.extend(unattached);
    regions
}

impl BubbleDetector for ComicTextDetector {
    fn detect(&self, frame: &FrameRgba) -> Result<Vec<BubbleRegion>> {
        let mut guard = self.session.lock();
        if guard.session.is_none() {
            let path = crate::infrastructure::asset_download_manager::comic_text_model_path()
                .context(
                    "Comic text detector model is missing or invalid; download it in OCR System",
                )?;
            let initial = super::onnx_inference_engine::OnnxEngine::create_session(
                &path,
                self.backend,
                self.vram_limit_mb,
                self.threads,
            );
            let (session, backend) = retry_on_cpu(self.backend, initial, || {
                super::onnx_inference_engine::OnnxEngine::create_session(
                    &path,
                    GpuBackend::Cpu,
                    0,
                    self.threads,
                )
            })?;
            guard.backend = backend;
            guard.path = Some(path);
            guard.session = Some(session);
        }
        let rgba = image::RgbaImage::from_raw(frame.width, frame.height, (*frame.data).clone())
            .context("Invalid comic detector frame")?;
        let resized =
            image::imageops::resize(&rgba, 640, 640, image::imageops::FilterType::Triangle);
        let mut input = Array4::<f32>::zeros((1, 3, 640, 640));
        for (x, y, pixel) in resized.enumerate_pixels() {
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = pixel[c] as f32 / 255.0;
            }
        }
        let result = infer(
            guard.session.as_mut().expect("session initialized"),
            &input,
            frame.width,
            frame.height,
        );
        let backend = guard.backend;
        let (detections, actual_backend) = retry_on_cpu(backend, result, || {
            let path = guard.path.as_ref().expect("initialized session has a path");
            let session = super::onnx_inference_engine::OnnxEngine::create_session(
                path,
                GpuBackend::Cpu,
                0,
                self.threads,
            )
            .context("Comic detector CPU fallback initialization failed")?;
            guard.session = Some(session);
            guard.backend = GpuBackend::Cpu;
            infer(
                guard.session.as_mut().expect("CPU session initialized"),
                &input,
                frame.width,
                frame.height,
            )
        })?;
        guard.backend = actual_backend;
        Ok(regions_from_detections(
            &detections,
            frame.width,
            frame.height,
        ))
    }
}

fn infer(
    session: &mut Session,
    input: &Array4<f32>,
    width: u32,
    height: u32,
) -> Result<Vec<Detection>> {
    let sizes = Array2::from_shape_vec((1, 2), vec![width as i64, height as i64])?;
    let image_tensor = ort::value::Value::from_array(input.clone())?;
    let size_tensor = ort::value::Value::from_array(sizes)?;
    let outputs =
        session.run(ort::inputs!["images" => image_tensor, "orig_target_sizes" => size_tensor])?;
    let labels = outputs["labels"].try_extract_array::<i64>()?;
    let boxes = outputs["boxes"].try_extract_array::<f32>()?;
    let scores = outputs["scores"].try_extract_array::<f32>()?;
    anyhow::ensure!(
        labels.ndim() == 2
            && scores.ndim() == 2
            && boxes.ndim() == 3
            && labels.shape()[0] == 1
            && scores.shape()[0] == 1
            && boxes.shape()[0] == 1
            && boxes.shape()[2] == 4
            && labels.shape()[1] == scores.shape()[1]
            && labels.shape()[1] == boxes.shape()[1],
        "Unexpected comic detector output shape"
    );
    let detections: Vec<_> = (0..labels.shape()[1])
        .map(|i| Detection {
            class: labels[[0, i]],
            score: scores[[0, i]],
            region: BubbleRegion {
                x1: boxes[[0, i, 0]],
                y1: boxes[[0, i, 1]],
                x2: boxes[[0, i, 2]],
                y2: boxes[[0, i, 3]],
            },
        })
        .collect();
    Ok(detections)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_errors_retry_on_cpu_and_cpu_errors_do_not_retry() {
        let calls = std::cell::Cell::new(0);
        let result = retry_on_cpu(
            GpuBackend::DirectMl,
            Err(anyhow::anyhow!("DirectML init")),
            || {
                calls.set(calls.get() + 1);
                Ok(7)
            },
        )
        .unwrap();
        assert_eq!(result, (7, GpuBackend::Cpu));
        assert_eq!(calls.get(), 1);
        assert!(
            retry_on_cpu::<u8>(GpuBackend::Cpu, Err(anyhow::anyhow!("CPU failure")), || {
                calls.set(calls.get() + 1);
                Ok(9)
            })
            .is_err()
        );
        assert_eq!(calls.get(), 1);
        let result = retry_on_cpu(GpuBackend::DirectMl, Ok(3), || {
            calls.set(calls.get() + 1);
            Ok(9)
        })
        .unwrap();
        assert_eq!(result, (3, GpuBackend::DirectMl));
        assert_eq!(calls.get(), 1);
    }
    #[test]
    fn groups_inside_text_and_keeps_free_text() {
        let rect = |x1, y1, x2, y2| BubbleRegion { x1, y1, x2, y2 };
        let items = [
            Detection {
                class: 0,
                score: 0.9,
                region: rect(0.0, 0.0, 100.0, 100.0),
            },
            Detection {
                class: 1,
                score: 0.8,
                region: rect(10.0, 10.0, 90.0, 90.0),
            },
            Detection {
                class: 2,
                score: 0.7,
                region: rect(120.0, 10.0, 180.0, 50.0),
            },
            Detection {
                class: 1,
                score: 0.2,
                region: rect(0.0, 120.0, 50.0, 180.0),
            },
        ];
        let result = regions_from_detections(&items, 200, 200);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], rect(2.0, 2.0, 98.0, 98.0));
        assert_eq!(result[1], items[2].region);
    }
    #[test]
    #[ignore = "requires the downloaded model and KTRANSLATOR_OCR_FIXTURE"]
    fn actual_model_on_user_image() {
        let image = image::open(std::env::var_os("KTRANSLATOR_OCR_FIXTURE").unwrap())
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: std::sync::Arc::new(image.into_raw()),
        };
        let detector = ComicTextDetector::new(GpuBackend::Cpu, 0, 4);
        let regions = detector.detect(&frame).unwrap();
        eprintln!("detected {} regions: {regions:?}", regions.len());
        assert!(regions.len() >= 6);
    }

    #[test]
    #[ignore = "requires the downloaded model and KTRANSLATOR_OCR_FIXTURE on a Windows DirectML system"]
    fn directml_or_cpu_fallback_on_user_image() {
        let image = image::open(std::env::var_os("KTRANSLATOR_OCR_FIXTURE").unwrap())
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: std::sync::Arc::new(image.into_raw()),
        };
        let detector = ComicTextDetector::new(GpuBackend::DirectMl, 0, 4);
        let regions = detector.detect(&frame).unwrap();
        eprintln!(
            "actual backend: {:?}, detected {} regions",
            detector.session.lock().backend,
            regions.len()
        );
        assert!(regions.len() >= 6);
        let backend = detector.session.lock().backend;
        let second = detector.detect(&frame).unwrap();
        assert_eq!(detector.session.lock().backend, backend);
        assert!(second.len() >= 6);
    }

    #[test]
    #[ignore = "requires the comic detector, PaddleOCR models and KTRANSLATOR_OCR_FIXTURE"]
    fn comic_detector_and_paddle_read_user_page() {
        use crate::core::ports::OcrEngine;
        use crate::core::settings::{ImageProcessingSettings, PpocrModelSuite, TextDetectorMode};
        use std::sync::Arc;
        let image = image::open(std::env::var_os("KTRANSLATOR_OCR_FIXTURE").unwrap())
            .unwrap()
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(
            super::super::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
                "target/release/models/ppocr".into(),
                PpocrModelSuite::CnEnMobile,
                GpuBackend::Cpu,
                0,
                4,
            ),
        );
        let detector = ComicTextDetector::new(GpuBackend::Cpu, 0, 4);
        let settings = ImageProcessingSettings {
            resize_scale: 2.0,
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let (groups, boxes, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
            &frame,
            &engine,
            None,
            Some(&detector),
            TextDetectorMode::ComicTextBubble,
            &settings,
            false,
        )
        .unwrap();
        eprintln!(
            "time={:?} regions={} groups={}",
            start.elapsed(),
            boxes.len(),
            groups.len()
        );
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
                .any(|line| line.text.to_uppercase().contains("PRINCE"))
        );
    }
}
