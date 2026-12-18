use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RealtimeStabilitySettings {
    pub stability_threshold_frames: u32, // Wait for repeated text frames before displaying the translation
    pub subtitle_persistence_ms: u64,    // Keep text on screen for N ms after source disappears
    pub context_window_size: u32,        // N previous segment translations passed as context
    pub debounce_timeout_ms: u64, // How long the screen needs to stay still before translation starts
    pub wait_for_stable_text: bool,
    pub text_stability_delay_ms: u64,
    pub text_stability_max_wait_ms: u64,
    /// None keeps each region's own interval; Some overrides every region.
    #[serde(default)]
    pub capture_interval_override_ms: Option<u64>,
    pub recheck_interval_ms: u64,
    pub frame_move_poll_ms: u64,
    pub frame_sync_guard_ms: u64,
    pub overlay_refresh_ms: u64,
    pub overlay_gpu_poll_ms: u64,
    pub max_unstable_wait_ms: u64,
    pub retry_delay_ms: u64,
    pub settings_apply_delay_ms: u64,
}

impl Default for RealtimeStabilitySettings {
    fn default() -> Self {
        Self::for_preset(PerformancePreset::Balanced).expect("balanced preset exists")
    }
}

impl RealtimeStabilitySettings {
    fn for_preset(preset: PerformancePreset) -> Option<Self> {
        let (
            capture,
            debounce,
            maximum,
            recheck,
            move_poll,
            guard,
            overlay,
            gpu_poll,
            retry,
            apply,
            text_delay,
            text_max,
            persistence,
        ) = match preset {
            PerformancePreset::Eco => (
                500, 300, 1200, 50, 100, 100, 200, 25, 10000, 300, 500, 3000, 2500,
            ),
            PerformancePreset::Balanced => (
                200, 150, 800, 25, 50, 100, 100, 10, 5000, 200, 500, 3000, 1500,
            ),
            PerformancePreset::Performance => {
                (100, 100, 600, 20, 30, 75, 66, 8, 5000, 150, 400, 2500, 1000)
            }
            PerformancePreset::Ultra => (50, 50, 400, 10, 16, 50, 33, 4, 3000, 100, 300, 2000, 750),
            PerformancePreset::Custom => return None,
        };
        Some(Self {
            stability_threshold_frames: 1,
            subtitle_persistence_ms: persistence,
            context_window_size: 2,
            debounce_timeout_ms: debounce,
            wait_for_stable_text: false,
            text_stability_delay_ms: text_delay,
            text_stability_max_wait_ms: text_max,
            capture_interval_override_ms: Some(capture),
            recheck_interval_ms: recheck,
            frame_move_poll_ms: move_poll,
            frame_sync_guard_ms: guard,
            overlay_refresh_ms: overlay,
            overlay_gpu_poll_ms: gpu_poll,
            max_unstable_wait_ms: maximum,
            retry_delay_ms: retry,
            settings_apply_delay_ms: apply,
        })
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
        if let Some(mut timings) = RealtimeStabilitySettings::for_preset(preset) {
            // These are translation preferences rather than speed settings.
            timings.wait_for_stable_text = realtime.wait_for_stable_text;
            timings.context_window_size = realtime.context_window_size;
            *realtime = timings;
        }
        match preset {
            PerformancePreset::Eco => {
                self.worker_threads = 2.min(max_t);
                self.parallel_ocr = false;
                self.enable_batching = true;
                self.max_cache_entries = 1000;
                self.vram_limit_mb = 1024;
            }
            PerformancePreset::Balanced => {
                self.worker_threads = 4.min(max_t);
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 5000;
                self.vram_limit_mb = 0;
            }
            PerformancePreset::Performance => {
                self.worker_threads = 8.min(max_t);
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 20000;
                self.vram_limit_mb = 0;
            }
            PerformancePreset::Ultra => {
                self.worker_threads = max_t;
                self.parallel_ocr = true;
                self.enable_batching = true;
                self.max_cache_entries = 50000;
                self.vram_limit_mb = 0;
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
    fn text_wait_defaults_off_for_existing_settings_and_round_trips() {
        let old: RealtimeStabilitySettings =
            serde_json::from_str(r#"{"debounce_timeout_ms":200}"#).unwrap();
        assert!(!old.wait_for_stable_text);
        assert_eq!(old.capture_interval_override_ms, None);
        assert_eq!(
            RealtimeStabilitySettings::default().capture_interval_override_ms,
            Some(200)
        );
        assert_eq!(old.recheck_interval_ms, 25);
        assert_eq!(old.retry_delay_ms, 5000);
        assert_eq!(
            (old.text_stability_delay_ms, old.text_stability_max_wait_ms),
            (500, 3000)
        );
        let new = RealtimeStabilitySettings {
            wait_for_stable_text: true,
            text_stability_delay_ms: 700,
            text_stability_max_wait_ms: 4000,
            ..old
        };
        let restored: RealtimeStabilitySettings =
            serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(restored, new);
    }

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

    #[test]
    fn presets_replace_all_timing_values_without_resetting_translation_preferences() {
        let mut perf = PerformanceSettings::default();
        let mut rt = RealtimeStabilitySettings::default();
        rt.wait_for_stable_text = true;
        rt.context_window_size = 7;
        for preset in [
            PerformancePreset::Eco,
            PerformancePreset::Balanced,
            PerformancePreset::Performance,
            PerformancePreset::Ultra,
        ] {
            let mut polluted = rt.clone();
            polluted.capture_interval_override_ms = Some(0);
            polluted.retry_delay_ms = 0;
            polluted.overlay_gpu_poll_ms = 0;
            perf.apply_preset(preset, &mut polluted, 16);
            let mut expected = RealtimeStabilitySettings::for_preset(preset).unwrap();
            expected.wait_for_stable_text = true;
            expected.context_window_size = 7;
            assert_eq!(polluted, expected);
            assert!(polluted.capture_interval_override_ms.unwrap() > 0);
            for value in [
                polluted.debounce_timeout_ms,
                polluted.max_unstable_wait_ms,
                polluted.recheck_interval_ms,
                polluted.frame_move_poll_ms,
                polluted.frame_sync_guard_ms,
                polluted.overlay_refresh_ms,
                polluted.overlay_gpu_poll_ms,
                polluted.retry_delay_ms,
                polluted.settings_apply_delay_ms,
                polluted.text_stability_delay_ms,
                polluted.text_stability_max_wait_ms,
                polluted.subtitle_persistence_ms,
            ] {
                assert!(value > 0, "{preset:?} contains a zero timing");
            }
        }
        let original = rt.clone();
        perf.apply_preset(PerformancePreset::Custom, &mut rt, 16);
        assert_eq!(rt, original);
    }

    #[test]
    fn balanced_timing_defaults_match_applying_balanced_preset() {
        let mut perf = PerformanceSettings::default();
        let mut rt = RealtimeStabilitySettings::for_preset(PerformancePreset::Ultra).unwrap();
        perf.apply_preset(PerformancePreset::Balanced, &mut rt, 16);
        assert_eq!(rt, RealtimeStabilitySettings::default());
    }
}
