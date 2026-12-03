use crate::infrastructure::settings::{GpuBackend, PerformancePreset, Settings};
use eframe::egui;

fn get_brand_color(name: &str) -> egui::Color32 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
    {
        egui::Color32::from_rgb(118, 205, 50) // Nvidia Green
    } else if lower.contains("amd") || lower.contains("radeon") || lower.contains("ryzen") {
        egui::Color32::from_rgb(240, 80, 50) // AMD Red-Orange
    } else if lower.contains("intel")
        || lower.contains("core")
        || lower.contains("xeon")
        || lower.contains("arc")
    {
        egui::Color32::from_rgb(50, 150, 255) // Intel Blue
    } else {
        egui::Color32::from_rgb(200, 200, 200) // Generic Light Gray
    }
}

fn is_nvidia_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
}

pub fn render_tab_performance(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    cache_counts: (usize, usize),
) {
    super::section_header(ui, i18n.tab_performance);
    ui.label(
        egui::RichText::new(
            "Configure CPU/GPU compute, latency thresholds, and translation caching.",
        )
        .small()
        .color(egui::Color32::GRAY),
    );
    ui.add_space(8.0);

    // ── Detected Hardware Telemetry Box ──
    let hw = crate::infrastructure::hardware_detector::get_hardware_info();
    let has_nvidia = hw.gpus.iter().any(|g| is_nvidia_name(&g.name));
    let max_threads = hw.cpu_threads.max(1);

    // Clamp persisted settings cleanly to detected hardware bounds.
    if settings.perf.worker_threads > max_threads {
        settings.perf.worker_threads = max_threads;
    }
    if !has_nvidia
        && matches!(
            settings.perf.gpu_backend,
            GpuBackend::Cuda | GpuBackend::TensorRt
        )
    {
        settings.perf.gpu_backend = GpuBackend::DirectMl;
    }

    egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("CPU:").strong());
                let cpu_color = get_brand_color(&hw.cpu_name);
                ui.label(
                    egui::RichText::new(format!("{} ({} Threads)", hw.cpu_name, hw.cpu_threads))
                        .small()
                        .color(cpu_color),
                );
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("GPU:").strong());
                if let Some(gpu) = &hw.primary_gpu {
                    let vram_text = if gpu.vram_mb > 0 {
                        format!("{} MB VRAM", gpu.vram_mb)
                    } else {
                        "Shared Memory".to_string()
                    };
                    let gpu_color = get_brand_color(&gpu.name);
                    ui.label(
                        egui::RichText::new(format!("{} ({})", gpu.name, vram_text))
                            .small()
                            .color(gpu_color),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("None detected (Using CPU Fallback)")
                            .small()
                            .color(egui::Color32::GRAY),
                    );
                }
            });
        });

    ui.add_space(10.0);

    // ── 1-Click Presets Selector (Editing any setting switches to Custom) ──
    ui.label(egui::RichText::new("Power & Latency Profile").strong());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let mut curr_preset = settings.perf.preset;
        let presets = [
            (
                PerformancePreset::Eco,
                "Eco",
                "Lower CPU usage & longer debounce (300ms)",
            ),
            (
                PerformancePreset::Balanced,
                "Balanced",
                "Recommended defaults (DirectML, 150ms debounce)",
            ),
            (
                PerformancePreset::Performance,
                "Performance",
                "Higher thread allocation & fast response (100ms debounce)",
            ),
            (
                PerformancePreset::Ultra,
                "Ultra",
                "Maximal CPU threads & lowest latency (50ms debounce)",
            ),
            (
                PerformancePreset::Custom,
                "Custom",
                "Customized settings",
            ),
        ];

        for (p, label, tooltip) in presets {
            if ui
                .selectable_value(&mut curr_preset, p, label)
                .on_hover_text(tooltip)
                .clicked()
            {
                if p == PerformancePreset::Custom {
                    settings.perf.preset = PerformancePreset::Custom;
                } else {
                    settings
                        .perf
                        .apply_preset(p, &mut settings.realtime, max_threads);
                }
            }
        }
    });

    ui.add_space(14.0);
    ui.separator();
    ui.add_space(8.0);

    let mut manual_change = false;
    let gpu_name = hw.primary_gpu.as_ref().map(|g| g.name.as_str());

    egui::Grid::new("performance_tuning_grid")
        .num_columns(2)
        .spacing([20.0, 12.0])
        .show(ui, |ui| {
            // ── Compute & Hardware ──
            ui.label(format!("{}:", i18n.perf_threads));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.perf.worker_threads, 1..=max_threads)
                            .text("Threads"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new(format!("Worker pool & ONNX intra-threads (max {})", max_threads))
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.perf_gpu));
            ui.horizontal(|ui| {
                let directml_label = match gpu_name {
                    Some(name) => format!("DirectML [{}]", name),
                    None => "DirectML (Windows)".to_string(),
                };
                let cuda_label = match gpu_name {
                    Some(name) => format!("Nvidia CUDA [{}]", name),
                    None => "Nvidia CUDA".to_string(),
                };
                let tensorrt_label = match gpu_name {
                    Some(name) => format!("Nvidia TensorRT [{}]", name),
                    None => "Nvidia TensorRT".to_string(),
                };

                let sel_label = match settings.perf.gpu_backend {
                    GpuBackend::DirectMl => directml_label.clone(),
                    GpuBackend::Cpu => "CPU (Force CPU)".to_string(),
                    GpuBackend::Cuda => cuda_label.clone(),
                    GpuBackend::TensorRt => tensorrt_label.clone(),
                };

                let prev_backend = settings.perf.gpu_backend;
                egui::ComboBox::from_id_salt("gpu_backend_sel")
                    .width(280.0)
                    .selected_text(sel_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut settings.perf.gpu_backend,
                            GpuBackend::DirectMl,
                            directml_label,
                        );
                        ui.selectable_value(
                            &mut settings.perf.gpu_backend,
                            GpuBackend::Cpu,
                            "CPU (Force CPU)",
                        );
                        if has_nvidia {
                            ui.selectable_value(
                                &mut settings.perf.gpu_backend,
                                GpuBackend::Cuda,
                                cuda_label,
                            );
                            ui.selectable_value(
                                &mut settings.perf.gpu_backend,
                                GpuBackend::TensorRt,
                                tensorrt_label,
                            );
                        }
                    });
                if settings.perf.gpu_backend != prev_backend {
                    manual_change = true;
                }
            });
            ui.end_row();

            let is_cuda = settings.perf.gpu_backend == GpuBackend::Cuda;
            ui.label(format!("{}:", i18n.perf_vram));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        is_cuda,
                        egui::Slider::new(&mut settings.perf.vram_limit_mb, 0..=24576)
                            .step_by(512.0)
                            .text("MB"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                let hint = if !is_cuda {
                    "CUDA only (DirectML/CPU manage memory dynamically)"
                } else if settings.perf.vram_limit_mb == 0 {
                    "Unlimited (CUDA)"
                } else {
                    "Hard cap applied to CUDA ONNX sessions"
                };
                ui.label(egui::RichText::new(hint).small().color(egui::Color32::GRAY));
            });
            ui.end_row();

            // ── Concurrency & API ──
            ui.label(format!("{}:", i18n.perf_parallel));
            if ui
                .checkbox(&mut settings.perf.parallel_ocr, "Scan multi-regions concurrently")
                .changed()
            {
                manual_change = true;
            }
            ui.end_row();

            ui.label(format!("{}:", i18n.perf_batching));
            if ui
                .checkbox(
                    &mut settings.perf.enable_batching,
                    "Send all OCR blocks in one API request (faster)",
                )
                .changed()
            {
                manual_change = true;
            }
            ui.end_row();

            // ── Latency & Stability ──
            ui.label("Trigger Delay (Debounce):");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.realtime.debounce_timeout_ms, 50..=1000)
                            .step_by(50.0)
                            .text("ms"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new("Wait before OCR/Translation (lower = faster, higher = fewer calls)")
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            ui.label("Frame Stability Threshold:");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.realtime.stability_threshold_frames, 1..=10)
                            .text("Frames"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new("Identical checks required before displaying text")
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            // ── Cache Management ──
            ui.label(format!("{}:", i18n.perf_cache));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.perf.max_cache_entries, 500..=100000)
                            .step_by(500.0)
                            .text("Entries"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                if ui.button(i18n.perf_clear_cache).clicked() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("clear_cache_requested"), true));
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
                ui.label(
                    egui::RichText::new(format!(
                        "Active: {} frames / {} texts",
                        cache_counts.0, cache_counts.1
                    ))
                    .small()
                    .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();
        });

    if manual_change {
        settings.perf.preset = PerformancePreset::Custom;
    }
}
