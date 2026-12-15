use crate::infrastructure::settings::{GpuBackend, GraphicsBackend, PerformancePreset, Settings};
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

pub(crate) fn render_tab_performance(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    cache_counts: (usize, usize),
    graphics_runtime: &crate::user_interface::graphics_backend::GraphicsRuntimeInfo,
) {
    super::section_header(ui, i18n.tab_performance);
    ui.label(
        egui::RichText::new(i18n.tr(
            "Configure CPU/GPU compute, latency thresholds, and translation caching.",
            "ตั้งค่าการใช้ CPU/GPU ความหน่วง และแคชคำแปล",
        ))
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

    egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("CPU:").strong());
                let cpu_color = get_brand_color(&hw.cpu_name);
                ui.label(
                    egui::RichText::new(format!(
                        "{} ({} {})",
                        hw.cpu_name,
                        hw.cpu_threads,
                        i18n.tr("Threads", "เธรด")
                    ))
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
                        i18n.tr("Shared Memory", "หน่วยความจำร่วม").to_string()
                    };
                    let gpu_color = get_brand_color(&gpu.name);
                    ui.label(
                        egui::RichText::new(format!("{} ({})", gpu.name, vram_text))
                            .small()
                            .color(gpu_color),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n.tr(
                            "None detected (Using CPU Fallback)",
                            "ไม่พบ GPU (ใช้ CPU แทน)",
                        ))
                        .small()
                        .color(egui::Color32::GRAY),
                    );
                }
            });
        });

    ui.add_space(10.0);

    // ── 1-Click Presets Selector (Editing any setting switches to Custom) ──
    ui.label(
        egui::RichText::new(i18n.tr("Power & Latency Profile", "โปรไฟล์การใช้ทรัพยากรและความเร็ว"))
            .strong(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let mut curr_preset = settings.perf.preset;
        let presets = [
            (
                PerformancePreset::Eco,
                i18n.tr("Eco", "ประหยัด"),
                i18n.tr(
                    "Lower CPU usage & longer debounce (300ms)",
                    "ใช้ CPU น้อยลงและรอนานขึ้น (300 ms)",
                ),
            ),
            (
                PerformancePreset::Balanced,
                i18n.tr("Balanced", "สมดุล"),
                i18n.tr(
                    "Recommended defaults (DirectML, 150ms debounce)",
                    "ค่าแนะนำ (DirectML, รอ 150 ms)",
                ),
            ),
            (
                PerformancePreset::Performance,
                i18n.tr("Performance", "ประสิทธิภาพ"),
                i18n.tr(
                    "Higher thread allocation & fast response (100ms debounce)",
                    "ใช้เธรดมากขึ้นและตอบสนองเร็ว (100 ms)",
                ),
            ),
            (
                PerformancePreset::Ultra,
                i18n.tr("Ultra", "สูงสุด"),
                i18n.tr(
                    "Maximal CPU threads & lowest latency (50ms debounce)",
                    "ใช้เธรด CPU สูงสุดและหน่วงน้อยที่สุด (50 ms)",
                ),
            ),
            (
                PerformancePreset::Custom,
                i18n.tr("Custom", "กำหนดเอง"),
                i18n.tr("Customized settings", "ตั้งค่าด้วยตนเอง"),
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

    egui::Grid::new("performance_tuning_grid")
        .num_columns(2)
        .spacing([20.0, 12.0])
        .show(ui, |ui| {
            // ── Compute & Hardware ──
            ui.label(i18n.tr("Window and overlay renderer:", "กราฟิกสำหรับหน้าต่างและ overlay:"));
            ui.vertical(|ui| {
                let selected = match settings.perf.graphics_backend {
                    GraphicsBackend::Auto => i18n.tr("Auto", "อัตโนมัติ"),
                    value => crate::user_interface::graphics_backend::requested_label(value),
                };
                egui::ComboBox::from_id_salt("graphics_backend_sel")
                    .width(180.0)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut settings.perf.graphics_backend, GraphicsBackend::Auto, i18n.tr("Auto", "อัตโนมัติ"));
                        ui.selectable_value(&mut settings.perf.graphics_backend, GraphicsBackend::Vulkan, "Vulkan");
                        #[cfg(target_os = "windows")]
                        ui.selectable_value(&mut settings.perf.graphics_backend, GraphicsBackend::DirectX12, "DirectX 12");
                        ui.selectable_value(&mut settings.perf.graphics_backend, GraphicsBackend::OpenGl, "OpenGL");
                    });
                if let Some(actual) = graphics_runtime.actual {
                    let name = graphics_runtime.adapter_name.as_deref().unwrap_or("");
                    ui.small(format!("{}: {} ({name})", i18n.tr("Currently using", "กำลังใช้"), crate::user_interface::graphics_backend::backend_label(actual)));
                    if crate::user_interface::graphics_backend::needs_native_frame_glass(Some(actual)) {
                        ui.small(format!("{}: {}", crate::user_interface::graphics_backend::backend_label(actual), i18n.tr("drag inside the frame to move it, or drag a corner to resize.", "ลากภายในกรอบเพื่อย้าย หรือลากที่มุมเพื่อปรับขนาด")));
                    }
                }
                if settings.perf.graphics_backend != graphics_runtime.requested {
                    ui.colored_label(ui.visuals().warn_fg_color, i18n.tr("Restart the app to apply this renderer.", "ปิดและเปิดโปรแกรมใหม่เพื่อใช้ renderer ที่เลือก"));
                } else if graphics_runtime.used_fallback() {
                    ui.colored_label(ui.visuals().warn_fg_color, i18n.tr("The selected renderer is unavailable; a compatible fallback is in use.", "ไม่พบ renderer ที่เลือกรองรับหน้าต่าง จึงใช้ตัวที่รองรับแทน"));
                }
                ui.small(i18n.tr("Controls the interface and overlay, separately from OCR/inpainting acceleration.", "ใช้กับหน้าต่างและ overlay แยกจากตัวเร่ง OCR/Inpaint"));
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.perf_threads));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.perf.worker_threads, 1..=max_threads)
                            .text(i18n.tr("Threads", "เธรด")),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new(format!("{} {}", i18n.tr("Worker pool & ONNX intra-threads (max):", "จำนวนเธรดของงานและ ONNX สูงสุด:"), max_threads))
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.perf_gpu));
            ui.horizontal(|ui| {
                let directml_label = i18n.tr("DirectML (device 0)", "DirectML (อุปกรณ์ 0)").to_string();
                let cuda_label = i18n.tr("Nvidia CUDA (device 0)", "Nvidia CUDA (อุปกรณ์ 0)").to_string();
                let tensorrt_label = i18n.tr("Nvidia TensorRT (device 0)", "Nvidia TensorRT (อุปกรณ์ 0)").to_string();

                let sel_label = match settings.perf.gpu_backend {
                    GpuBackend::DirectMl => directml_label.clone(),
                    GpuBackend::Cpu => i18n.tr("CPU (Force CPU)", "CPU (บังคับใช้ CPU)").to_string(),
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
                            i18n.tr("CPU (Force CPU)", "CPU (บังคับใช้ CPU)"),
                        );
                        ui.selectable_value(&mut settings.perf.gpu_backend, GpuBackend::Cuda, cuda_label);
                        ui.selectable_value(&mut settings.perf.gpu_backend, GpuBackend::TensorRt, tensorrt_label);
                    });
                if settings.perf.gpu_backend != prev_backend {
                    manual_change = true;
                }
                if !has_nvidia && matches!(settings.perf.gpu_backend, GpuBackend::Cuda | GpuBackend::TensorRt) {
                    ui.label(egui::RichText::new(i18n.tr("Requires an NVIDIA GPU and compatible runtime libraries; CPU fallback may be used.", "ต้องใช้ NVIDIA GPU และไลบรารีที่รองรับ มิฉะนั้นอาจใช้ CPU แทน"))
                        .small().color(ui.visuals().warn_fg_color));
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
                    i18n.tr("CUDA only (DirectML/CPU manage memory dynamically)", "ใช้กับ CUDA เท่านั้น (DirectML/CPU จัดการหน่วยความจำเอง)")
                } else if settings.perf.vram_limit_mb == 0 {
                    i18n.tr("Unlimited (CUDA)", "ไม่จำกัด (CUDA)")
                } else {
                    i18n.tr("CUDA ONNX memory arena limit (other GPU allocations may use additional memory)", "จำกัดหน่วยความจำ ONNX ของ CUDA ส่วนอื่นอาจใช้ GPU เพิ่ม")
                };
                ui.label(egui::RichText::new(hint).small().color(egui::Color32::GRAY));
            });
            ui.end_row();

            // ── Concurrency & API ──
            ui.label(format!("{}:", i18n.perf_parallel));
            if ui
                .checkbox(&mut settings.perf.parallel_ocr, i18n.tr("Scan multi-regions concurrently", "ตรวจหลายพื้นที่พร้อมกัน"))
                .changed()
            {
                manual_change = true;
            }
            ui.end_row();

            ui.label(format!("{}:", i18n.perf_batching));
            if ui
                .checkbox(
                    &mut settings.perf.enable_batching,
                    i18n.tr("Send all OCR blocks in one API request (faster)", "ส่งข้อความ OCR หลายบล็อกในคำขอเดียว (เร็วขึ้น)"),
                )
                .changed()
            {
                manual_change = true;
            }
            ui.end_row();

            // ── Latency & Stability ──
            ui.label(i18n.tr("Trigger Delay (Debounce):", "ระยะรอก่อนเริ่มประมวลผล:"));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.realtime.debounce_timeout_ms, 0..=1000)
                            .step_by(50.0)
                            .text("ms"),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new(i18n.tr("Wait before OCR (0 = immediate; higher = fewer calls)", "รอก่อนใช้ OCR (0 = ทันที; ค่าสูงช่วยลดจำนวนครั้ง)"))
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            ui.label(i18n.tr("Frame Stability Threshold:", "จำนวนเฟรมที่ต้องคงที่:"));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.realtime.stability_threshold_frames, 1..=10)
                            .text(i18n.tr("Frames", "เฟรม")),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new(i18n.tr("Identical checks required before displaying text", "จำนวนครั้งที่ตรวจพบข้อความเดิมก่อนแสดงผล"))
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();

            ui.label(i18n.beh_stability)
                .on_hover_text(i18n.realtime_stability_desc);
            ui.vertical(|ui| {
                ui.label(i18n.subtitle_persistence);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Slider::new(&mut settings.realtime.subtitle_persistence_ms, 0..=10000)
                            .step_by(500.0)
                            .text("ms"),
                    );
                    ui.label(
                        egui::RichText::new(i18n.subtitle_persistence_hint)
                            .small()
                            .color(egui::Color32::GRAY),
                    );
                });
            });
            ui.end_row();

            // ── Cache Management ──
            ui.label(format!("{}:", i18n.perf_cache));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut settings.perf.max_cache_entries, 500..=100000)
                            .step_by(500.0)
                            .text(i18n.tr("Entries", "รายการ")),
                    )
                    .changed()
                {
                    manual_change = true;
                }
                ui.label(
                    egui::RichText::new(if i18n.is_thai { format!("ใช้งานอยู่: {} เฟรม / {} ข้อความ", cache_counts.0, cache_counts.1) } else { format!("Active: {} frames / {} texts", cache_counts.0, cache_counts.1) })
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
