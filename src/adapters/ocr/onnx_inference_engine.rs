use crate::infrastructure::settings::GpuBackend;
use anyhow::Result;
use ort::session::Session;
use std::path::Path;

/// Generic ONNX engine execution wrapper initializing sessions with hardware acceleration.
pub struct OnnxEngine;

impl OnnxEngine {
    /// Creates an ORT Session configured with the specified GPU backend and intra-op thread count.
    /// `vram_limit_mb`: maximum GPU memory in MB (0 = unlimited, CUDA only).
    pub fn create_session<P: AsRef<Path>>(
        model_path: P,
        gpu_backend: GpuBackend,
        vram_limit_mb: u32,
        intra_threads: usize,
    ) -> Result<Session> {
        // Log which GPU backend is being used for verification
        tracing::info!(
            "Creating ONNX session for {:?} with GPU backend: {:?}, intra_threads: {}, VRAM limit: {}MB",
            model_path.as_ref(),
            gpu_backend,
            intra_threads.max(1),
            if vram_limit_mb == 0 {
                "unlimited".to_string()
            } else {
                vram_limit_mb.to_string()
            },
        );

        // Use the same process-wide environment as PaddleOCR, whichever engine starts first.
        let env = oar_ocr::core::inference::initialize_ort_environment()
            .map_err(|e| anyhow::anyhow!("Failed to initialize shared ORT environment: {}", e))?;

        let providers = match gpu_backend {
            GpuBackend::Cpu => vec![],
            GpuBackend::DirectMl => vec![ort::ep::DirectML::default().build()],
            GpuBackend::TensorRt => vec![ort::ep::TensorRT::default().build()],
            GpuBackend::Cuda => {
                let mut cuda = ort::ep::CUDA::default();
                if vram_limit_mb > 0 {
                    cuda = cuda.with_memory_limit(vram_limit_mb as usize * 1024 * 1024);
                }
                vec![cuda.build()]
            }
        };
        let session = Session::builder(&env)
            .map_err(|e| anyhow::anyhow!("ORT Builder Error: {}", e))?
            .with_intra_threads(intra_threads.max(1))
            .map_err(|e| anyhow::anyhow!("ORT Thread Config Error: {}", e))?
            .with_memory_pattern(gpu_backend != GpuBackend::DirectMl)
            .map_err(|e| anyhow::anyhow!("ORT Memory Config Error: {}", e))?
            .with_execution_providers(providers)
            .map_err(|e| anyhow::anyhow!("ORT Execution Provider Error: {}", e))?
            .commit_from_file(model_path)
            .map_err(|e| anyhow::anyhow!("ORT Commit Error: {}", e))?;

        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::OnnxEngine;
    use crate::adapters::ocr::{
        builtin_paddle_ocr_adapter::BuiltinPaddleOcr, manga_ocr_onnx_adapter::OnnxMangaRecognizer,
    };
    use crate::core::ports::{FrameRgba, OcrEngine};
    use crate::infrastructure::settings::{GpuBackend, PpocrModelSuite};
    use std::sync::Arc;

    #[test]
    fn direct_onnx_and_paddle_share_the_environment() {
        // A missing model still initializes the environment, without requiring model files.
        assert!(
            OnnxEngine::create_session("target/nonexistent-test-model.onnx", GpuBackend::Cpu, 0, 1)
                .is_err()
        );
        assert!(oar_ocr::core::inference::initialize_ort_environment().is_ok());
    }

    fn run_engines(paddle_first: bool) {
        let image = image::open("tests/fixtures/ocr-bubbles-japanese.png")
            .unwrap()
            .crop_imm(100, 900, 180, 200)
            .to_rgba8();
        let frame = FrameRgba {
            width: image.width(),
            height: image.height(),
            data: Arc::new(image.into_raw()),
        };
        let paddle = BuiltinPaddleOcr::new(
            "target/release/models/ppocr".into(),
            PpocrModelSuite::CnEnMobile,
            GpuBackend::Cpu,
            0,
            2,
        );
        let manga =
            OnnxMangaRecognizer::new("target/release/models/manga-ocr", GpuBackend::Cpu, 0, 2);
        let engines: [&dyn OcrEngine; 3] = if paddle_first {
            [&paddle, &manga, &paddle]
        } else {
            [&manga, &paddle, &manga]
        };
        for engine in engines {
            engine.recognize_lines(frame.clone(), None).unwrap();
        }
    }

    #[test]
    #[ignore = "requires installed MangaOCR and PaddleOCR models"]
    fn manga_then_paddle_then_manga() {
        run_engines(false);
    }

    #[test]
    #[ignore = "requires installed MangaOCR and PaddleOCR models"]
    fn paddle_then_manga_then_paddle() {
        run_engines(true);
    }
}
