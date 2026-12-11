//! LaMa ONNX adapter. Only the masked pixels are returned to the overlay.
pub mod text_mask;
use crate::core::usecases::adaptive_inpaint::{RepairPatch, RepairRegion};
use crate::infrastructure::settings::{GpuBackend, InpaintModel};
use anyhow::{Context, Result};
use image::{ImageBuffer, Luma, Rgb, imageops::FilterType};
use ndarray::Array4;
use ort::session::Session;
use std::path::{Path, PathBuf};

const SIDE: u32 = 512;

/// Project every masked source pixel onto every overlapping destination pixel.
/// Nearest-neighbour downsampling can otherwise drop thin text completely.
fn resize_mask_conservatively(mask: &ImageBuffer<Luma<u8>, Vec<u8>>, width: u32, height: u32) -> ImageBuffer<Luma<u8>, Vec<u8>> {
    let (source_width, source_height) = mask.dimensions();
    let mut result = ImageBuffer::<Luma<u8>, Vec<u8>>::new(width, height);
    for (x, y, pixel) in mask.enumerate_pixels() {
        if pixel[0] == 0 { continue; }
        let x0 = (u64::from(x) * u64::from(width) / u64::from(source_width)) as u32;
        let y0 = (u64::from(y) * u64::from(height) / u64::from(source_height)) as u32;
        let x1 = (u64::from(x + 1) * u64::from(width)).div_ceil(u64::from(source_width)) as u32;
        let y1 = (u64::from(y + 1) * u64::from(height)).div_ceil(u64::from(source_height)) as u32;
        for dy in y0..y1.min(height) {
            for dx in x0..x1.min(width) { result.put_pixel(dx, dy, Luma([255])); }
        }
    }
    result
}

/// Retry a failed GPU operation once on CPU. Keep the original error if both
/// providers fail so the caller can diagnose either problem.
fn retry_on_cpu<T>(
    initial: Result<T>,
    backend: GpuBackend,
    fallback: impl FnOnce() -> Result<T>,
) -> Result<T> {
    match initial {
        Ok(value) => Ok(value),
        Err(error) if backend != GpuBackend::Cpu => {
            tracing::warn!(
                ?backend,
                "Inpainting GPU operation failed; retrying on CPU: {error:#}"
            );
            fallback().with_context(|| format!("GPU failed: {error:#}; CPU retry failed"))
        }
        Err(error) => Err(error),
    }
}
pub fn model_path(model: InpaintModel) -> Option<PathBuf> {
    let path = crate::infrastructure::asset_download_manager::inpaint_asset(model).path;
    let local = PathBuf::from(path);
    if std::fs::metadata(&local).is_ok_and(|m| m.is_file() && m.len() > 190 * 1024 * 1024) {
        return Some(local);
    }
    let exe = std::env::current_exe().ok()?;
    let beside_exe = exe.parent()?.join(path);
    std::fs::metadata(&beside_exe)
        .is_ok_and(|m| m.is_file() && m.len() > 190 * 1024 * 1024)
        .then_some(beside_exe)
}

pub struct LamaInpainter {
    session: Session,
    model: InpaintModel,
    path: PathBuf,
    threads: usize,
    backend: GpuBackend,
    cpu_fallback: bool,
}

