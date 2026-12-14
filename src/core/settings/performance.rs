use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RealtimeStabilitySettings {
    pub stability_threshold_frames: u32, // Wait N identical text frames before translating (typewriter debounce)
    pub subtitle_persistence_ms: u64,    // Keep text on screen for N ms after source disappears
    pub context_window_size: u32,        // N previous segment translations passed as context
    pub debounce_timeout_ms: u64, // How long the screen needs to stay still before translation starts
}

impl Default for RealtimeStabilitySettings {
    fn default() -> Self {
        Self {
            stability_threshold_frames: 1, // Default 1 (translates immediately on first full-text grab, or 2 for games)
            subtitle_persistence_ms: 2500, // Hold subtitles for 2.5 seconds
            context_window_size: 2,        // 2 prior segments
            debounce_timeout_ms: 150,      // Default 150ms
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerformancePreset {
    Eco,
    Balanced,
    Performance,
    Ultra,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuBackend {
    Cpu,
    Cuda,
    #[default]
    DirectMl,
    TensorRt,
}

/// Graphics API used to render application windows and overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GraphicsBackend {
    Vulkan,
    DirectX12,
    OpenGl,
    #[default]
    #[serde(other)]
    Auto,
}

fn deserialize_gpu_backend<'de, D>(deserializer: D) -> Result<GpuBackend, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(deserializer)?;
    Ok(match raw.as_str() {
        "Cpu" => GpuBackend::Cpu,
        "Cuda" => GpuBackend::Cuda,
        "DirectMl" => GpuBackend::DirectMl,
        "TensorRt" => GpuBackend::TensorRt,
        // Legacy "Auto" or unrecognized values cleanly migrate to DirectMl.
        _ => GpuBackend::DirectMl,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    pub preset: PerformancePreset,
    pub worker_threads: usize,
    #[serde(deserialize_with = "deserialize_gpu_backend")]
    pub gpu_backend: GpuBackend,
    pub graphics_backend: GraphicsBackend,
    pub parallel_ocr: bool,
    pub enable_batching: bool,
    pub max_cache_entries: usize,
    pub vram_limit_mb: u32, // 0 = unlimited (CUDA only)
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            preset: PerformancePreset::Balanced,
            worker_threads: 4,
            gpu_backend: GpuBackend::DirectMl,
            graphics_backend: GraphicsBackend::Auto,
            parallel_ocr: true,
            enable_batching: true,
            max_cache_entries: 5000,
            vram_limit_mb: 0,
        }
    }
}

impl PerformanceSettings {
    pub fn apply_preset(
        &mut self,
        preset: PerformancePreset,
        realtime: &mut RealtimeStabilitySettings,
        max_threads: usize,
    ) {
        self.preset = preset;
        let max_t = max_threads.max(1);
        match preset {
            PerformancePreset::Eco => {
                self.worker_threads = 2.min(max_t);
                self.parallel_ocr = false;
                self.enable_batching = true;
                self.max_cache_entries = 1000;
                self.vram_limit_mb = 1024;
                realtime.debounce_timeout_ms = 300;
            }
            PerformancePreset::Balanced => {
                self.worker_threads = 4.min(max_t);
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 5000;
                self.vram_limit_mb = 0;
                realtime.debounce_timeout_ms = 150;
            }
            PerformancePreset::Performance => {
                self.worker_threads = 8.min(max_t);
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 20000;
                self.vram_limit_mb = 0;
                realtime.debounce_timeout_ms = 100;
            }
            PerformancePreset::Ultra => {
                self.worker_threads = max_t;
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 50000;
                self.vram_limit_mb = 0;
                realtime.debounce_timeout_ms = 50;
            }
            PerformancePreset::Custom => {
                // Keep values as-is to allow manual user fine-tuning
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_auto_gpu_backend_deserializes_to_directml() {
        let json = r#"{"gpu_backend":"Auto","worker_threads":4}"#;
        let parsed: PerformanceSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.gpu_backend, GpuBackend::DirectMl);
        assert_eq!(parsed.graphics_backend, GraphicsBackend::Auto);
    }

    #[test]
    fn graphics_backend_survives_serialization_and_presets() {
        let mut perf = PerformanceSettings::default();
        perf.graphics_backend = GraphicsBackend::DirectX12;
        perf.apply_preset(
            PerformancePreset::Eco,
            &mut RealtimeStabilitySettings::default(),
            8,
        );
        let restored: PerformanceSettings =
            serde_json::from_str(&serde_json::to_string(&perf).unwrap()).unwrap();
        assert_eq!(restored.graphics_backend, GraphicsBackend::DirectX12);
        let future: PerformanceSettings =
            serde_json::from_str(r#"{"graphics_backend":"FutureApi","worker_threads":3}"#).unwrap();
        assert_eq!(future.graphics_backend, GraphicsBackend::Auto);
        assert_eq!(future.worker_threads, 3);
    }

    #[test]
    fn legacy_memory_cleanup_field_ignored() {
        let json = r#"{"memory_cleanup_interval_secs":300,"max_cache_entries":2500}"#;
        let parsed: PerformanceSettings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.max_cache_entries, 2500);
    }

    #[test]
    fn presets_differentiate_latency_and_threads() {
        let mut perf = PerformanceSettings::default();
        let mut rt = RealtimeStabilitySettings::default();

        perf.apply_preset(PerformancePreset::Eco, &mut rt, 16);
        assert_eq!(perf.worker_threads, 2);
        assert!(!perf.parallel_ocr);
        assert_eq!(rt.debounce_timeout_ms, 300);

        perf.apply_preset(PerformancePreset::Ultra, &mut rt, 12);
        assert_eq!(perf.worker_threads, 12);
        assert!(perf.parallel_ocr);
        assert_eq!(rt.debounce_timeout_ms, 50);
    }
}
