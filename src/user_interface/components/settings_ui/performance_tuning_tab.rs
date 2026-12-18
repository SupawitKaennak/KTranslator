use crate::infrastructure::settings::{GpuBackend, GraphicsBackend, PerformancePreset, Settings};
use eframe::egui;

fn is_nvidia_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::UiLanguage;
    use crate::user_interface::graphics_backend::GraphicsRuntimeInfo;

    #[test]
    fn performance_groups_fit_the_settings_panel_in_both_languages() {
        for (lang, preset) in [
            (UiLanguage::English, PerformancePreset::Eco),
            (UiLanguage::English, PerformancePreset::Balanced),
            (UiLanguage::English, PerformancePreset::Performance),
            (UiLanguage::English, PerformancePreset::Ultra),
            (UiLanguage::Thai, PerformancePreset::Eco),
            (UiLanguage::Thai, PerformancePreset::Balanced),
            (UiLanguage::Thai, PerformancePreset::Performance),
            (UiLanguage::Thai, PerformancePreset::Ultra),
        ] {
            let ctx = egui::Context::default();
            crate::user_interface::font_loader_setup::setup_fonts(&ctx);
            let mut settings = Settings::default();
            settings
                .perf
                .apply_preset(preset, &mut settings.realtime, 1);
            let expected_realtime = settings.realtime.clone();
            let graphics = GraphicsRuntimeInfo {
                requested: GraphicsBackend::Auto,
                actual: None,
                adapter_name: None,
            };
            let mut content_width = 0.0_f32;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(680.0, 800.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            render_tab_performance(
                                ui,
                                &mut settings,
                                crate::user_interface::i18n::get_i18n(lang),
                                (0, 0),
                                &graphics,
                            );
                            content_width = ui.min_rect().width();
                        });
                    });
                });
            }
            assert!(
                content_width <= 680.0,
                "{lang:?} settings content is {content_width}px wide"
            );
            assert_eq!(settings.realtime, expected_realtime);
            assert_eq!(settings.perf.preset, preset);
        }
    }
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
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("CPU:").strong());
                let cpu_color = ui.visuals().text_color();
                ui.label(
                    egui::RichText::new(format!(
                        "{} ({} {})",
                        hw.cpu_name,
                        hw.cpu_threads,
                        i18n.tr("Threads", "เธรด")
                    ))
                    .color(cpu_color),
                );
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("GPU:").strong());
                if let Some(gpu) = &hw.primary_gpu {
                    let vram_text = if gpu.vram_mb > 0 {
                        format!("{} MB VRAM", gpu.vram_mb)
                    } else {
                        i18n.tr("Shared Memory", "หน่วยความจำร่วม").to_string()
                    };
                    let gpu_color = ui.visuals().text_color();
                    ui.label(
                        egui::RichText::new(format!("{} ({})", gpu.name, vram_text))
                            .color(gpu_color),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n.tr(
                            "None detected (Using CPU Fallback)",
                            "ไม่พบ GPU (ใช้ CPU แทน)",
                        ))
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
    ui.horizontal_wrapped(|ui| {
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
    let initial_perf = settings.perf.clone();
    let initial_realtime = settings.realtime.clone();

    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new(i18n.tr("Graphics & processing", "กราฟิกและการประมวลผล")).strong());
        ui.add_space(4.0);
        egui::Grid::new("performance_compute")
            .num_columns(2)
            .spacing([14.0, 8.0])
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
                        ui.label(format!("{}: {} ({name})", i18n.tr("Currently using", "กำลังใช้"), crate::user_interface::graphics_backend::backend_label(actual)));
                        if crate::user_interface::graphics_backend::needs_native_frame_glass(Some(actual)) {
                            ui.label(format!("{}: {}", crate::user_interface::graphics_backend::backend_label(actual), i18n.tr("drag inside the frame to move it, or drag a corner to resize.", "ลากภายในกรอบเพื่อย้าย หรือลากที่มุมเพื่อปรับขนาด")));
                        }
                    }
                    if settings.perf.graphics_backend != graphics_runtime.requested {
                        ui.colored_label(ui.visuals().warn_fg_color, i18n.tr("Restart the app to apply this renderer.", "ปิดและเปิดโปรแกรมใหม่เพื่อใช้ renderer ที่เลือก"));
                    } else if graphics_runtime.used_fallback() {
                        ui.colored_label(ui.visuals().warn_fg_color, i18n.tr("The selected renderer is unavailable; a compatible fallback is in use.", "ไม่พบ renderer ที่เลือกรองรับหน้าต่าง จึงใช้ตัวที่รองรับแทน"));
                    }
                    ui.label(i18n.tr("Controls the interface and overlay, separately from OCR/inpainting acceleration.", "ใช้กับหน้าต่างและ overlay แยกจากตัวเร่ง OCR/Inpaint"));
                });
                ui.end_row();

                ui.label(format!("{}:", i18n.perf_threads));
                ui.horizontal_wrapped(|ui| {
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
                            .color(egui::Color32::GRAY),
                    );
                });
                ui.end_row();

                ui.label(format!("{}:", i18n.perf_gpu));
                ui.horizontal_wrapped(|ui| {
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
                            .color(ui.visuals().warn_fg_color));
                    }
                });
                ui.end_row();

                let is_cuda = settings.perf.gpu_backend == GpuBackend::Cuda;
                ui.label(format!("{}:", i18n.perf_vram));
                ui.horizontal_wrapped(|ui| {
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
                    ui.label(egui::RichText::new(hint).color(egui::Color32::GRAY));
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

            });
    });
    ui.add_space(8.0);

    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new(i18n.tr("Capture & OCR", "จับภาพและ OCR")).strong());
        ui.add_space(4.0);
        egui::Grid::new("performance_capture")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                // ── Latency & Stability ──
                ui.label(i18n.tr("Capture interval:", "ช่วงเวลาจับภาพ:"));
                ui.vertical(|ui| {
                    let mut global = settings.realtime.capture_interval_override_ms.is_some();
                    if ui
                        .checkbox(
                            &mut global,
                            i18n.tr("Use one interval for all regions", "ใช้ช่วงเวลาเดียวกันทุกพื้นที่"),
                        )
                        .changed()
                    {
                        settings.realtime.capture_interval_override_ms =
                            if global { Some(0) } else { None };
                    }
                    if let Some(value) = settings.realtime.capture_interval_override_ms.as_mut() {
                        ui.add(
                            egui::DragValue::new(value)
                                .range(0..=60000)
                                .speed(1.0)
                                .suffix(" ms"),
                        );
                    } else {
                        ui.label(i18n.tr(
                            "Uses each region's Capture Rate on the main window.",
                            "ใช้ Capture Rate ของแต่ละพื้นที่ในหน้าหลัก",
                        ));
                    }
                });
                ui.end_row();

                ui.label(i18n.tr("Trigger Delay (Debounce):", "ระยะรอก่อนเริ่มประมวลผล:"));
                ui.horizontal_wrapped(|ui| {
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
                        egui::RichText::new(i18n.tr(
                            "Wait before OCR (0 = immediate; higher = fewer calls)",
                            "รอก่อนใช้ OCR (0 = ทันที; ค่าสูงช่วยลดจำนวนครั้ง)",
                        ))
                        .color(egui::Color32::GRAY),
                    );
                });
                ui.end_row();

                ui.label(i18n.tr("Maximum image stability wait:", "รอภาพนิ่งสูงสุด:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.max_unstable_wait_ms)
                            .range(0..=60000)
                            .speed(10.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "0 = no maximum; applies only when Trigger Delay is enabled.",
                        "0 = ไม่จำกัดเวลา; ใช้เมื่อเปิดระยะรอภาพนิ่ง",
                    ));
                });
                ui.end_row();

                ui.label(i18n.tr("Stability recheck interval:", "ช่วงตรวจความนิ่งซ้ำ:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.recheck_interval_ms)
                            .range(0..=10000)
                            .speed(1.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "Checks image, text and display stability; 0 = immediately.",
                        "ตรวจภาพ ข้อความ และการแสดงผลซ้ำ; 0 = ทันที",
                    ));
                });
                ui.end_row();

                ui.label(i18n.tr("Wait for complete text:", "รอข้อความนิ่งก่อนแปล:"));
                ui.vertical(|ui| {
                    ui.checkbox(
                        &mut settings.realtime.wait_for_stable_text,
                        i18n.tr(
                            "Wait for OCR text to stop changing",
                            "รอข้อความ OCR หยุดเปลี่ยนก่อนส่งแปล",
                        ),
                    );
                    ui.add_enabled_ui(settings.realtime.wait_for_stable_text, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(i18n.tr("Text stability delay", "ระยะเวลาที่ข้อความต้องนิ่ง"));
                            ui.add(
                                egui::Slider::new(
                                    &mut settings.realtime.text_stability_delay_ms,
                                    0..=3000,
                                )
                                .step_by(100.0)
                                .suffix(" ms"),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(i18n.tr("Maximum wait", "รอสูงสุด"));
                            ui.add(
                                egui::Slider::new(
                                    &mut settings.realtime.text_stability_max_wait_ms,
                                    0..=10000,
                                )
                                .step_by(250.0)
                                .suffix(" ms"),
                            );
                        });
                        ui.label(i18n.tr(
                            "Maximum wait 0 = no limit. Repeated OCR uses more resources.",
                            "รอสูงสุด 0 = ไม่จำกัดเวลา การอ่าน OCR ซ้ำใช้ทรัพยากรเพิ่ม",
                        ));
                    });
                });
                ui.end_row();

                ui.label(i18n.tr("Frame Stability Threshold:", "จำนวนเฟรมที่ต้องคงที่:"));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut settings.realtime.stability_threshold_frames,
                                1..=10,
                            )
                            .text(i18n.tr("Frames", "เฟรม")),
                        )
                        .changed()
                    {
                        manual_change = true;
                    }
                    ui.label(
                        egui::RichText::new(i18n.tr(
                            "Identical checks required before displaying text",
                            "จำนวนครั้งที่ตรวจพบข้อความเดิมก่อนแสดงผล",
                        ))
                        .color(egui::Color32::GRAY),
                    );
                });
                ui.end_row();
            });
    });
    ui.add_space(8.0);

    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new(i18n.tr("Frame & overlay", "กรอบและ Overlay")).strong());
        ui.add_space(4.0);
        egui::Grid::new("performance_display")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(i18n.tr("Frame movement polling:", "ช่วงตรวจตำแหน่งกรอบ:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.frame_move_poll_ms)
                            .range(0..=10000)
                            .speed(1.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "0 = update continuously while the frame is open.",
                        "0 = อัปเดตต่อเนื่องเมื่อเปิดกรอบ",
                    ));
                });
                ui.end_row();

                ui.label(i18n.tr("Frame position sync guard:", "ระยะรอซิงก์ตำแหน่งกรอบ:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.frame_sync_guard_ms)
                            .range(0..=10000)
                            .speed(1.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "Increase if a moved frame jumps back.",
                        "เพิ่มค่านี้ถ้ากรอบที่ย้ายแล้วเด้งกลับ",
                    ));
                });
                ui.end_row();

                ui.label(i18n.tr("Overlay refresh interval:", "ช่วงอัปเดต Overlay:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.overlay_refresh_ms)
                            .range(0..=10000)
                            .speed(1.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "0 = refresh continuously when text is visible.",
                        "0 = อัปเดตต่อเนื่องขณะมีคำแปล",
                    ));
                });
                ui.end_row();

                ui.label(i18n.tr("Overlay GPU polling:", "ช่วงตรวจผล GPU ของ Overlay:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut settings.realtime.overlay_gpu_poll_ms)
                            .range(0..=10000)
                            .speed(1.0)
                            .suffix(" ms"),
                    );
                    ui.label(i18n.tr(
                        "0 = poll continuously while a GPU readback is pending.",
                        "0 = ตรวจต่อเนื่องขณะรอผลจาก GPU",
                    ));
                });
                ui.end_row();

                ui.label(i18n.beh_stability)
                    .on_hover_text(i18n.realtime_stability_desc);
                ui.vertical(|ui| {
                    ui.label(i18n.subtitle_persistence);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Slider::new(
                                &mut settings.realtime.subtitle_persistence_ms,
                                0..=10000,
                            )
                            .step_by(250.0)
                            .text("ms"),
                        );
                        ui.label(
                            egui::RichText::new(i18n.subtitle_persistence_hint)
                                .color(egui::Color32::GRAY),
                        );
                    });
                });
                ui.end_row();
            });
    });
    ui.add_space(8.0);

    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new(i18n.tr("Retries, settings & cache", "การลองใหม่ การตั้งค่า และแคช")).strong());
        ui.add_space(4.0);
        egui::Grid::new("performance_advanced")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(i18n.tr("Retry delay after an error:", "ระยะรอก่อนลองใหม่เมื่อผิดพลาด:"));
                ui.vertical(|ui| {
                    ui.add(egui::DragValue::new(&mut settings.realtime.retry_delay_ms).range(0..=120000).speed(10.0).suffix(" ms"));
                    ui.label(i18n.tr("0 retries immediately, including rate limits; this can send many requests. Billing errors remain paused.", "0 = ลองใหม่ทันที รวมถึงเมื่อถูกจำกัดการใช้งาน ซึ่งอาจส่งคำขอจำนวนมาก; ข้อผิดพลาดด้านยอดเงินยังหยุดรอ"));
                });
                ui.end_row();

                ui.label(i18n.tr("Apply settings delay:", "ระยะรอก่อนใช้การตั้งค่า:"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::DragValue::new(&mut settings.realtime.settings_apply_delay_ms).range(0..=10000).speed(1.0).suffix(" ms"));
                    ui.label(i18n.tr("0 = reprocess immediately after a change.", "0 = ประมวลผลใหม่ทันทีหลังเปลี่ยนค่า"));
                });
                ui.end_row();

                // ── Cache Management ──
                ui.label(format!("{}:", i18n.perf_cache));
                ui.horizontal_wrapped(|ui| {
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
                        .color(egui::Color32::GRAY),
                    );
                });
                ui.end_row();
            });
    });
    ui.add_space(8.0);

    if manual_change || settings.perf != initial_perf || settings.realtime != initial_realtime {
        settings.perf.preset = PerformancePreset::Custom;
    }
}