impl LamaInpainter {
    pub fn new(
        path: &Path,
        model: InpaintModel,
        backend: GpuBackend,
        vram_mb: u32,
        threads: usize,
    ) -> Result<Self> {
        let mut actual = backend;
        let initial = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
            path, backend, vram_mb, threads,
        );
        let session = retry_on_cpu(initial, backend, || {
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
            model,
            path: path.to_path_buf(),
            threads,
            backend: actual,
            cpu_fallback: backend != GpuBackend::Cpu && actual == GpuBackend::Cpu,
        })
    }

    pub fn repair(&mut self, region: &RepairRegion) -> Result<RepairPatch> {
        let initial = self.repair_once(region);
        let backend = self.backend;
        retry_on_cpu(initial, backend, || {
            let session = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
                &self.path,
                GpuBackend::Cpu,
                0,
                self.threads,
            )?;
            self.session = session;
            self.backend = GpuBackend::Cpu;
            self.cpu_fallback = true;
            self.repair_once(region)
        })
    }

    pub fn used_cpu_fallback(&self) -> bool {
        self.cpu_fallback
    }

    fn repair_once(&mut self, region: &RepairRegion) -> Result<RepairPatch> {
        let rgb =
            ImageBuffer::<Rgb<u8>, _>::from_raw(region.width, region.height, region.rgb.clone())
                .context("Invalid inpainting image")?;
        let mask = ImageBuffer::<Luma<u8>, _>::from_raw(
            region.width,
            region.height,
            region
                .mask
                .iter()
                .map(|v| v.saturating_mul(255))
                .collect::<Vec<_>>(),
        )
        .context("Invalid inpainting mask")?;
        let scale = (SIDE as f32 / region.width as f32).min(SIDE as f32 / region.height as f32);
        let rw = ((region.width as f32 * scale).round() as u32).clamp(1, SIDE);
        let rh = ((region.height as f32 * scale).round() as u32).clamp(1, SIDE);
        let resized = image::imageops::resize(&rgb, rw, rh, FilterType::Triangle);
        let resized_mask = resize_mask_conservatively(&mask, rw, rh);
        let ox = (SIDE - rw) / 2;
        let oy = (SIDE - rh) / 2;
        let mut pixels = Array4::<f32>::zeros((1, 3, SIDE as usize, SIDE as usize));
        let mut masks = Array4::<f32>::zeros((1, 1, SIDE as usize, SIDE as usize));
        for y in 0..SIDE {
            for x in 0..SIDE {
                let sx = x.saturating_sub(ox).min(rw - 1);
                let sy = y.saturating_sub(oy).min(rh - 1);
                let pixel = resized.get_pixel(sx, sy);
                for c in 0..3 {
                    pixels[[0, c, y as usize, x as usize]] = pixel[c] as f32 / 255.0;
                }
                if x >= ox && x < ox + rw && y >= oy && y < oy + rh {
                    masks[[0, 0, y as usize, x as usize]] =
                        if resized_mask.get_pixel(sx, sy)[0] != 0 {
                            1.0
                        } else {
                            0.0
                        };
                }
            }
        }
        let image_tensor = ort::value::Value::from_array(pixels)?;
        let mask_tensor = ort::value::Value::from_array(masks)?;
        let output = self
            .session
            .run(ort::inputs!["image" => image_tensor, "mask" => mask_tensor])?;
        let values = output[0].try_extract_array::<f32>()?;
        anyhow::ensure!(
            values.shape() == [1, 3, SIDE as usize, SIDE as usize],
            "Unexpected LaMa output shape: {:?}",
            values.shape()
        );
        let mut repaired = ImageBuffer::<Rgb<u8>, Vec<u8>>::new(rw, rh);
        for y in 0..rh {
            for x in 0..rw {
                let mut p = [0u8; 3];
                for c in 0..3 {
                    let value = values[[0, c, (y + oy) as usize, (x + ox) as usize]]
                        * if self.model == InpaintModel::LamaManga {
                            255.0
                        } else {
                            1.0
                        };
                    p[c] = if value.is_finite() {
                        value.round().clamp(0.0, 255.0) as u8
                    } else {
                        0
                    };
                }
                repaired.put_pixel(x, y, Rgb(p));
            }
        }
        let repaired =
            image::imageops::resize(&repaired, region.width, region.height, FilterType::Triangle);
        let mut rgba = vec![0; region.width as usize * region.height as usize * 4];
        for (i, pixel) in repaired.pixels().enumerate() {
            if region.mask[i] != 0 {
                rgba[i * 4..i * 4 + 3].copy_from_slice(&pixel.0);
                rgba[i * 4 + 3] = 255;
            }
        }
        Ok(RepairPatch {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
            rgba,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_mask_preserves_each_thin_stroke() {
        let mut mask = ImageBuffer::<Luma<u8>, Vec<u8>>::new(1024, 800);
        for (x, y) in [(0, 0), (1, 1), (357, 413), (1023, 799)] {
            mask.put_pixel(x, y, Luma([255]));
        }
        let resized = resize_mask_conservatively(&mask, 512, 400);
        for (x, y) in [(0, 0), (1, 1), (357, 413), (1023, 799)] {
            assert_ne!(resized.get_pixel(x / 2, y / 2)[0], 0);
        }
        assert_eq!(resized.pixels().filter(|p| p[0] != 0).count(), 3);
    }

    #[test]
    fn gpu_failures_retry_on_cpu_but_cpu_failures_do_not_retry() {
        let calls = std::cell::Cell::new(0);
        assert_eq!(
            retry_on_cpu(Ok(3), GpuBackend::DirectMl, || {
                calls.set(calls.get() + 1);
                Ok(9)
            })
            .unwrap(),
            3
        );
        assert_eq!(calls.get(), 0);
        let value = retry_on_cpu::<u8>(
            Err(anyhow::anyhow!("DirectML MatMul")),
            GpuBackend::DirectMl,
            || {
                calls.set(calls.get() + 1);
                Ok(7)
            },
        )
        .unwrap();
        assert_eq!(value, 7);
        assert_eq!(calls.get(), 1);
        let failed = retry_on_cpu::<u8>(Err(anyhow::anyhow!("CPU error")), GpuBackend::Cpu, || {
            calls.set(calls.get() + 1);
            Ok(8)
        });
        assert!(failed.is_err());
        assert_eq!(calls.get(), 1);
        let both_fail = retry_on_cpu::<u8>(
            Err(anyhow::anyhow!("GPU error")),
            GpuBackend::DirectMl,
            || Err(anyhow::anyhow!("CPU error")),
        )
        .unwrap_err();
        let message = format!("{both_fail:#}");
        assert!(message.contains("GPU error") && message.contains("CPU error"));
    }

    fn small_region() -> RepairRegion {
        let mut region = RepairRegion {
            x: 0,
            y: 0,
            width: 80,
            height: 48,
            rgb: vec![220; 80 * 48 * 3],
            mask: vec![0; 80 * 48],
            textured: true,
        };
        for y in 15..30 {
            for x in 28..40 {
                region.mask[y * 80 + x] = 1;
                region.rgb[(y * 80 + x) * 3..(y * 80 + x) * 3 + 3].fill(0);
            }
        }
        region
    }

    fn check_real_model(path: &str, kind: InpaintModel) {
        let region = small_region();
        let mut model = LamaInpainter::new(Path::new(path), kind, GpuBackend::Cpu, 0, 2).unwrap();
        let patch = model.repair(&region).unwrap();
        assert_eq!(patch.rgba[3], 0);
        let i = (20 * 80 + 32) * 4;
        assert_eq!(patch.rgba[i + 3], 255);
        assert!(patch.rgba[i] > 80, "masked dark text was not reconstructed");
    }

    #[test]
    #[ignore = "requires target/inpaint-check/lama_fp32.onnx"]
    fn real_lama_inpaints_a_mask_and_preserves_transparency() {
        check_real_model("target/inpaint-check/lama_fp32.onnx", InpaintModel::BigLama);
    }

    #[test]
    #[ignore = "requires target/inpaint-check/lama-manga.onnx"]
    fn real_manga_lama_inpaints_a_mask_and_preserves_transparency() {
        check_real_model(
            "target/inpaint-check/lama-manga.onnx",
            InpaintModel::LamaManga,
        );
    }

    #[test]
    #[ignore = "requires the local LaMa and text-mask ONNX test models"]
    fn real_inference_failure_switches_to_cpu_and_keeps_using_it() {
        let mut model = LamaInpainter::new(
            Path::new("target/inpaint-check/lama_fp32.onnx"),
            InpaintModel::BigLama,
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        // This incompatible session deterministically produces an inference
        // error after initialization, as DirectML does in the reported case.
        model.session = crate::adapters::ocr::onnx_inference_engine::OnnxEngine::create_session(
            "target/inpaint-check/comic-text-mask.onnx",
            GpuBackend::Cpu,
            0,
            2,
        )
        .unwrap();
        model.backend = GpuBackend::DirectMl;
        let region = small_region();
        let patch = model.repair(&region).unwrap();
        assert!(model.used_cpu_fallback());
        assert_eq!(model.backend, GpuBackend::Cpu);
        assert_eq!(patch.rgba[(20 * 80 + 32) * 4 + 3], 255);
        assert!(model.repair(&region).is_ok());
        assert_eq!(model.backend, GpuBackend::Cpu);
    }

    #[test]
    #[ignore = "requires target/inpaint-check/lama_fp32.onnx and a DirectML environment"]
    fn real_directml_lama_succeeds_or_uses_cpu_fallback() {
        let mut model = LamaInpainter::new(
            Path::new("target/inpaint-check/lama_fp32.onnx"),
            InpaintModel::BigLama,
            GpuBackend::DirectMl,
            0,
            2,
        )
        .unwrap();
        let patch = model.repair(&small_region()).unwrap();
        eprintln!("CPU fallback: {}", model.used_cpu_fallback());
        assert_eq!(patch.rgba[(20 * 80 + 32) * 4 + 3], 255);
    }
}
