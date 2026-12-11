//! Comic text segmentation model: 384px letterboxed uint8 RGB -> probabilities.
use crate::core::usecases::adaptive_inpaint::RepairRegion;
use crate::infrastructure::settings::GpuBackend;
use anyhow::{Context, Result};
use image::{ImageBuffer, Luma, Rgb, imageops::FilterType};
use ndarray::Array4;
use ort::session::Session;
use std::path::{Path, PathBuf};

const SIDE: u32 = 384;

pub fn model_path() -> Option<PathBuf> {
    let path = crate::infrastructure::asset_download_manager::TEXT_MASK_MODEL.path;
    let valid =
        |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 50 * 1024 * 1024);
    let local = PathBuf::from(path);
    if valid(&local) {
        return Some(local);
    }
    let exe = std::env::current_exe().ok()?;
    let adjacent = exe.parent()?.join(path);
    valid(&adjacent).then_some(adjacent)
}

pub struct TextMaskModel {
    session: Session,
    path: PathBuf,
    threads: usize,
    backend: GpuBackend,
    cpu_fallback: bool,
}

impl TextMaskModel {
    pub fn new(path: &Path, backend: GpuBackend, vram_mb: u32, threads: usize) -> Result<Self> {
        let mut actual = backend;
        let initial = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
            path, backend, vram_mb, threads,
        );
        let session = super::retry_on_cpu(initial, backend, || {
            let session = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
                path,
                GpuBackend::Cpu,
                0,
                threads,
            )?;
            actual = GpuBackend::Cpu;
            Ok(session)
        })?;
        Ok(Self {
            session,
            path: path.to_path_buf(),
            threads,
            backend: actual,
            cpu_fallback: backend != GpuBackend::Cpu && actual == GpuBackend::Cpu,
        })
    }

    pub fn used_cpu_fallback(&self) -> bool {
        self.cpu_fallback
    }

    pub fn segment(&mut self, region: &RepairRegion) -> Result<Vec<f32>> {
        let initial = self.segment_once(region);
        let backend = self.backend;
        super::retry_on_cpu(initial, backend, || {
            let session = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
                &self.path,
                GpuBackend::Cpu,
                0,
                self.threads,
            )?;
            self.session = session;
            self.backend = GpuBackend::Cpu;
            self.cpu_fallback = true;
            self.segment_once(region)
        })
    }

    fn segment_once(&mut self, region: &RepairRegion) -> Result<Vec<f32>> {
        let image =
            ImageBuffer::<Rgb<u8>, _>::from_raw(region.width, region.height, region.rgb.clone())
                .context("Invalid text-mask crop")?;
        let scale = (SIDE as f32 / region.width as f32).min(SIDE as f32 / region.height as f32);
        let rw = ((region.width as f32 * scale).round() as u32).clamp(1, SIDE);
        let rh = ((region.height as f32 * scale).round() as u32).clamp(1, SIDE);
        let resized = image::imageops::resize(&image, rw, rh, FilterType::Triangle);
        let mut input = Array4::<u8>::zeros((1, 3, SIDE as usize, SIDE as usize));
        for y in 0..rh {
            for x in 0..rw {
                let pixel = resized.get_pixel(x, y);
                for c in 0..3 {
                    input[[0, c, y as usize, x as usize]] = pixel[c];
                }
            }
        }
        let output = self
            .session
            .run(ort::inputs!["image" => ort::value::Value::from_array(input)?])?;
        let probabilities = output[0].try_extract_array::<f32>()?;
        anyhow::ensure!(
            probabilities.shape() == [1, 1, SIDE as usize, SIDE as usize],
            "Unexpected text-mask output shape: {:?}",
            probabilities.shape()
        );
        let mut mask = ImageBuffer::<Luma<f32>, Vec<f32>>::new(rw, rh);
        for y in 0..rh {
            for x in 0..rw {
                let value = probabilities[[0, 0, y as usize, x as usize]];
                mask.put_pixel(
                    x,
                    y,
                    Luma([if value.is_finite() {
                        value.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }]),
                );
            }
        }
        let mask =
            image::imageops::resize(&mask, region.width, region.height, FilterType::Triangle);
        Ok(mask.pixels().map(|p| p[0]).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires target/inpaint-check/comic-text-mask.onnx and the local screenshot-derived fixture"]
    fn real_text_mask_refines_a_dense_fixture_without_losing_letters() {
        let path = Path::new("target/inpaint-check/comic-fixture.png");
        let rgb = image::open(path).unwrap().to_rgb8();
        let truth = image::open("target/inpaint-check/comic-fixture-label.png")
            .unwrap()
            .to_luma8();
        let mut region = RepairRegion {
            x: 0,
            y: 0,
            width: rgb.width(),
            height: rgb.height(),
            rgb: rgb.into_raw(),
            mask: vec![0; truth.width() as usize * truth.height() as usize],
            textured: true,
        };
        let mut model = TextMaskModel::new(
            Path::new("target/inpaint-check/comic-text-mask.onnx"),
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let prediction = model.segment(&region).unwrap();
        let true_pixels = truth.pixels().filter(|p| p[0] != 0).count();
        let matched = truth
            .pixels()
            .zip(&prediction)
            .filter(|(p, predicted)| p[0] != 0 && **predicted >= 0.5)
            .count();
        assert!(
            matched * 100 / true_pixels > 85,
            "text recall: {matched}/{true_pixels}"
        );
        let line = crate::core::ports::OcrTextLine {
            x: 16.0,
            y: 16.0,
            w: 129.0,
            h: 25.0,
            ..Default::default()
        };
        let refined = crate::core::usecases::adaptive_inpaint::apply_segmentation(
            &mut region,
            &line,
            &prediction,
        )
        .expect("the model mask should be recoverable");
        assert!(refined, "dense mask should use a more selective threshold");
        let covered = truth
            .pixels()
            .zip(&region.mask)
            .filter(|(p, selected)| p[0] != 0 && **selected != 0)
            .count();
        assert!(
            covered * 100 / true_pixels >= 90,
            "refined mask text coverage: {covered}/{true_pixels}"
        );
    }

    #[test]
    #[ignore = "requires both LaMa models, text-mask model and the local screenshot-derived fixture"]
    fn real_text_mask_can_drive_both_lama_models() {
        use crate::infrastructure::settings::InpaintModel;
        let rgb = image::open("target/inpaint-check/comic-fixture.png")
            .unwrap()
            .to_rgb8();
        let mut region = RepairRegion {
            x: 0,
            y: 0,
            width: rgb.width(),
            height: rgb.height(),
            rgb: rgb.into_raw(),
            mask: vec![0; 161 * 57],
            textured: true,
        };
        let mut segmenter = TextMaskModel::new(
            Path::new("target/inpaint-check/comic-text-mask.onnx"),
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let prediction = segmenter.segment(&region).unwrap();
        let line = crate::core::ports::OcrTextLine {
            x: 6.0,
            y: 6.0,
            w: 149.0,
            h: 44.0,
            ..Default::default()
        };
        assert!(
            crate::core::usecases::adaptive_inpaint::apply_segmentation(
                &mut region,
                &line,
                &prediction
            )
            .is_ok()
        );
        let masked = region.mask.iter().filter(|&&m| m != 0).count();
        assert!(masked > 100);
        for (path, kind) in [
            ("target/inpaint-check/lama_fp32.onnx", InpaintModel::BigLama),
            (
                "target/inpaint-check/lama-manga.onnx",
                InpaintModel::LamaManga,
            ),
        ] {
            let mut model =
                super::super::LamaInpainter::new(Path::new(path), kind, GpuBackend::Cpu, 0, 2)
                    .unwrap();
            let patch = model.repair(&region).unwrap();
            assert_eq!(
                patch.rgba.chunks_exact(4).filter(|p| p[3] != 0).count(),
                masked
            );
            assert!(
                region
                    .mask
                    .iter()
                    .zip(patch.rgba.chunks_exact(4))
                    .all(|(&m, p)| m != 0 || p[3] == 0)
            );
        }
    }

    #[test]
    #[ignore = "requires the manga LaMa, text-mask model and screenshot-derived fixture"]
    fn refined_mask_inpaints_text_over_detailed_art_without_touching_other_pixels() {
        use crate::infrastructure::settings::InpaintModel;
        let source = image::open("target/inpaint-check/comic-fixture.png")
            .unwrap()
            .to_rgb8();
        let clean = image::open("target/inpaint-check/comic-fixture-clean.png")
            .unwrap()
            .to_rgb8();
        let truth = image::open("target/inpaint-check/comic-fixture-label.png")
            .unwrap()
            .to_luma8();
        let mut region = RepairRegion {
            x: 0,
            y: 0,
            width: source.width(),
            height: source.height(),
            rgb: source.clone().into_raw(),
            mask: vec![0; source.width() as usize * source.height() as usize],
            textured: true,
        };
        let mut segmenter = TextMaskModel::new(
            Path::new("target/inpaint-check/comic-text-mask.onnx"),
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let prediction = segmenter.segment(&region).unwrap();
        let line = crate::core::ports::OcrTextLine {
            x: 16.0,
            y: 16.0,
            w: 129.0,
            h: 25.0,
            ..Default::default()
        };
        assert_eq!(
            crate::core::usecases::adaptive_inpaint::apply_segmentation(
                &mut region,
                &line,
                &prediction
            ),
            Ok(true)
        );
        let mut model = super::super::LamaInpainter::new(
            Path::new("target/inpaint-check/lama-manga.onnx"),
            InpaintModel::LamaManga,
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        let patch = model.repair(&region).unwrap();
        let mut result = source.clone();
        let mut before = 0u64;
        let mut after = 0u64;
        let mut samples = 0u64;
        for (i, pixel) in result.pixels_mut().enumerate() {
            let old = pixel.0;
            let output = &patch.rgba[i * 4..i * 4 + 4];
            if output[3] != 0 {
                pixel.0.copy_from_slice(&output[..3]);
            } else {
                assert_eq!(pixel.0, old);
            }
            if truth.as_raw()[i] != 0 {
                for c in 0..3 {
                    let expected = clean.as_raw()[i * 3 + c] as i32;
                    before += (old[c] as i32 - expected).unsigned_abs() as u64;
                    after += (pixel[c] as i32 - expected).unsigned_abs() as u64;
                    samples += 1;
                }
            }
        }
        result
            .save("target/inpaint-check/comic-refined-result.png")
            .unwrap();
        eprintln!(
            "text-pixel MAE before={:.1}, after={:.1}",
            before as f64 / samples as f64,
            after as f64 / samples as f64
        );
        assert!(
            after < before,
            "inpainting should improve the test image on the synthetic text area"
        );
    }

    #[test]
    #[ignore = "requires local LaMa and text-mask ONNX test models"]
    fn text_mask_inference_failure_retries_on_cpu() {
        let source = image::open("target/inpaint-check/comic-fixture.png")
            .unwrap()
            .to_rgb8();
        let region = RepairRegion {
            x: 0,
            y: 0,
            width: source.width(),
            height: source.height(),
            rgb: source.clone().into_raw(),
            mask: vec![0; source.width() as usize * source.height() as usize],
            textured: true,
        };
        let mut model = TextMaskModel::new(
            Path::new("target/inpaint-check/comic-text-mask.onnx"),
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        model.session = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
            "target/inpaint-check/lama_fp32.onnx",
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        model.backend = GpuBackend::DirectMl;
        let mask = model.segment(&region).unwrap();
        assert!(model.used_cpu_fallback());
        assert_eq!(model.backend, GpuBackend::Cpu);
        assert!(mask.iter().any(|&probability| probability >= 0.5));
        assert!(model.segment(&region).is_ok());
    }
}
