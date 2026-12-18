use eframe::egui;

pub fn render_tab_debugging(
    ui: &mut egui::Ui,
    settings: &mut crate::infrastructure::settings::Settings,
    debug_infos: &[super::SlotDebugInfo],
    ui_cadence: &crate::user_interface::application::UiCadence,
    i18n: &crate::user_interface::i18n::I18n,
) {
    ui.heading(i18n.tab_debugging);
    ui.add_space(8.0);

    super::section_header(ui, i18n.dbg_telemetry);
    ui.label(
        egui::RichText::new(i18n.dbg_desc)
            .small()
            .color(egui::Color32::GRAY),
    );
    ui.add_space(6.0);

    ui.checkbox(
        &mut settings.show_yolo_debug_borders,
        i18n.show_yolo_debug_borders,
    );
    ui.add_space(10.0);

    fn duration(value: Option<std::time::Duration>) -> String {
        value.map_or_else(
            || "—".to_owned(),
            |v| format!("{:.1} ms", v.as_secs_f64() * 1000.0),
        )
    }
    fn state(value: Option<bool>, i18n: &crate::user_interface::i18n::I18n) -> &'static str {
        match value {
            Some(true) => i18n.tr("Yes", "ใช่"),
            Some(false) => i18n.tr("No", "ไม่"),
            None => i18n.tr("Unknown", "ไม่ทราบ"),
        }
    }

    super::section_header(ui, i18n.tr("Window update timing", "เวลาการอัปเดตหน้าต่าง"));
    egui::Grid::new("debug_ui_cadence")
        .num_columns(2)
        .spacing([20.0, 6.0])
        .show(ui, |ui| {
            ui.label(i18n.tr(
                "Application focused (main or settings)",
                "แอปได้รับโฟกัส (หน้าหลักหรือ Settings)",
            ));
            ui.label(state(ui_cadence.focused, i18n));
            ui.end_row();
            ui.label(i18n.tr("Main window minimized", "หน้าต่างหลักถูกย่อ"));
            ui.label(state(ui_cadence.minimized, i18n));
            ui.end_row();
            ui.label(i18n.tr("Last update gap", "ช่วงห่างอัปเดตล่าสุด"));
            ui.label(duration(ui_cadence.last_gap));
            ui.end_row();
            ui.label(i18n.tr("Longest gap since Start", "ช่วงห่างนานที่สุดตั้งแต่เริ่ม"));
            ui.label(duration(ui_cadence.max_gap));
            ui.end_row();
            ui.label(i18n.tr("Longest gap after focused", "ช่วงห่างสูงสุดหลังมีโฟกัส"));
            ui.label(duration(ui_cadence.max_focused_gap));
            ui.end_row();
            ui.label(i18n.tr("Longest gap after unfocused", "ช่วงห่างสูงสุดหลังไม่มีโฟกัส"));
            ui.label(duration(ui_cadence.max_unfocused_gap));
            ui.end_row();
            ui.label(i18n.tr("Longest gap after minimized", "ช่วงห่างสูงสุดหลังย่อหน้าต่าง"));
            ui.label(duration(ui_cadence.max_minimized_gap));
            ui.end_row();
        });
    ui.label(egui::RichText::new(i18n.tr(
        "Gaps appear when the main window updates again and are grouped by its previously observed state. Long capture intervals or idle time can also produce large gaps.",
        "ค่าช่วงห่างจะแสดงเมื่อหน้าต่างหลักอัปเดตอีกครั้ง โดยจัดกลุ่มตามสถานะที่ตรวจพบก่อนหน้า ระยะจับภาพที่ตั้งไว้นานหรือช่วงไม่มีงานก็ทำให้ค่านี้สูงได้"
    )).small().color(egui::Color32::GRAY));
    ui.add_space(10.0);

    if debug_infos.is_empty() {
        ui.label(egui::RichText::new(i18n.dbg_no_active).color(egui::Color32::DARK_GRAY));
        return;
    }

    for (idx, info) in debug_infos.iter().enumerate() {
        egui::CollapsingHeader::new(format!(
            "{} #{} [{}]",
            i18n.region,
            idx + 1,
            i18n.status(&info.status)
        ))
        .id_salt(("debug_slot", idx))
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new(format!("debug_grid_{}", idx))
                .num_columns(2)
                .spacing([20.0, 8.0])
                .show(ui, |ui| {
                    ui.label(format!("{}:", i18n.dbg_worker_state));
                    ui.horizontal(|ui| {
                        if info.busy {
                            ui.label(
                                egui::RichText::new(i18n.dbg_capturing).color(egui::Color32::GOLD),
                            );
                        } else if info.processing {
                            ui.label(
                                egui::RichText::new(i18n.dbg_waiting_ai)
                                    .color(egui::Color32::LIGHT_BLUE),
                            );
                        } else {
                            ui.label(egui::RichText::new(i18n.idle).color(egui::Color32::GREEN));
                        }
                        ui.label(format!("({})", i18n.status(&info.status)));
                    });
                    ui.end_row();

                    ui.label(format!("{}:", i18n.dbg_debounce));
                    ui.label(format!(
                        "{} {}",
                        info.identical_frames, i18n.dbg_frames_ident
                    ));
                    ui.end_row();

                    ui.label(format!("{}:", i18n.dbg_ocr_lines));
                    ui.label(format!(
                        "{} {}",
                        info.ocr_lines_count, i18n.dbg_entries_mapped
                    ));
                    ui.end_row();

                    ui.label(format!("{}:", i18n.dbg_trans_lines));
                    ui.label(format!(
                        "{} {}",
                        info.trans_lines_count, i18n.dbg_entries_mapped
                    ));
                    ui.end_row();

                    ui.label(format!("{}:", i18n.dbg_processed_ocr));
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.strong(i18n.tr("Pipeline timing", "เวลาทำงานแต่ละขั้นตอน"));
            let diagnostic = info.diagnostics.lock().snapshot();
            let timing = diagnostic.last_completed.as_ref();
            let gate = match diagnostic.last_gate {
                Some("unchanged") => i18n.tr("Frame unchanged", "ภาพไม่เปลี่ยน"),
                Some("changing") => i18n.tr("Frame changing", "ภาพกำลังเปลี่ยน"),
                Some("debounce") => i18n.tr("Waiting for stability", "รอภาพนิ่ง"),
                Some("text_stability") => i18n.tr("Waiting for text stability", "รอข้อความนิ่ง"),
                Some("cached") => i18n.tr("Frame cache hit", "ใช้แคชภาพ"),
                Some("completed") => i18n.tr("Completed", "เสร็จแล้ว"),
                Some("error") => i18n.tr("Error", "เกิดข้อผิดพลาด"),
                Some("discarded") => i18n.tr("Stale result discarded", "ทิ้งผลลัพธ์ที่หมดอายุ"),
                _ => i18n.tr("No data", "ยังไม่มีข้อมูล"),
            };
            let phase = match diagnostic.current_phase {
                Some("queued") => i18n.tr("Waiting for worker", "รอ worker"),
                Some("capture") => i18n.tr("Capturing", "กำลังจับภาพ"),
                Some("checking") => i18n.tr("Checking frame", "กำลังตรวจภาพ"),
                Some("ocr") => i18n.tr("OCR and layout", "กำลังทำ OCR และจัดข้อความ"),
                Some("preparing") => i18n.tr("Preparing translation", "กำลังเตรียมแปล"),
                Some("correction") => i18n.tr("Correcting OCR", "กำลังแก้ข้อความ OCR"),
                Some("translation") => i18n.tr("Translating and finishing", "กำลังแปลและจัดการผล"),
                Some("waiting_ui") => i18n.tr("Waiting for main UI", "รอ UI หลักรับผล"),
                Some("delivered") => i18n.tr("Delivered to main UI", "ส่งถึง UI หลักแล้ว"),
                Some("discarded") => i18n.tr("Stale result discarded", "ทิ้งผลลัพธ์ที่หมดอายุ"),
                _ => i18n.tr("No data", "ยังไม่มีข้อมูล"),
            };
            let delivery = match timing {
                Some(t) if t.ui_delivery.is_some() => duration(t.ui_delivery),
                Some(_) if diagnostic.current_phase == Some("waiting_ui") => format!("{} {}", i18n.tr("Waiting", "กำลังรอ"), duration(diagnostic.completed_age)),
                _ => "—".to_owned(),
            };
            let unstable_for = (info.unstable_since_ms != 0).then(|| std::time::Duration::from_millis(crate::core::utils::now_ms().saturating_sub(info.unstable_since_ms)));
            egui::Grid::new(format!("debug_timing_{idx}")).num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                ui.label(i18n.tr("Live worker phase", "ขั้นตอน worker ปัจจุบัน")); ui.label(format!("{} ({})", phase, duration(diagnostic.current_phase_age))); ui.end_row();
                ui.label(i18n.tr("Latest frame decision", "สถานะภาพล่าสุด")); ui.label(gate); ui.end_row();
                ui.label(i18n.tr("Discarded tasks", "จำนวนงานที่ถูกทิ้ง")); ui.label(diagnostic.discarded_count.to_string()); ui.end_row();
                ui.label(i18n.tr("Current unstable time", "เวลาที่ภาพยังไม่นิ่ง")); ui.label(duration(unstable_for)); ui.end_row();
                ui.label(i18n.tr("Latest capture", "จับภาพล่าสุด")); ui.label(duration(diagnostic.last_capture)); ui.end_row();
                ui.label(i18n.tr("Last result age", "ผลล่าสุดเมื่อ")); ui.label(duration(diagnostic.completed_age)); ui.end_row();
                ui.label(i18n.tr("Last result type", "ประเภทผลล่าสุด"));
                ui.label(match timing { Some(t) if t.discarded => i18n.tr("Discarded: settings or session changed", "ถูกทิ้ง: การตั้งค่าหรือรอบแปลเปลี่ยน"), Some(t) if t.failed => i18n.tr("Error", "เกิดข้อผิดพลาด"), Some(t) if t.cached_frame => i18n.tr("Frame cache", "แคชภาพ"), Some(_) => i18n.tr("Processed", "ประมวลผล"), None => "—" }); ui.end_row();
                ui.label(i18n.tr("Stability wait before result", "รอภาพนิ่งก่อนผลล่าสุด")); ui.label(duration(timing.and_then(|t| t.stability_wait))); ui.end_row();
                ui.label(i18n.tr("Worker queue", "รอคิวประมวลผล")); ui.label(duration(timing.and_then(|t| t.queue))); ui.end_row();
                ui.label(i18n.tr("Capture (last result)", "จับภาพของผลล่าสุด")); ui.label(duration(timing.and_then(|t| t.capture))); ui.end_row();
                ui.label(i18n.tr("OCR + layout", "OCR และจัดข้อความ")); ui.label(duration(timing.and_then(|t| t.ocr))); ui.end_row();
                ui.label(i18n.tr("OCR correction (optional)", "แก้ข้อความ OCR (ถ้าเปิดใช้)")); ui.label(duration(timing.and_then(|t| t.ocr_correction))); ui.end_row();
                ui.label(i18n.tr("Translation + finishing", "แปลและจัดการผล")); ui.label(duration(timing.and_then(|t| t.translation_and_finish))); ui.end_row();
                ui.label(i18n.tr("Worker total", "ประมวลผลรวม")); ui.label(duration(timing.and_then(|t| t.worker_total))); ui.end_row();
                ui.label(i18n.tr("Result waiting for UI", "ผลรอ UI รับ")); ui.label(delivery); ui.end_row();
                ui.label(i18n.tr("UI to overlay ready", "UI รับผลถึง overlay พร้อม")); ui.label(duration(timing.and_then(|t| t.ui_to_overlay_ready))); ui.end_row();
                ui.label(i18n.tr("UI to overlay draw", "UI ถึงรอบวาด overlay")); ui.label(duration(timing.and_then(|t| t.overlay_draw))); ui.end_row();
            });
            ui.label(egui::RichText::new(i18n.tr(
                "Times are for the last completed or failed attempt; a dash can mean the stage was skipped or cached. Overlay ready can include waiting for stable text; overlay draw ends at the UI draw pass, not final GPU presentation.",
                "เวลาเป็นของงานล่าสุดที่เสร็จหรือผิดพลาด เครื่องหมายขีดอาจหมายถึงข้ามขั้นตอนหรือใช้แคช ช่วง overlay พร้อมอาจรวมการรอข้อความนิ่ง ส่วนเวลาวาดสิ้นสุดที่รอบวาด UI ไม่ใช่ภาพที่ GPU แสดงจริง"
            )).small().color(egui::Color32::GRAY));
            ui.add_space(8.0);
            egui::Frame::default()
                .fill(ui.visuals().extreme_bg_color)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    let text_to_show = if info.ocr_text.is_empty() {
                        i18n.tr("<Empty>", "<ว่าง>")
                    } else {
                        &info.ocr_text
                    };
                    ui.label(egui::RichText::new(text_to_show).monospace().size(12.0));
                });

            ui.add_space(8.0);
        });
        ui.add_space(6.0);
    }
}
