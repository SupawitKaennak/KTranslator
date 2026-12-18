use crate::infrastructure::settings::{InpaintMode, Settings};
use eframe::egui;

pub(super) fn render_tab_overlay(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    download_progress: &crate::core::types::DownloadProgress,
    download_trigger_tx: &std::sync::mpsc::Sender<
        crate::user_interface::application_services::ModelDownloadRequest,
    >,
    app_model: &std::sync::Arc<parking_lot::Mutex<crate::core::region_slot_state::AppModel>>,
    inpaint_slots: &[super::InpaintSlotHandles],
) {
    let thai = i18n.is_thai;
    ui.heading(i18n.tab_overlay);
    ui.add_space(8.0);

    super::section_header(ui, i18n.overlay_customization);
    ui.add_space(4.0);

    // ── Inpaint Mode ──────────────────────────────────────────────────────
    ui.label(i18n.tr("Overlay Mode:", "โหมด Overlay:"));
    egui::ScrollArea::horizontal()
        .id_salt("overlay_mode_scroll")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut settings.inpaint_mode,
                    InpaintMode::Manual,
                    i18n.tr("Manual Color", "กำหนดสีเอง"),
                )
                .on_hover_text(i18n.tr(
                    "Use the color pickers below to set overlay colors manually.",
                    "เลือกสีพื้นและตัวอักษรด้วยตนเองด้านล่าง",
                ));
                ui.radio_value(
                    &mut settings.inpaint_mode,
                    InpaintMode::AutoSample,
                    i18n.tr("Auto Inpaint (Manga)", "Inpaint อัตโนมัติ (มังงะ)"),
                )
                .on_hover_text(i18n.tr(
                    "Samples surrounding pixels to match the background color of each text box.\n\
                     Best for manga with white or solid-color backgrounds.\n\
                     Text color is chosen automatically for maximum readability.",
                    "สุ่มสีบริเวณรอบข้อความให้ใกล้เคียงพื้นหลัง เหมาะกับมังงะที่มีพื้นสีเรียบ และเลือกสีตัวอักษรอัตโนมัติเพื่อให้อ่านง่าย",
                ));
                ui.radio_value(
                    &mut settings.inpaint_mode,
                    InpaintMode::Blur,
                    i18n.tr("Blur Background", "เบลอพื้นหลัง"),
                )
                .on_hover_text(i18n.tr(
                    "Blur the captured image behind translations without an AI model. Original text may remain faintly visible.",
                    "เบลอภาพที่จับได้บริเวณคำแปลโดยไม่ใช้โมเดล AI ข้อความต้นฉบับอาจยังเห็นเป็นเงาจาง ๆ",
                ));
                ui.radio_value(
                    &mut settings.inpaint_mode,
                    InpaintMode::Adaptive,
                    i18n.tr(
                        "Adaptive Inpaint (Hayai + Classic)",
                        "Inpaint แบบปรับอัตโนมัติ (Hayai + Classic)",
                    ),
                )
                .on_hover_text(i18n.tr(
                    "Uses a color-based text mask and Hayai Inpaint Nano.",
                    "ใช้สีสร้าง mask ข้อความและซ่อมด้วย Hayai Inpaint Nano",
                ));
            });
        });
    if settings.inpaint_mode == InpaintMode::Blur && capture_may_include_overlay(settings) {
        ui.colored_label(
            egui::Color32::from_rgb(235, 150, 0),
            i18n.tr(
                "Screen capture may include the overlay and blur it repeatedly. Adjust Screenshot Mode in General.",
                "การจับภาพอาจติด overlay และทำให้ภาพเบลอซ้ำ ปรับโหมดแคปจอได้ที่หน้า General",
            ),
        );
    }
    if settings.inpaint_mode == InpaintMode::Adaptive {
        ui.weak(tr(
            thai,
            "ใช้สีสร้าง mask และซ่อมด้วย Hayai โดยแสดงผลซ่อมแบบเร็วระหว่างรอ",
            "Uses a color-based mask and Hayai, with a fast preview while waiting.",
        ));
        if capture_may_include_overlay(settings) {
            ui.colored_label(egui::Color32::from_rgb(235, 150, 0), tr(thai, "การจับภาพอาจติด overlay และเริ่ม Inpaint ซ้ำ ปรับโหมดแคปจอได้ที่หน้า General", "Screen capture can include the overlay and restart inpainting. Adjust Screenshot Mode in General."));
        }
        if crate::infrastructure::asset_download_manager::check_inpaint_model_exists() {
            ui.label(i18n.tr(
                "✅ Hayai Inpaint Nano installed",
                "✅ ติดตั้ง Hayai Inpaint Nano แล้ว",
            ));
        } else {
            ui.horizontal(|ui| {
                ui.label(tr(
                    thai,
                    "ยังไม่ได้ติดตั้ง Hayai (พื้นเรียบยังซ่อมแบบเร็วได้)",
                    "Hayai is not installed (fast solid-background repair remains available).",
                ));
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new(
                            i18n.tr("Download Hayai (~9 MiB)", "ดาวน์โหลด Hayai (~9 MiB)"),
                        ),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx.send(
                        crate::user_interface::application_services::ModelDownloadRequest::Inpaint,
                    );
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            });
        }
        if download_progress.is_downloading
            && download_progress.kind == Some(crate::core::types::DownloadKind::Inpaint)
        {
            ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
        }
        if let Some(error) = &download_progress.error
            && download_progress.kind == Some(crate::core::types::DownloadKind::Inpaint)
        {
            ui.colored_label(
                egui::Color32::RED,
                format!(
                    "{}: {}",
                    i18n.tr("Model download", "ดาวน์โหลดโมเดล"),
                    i18n.error(error)
                ),
            );
        }
        ui.add_space(6.0);
        ui.strong(tr(
            thai,
            "สถานะ Inpaint (อัปเดตอัตโนมัติ)",
            "Inpaint status (updates automatically)",
        ));
        ui.weak(tr(
            thai,
            "บรรทัดที่ซ่อมสำเร็จจะแสดงทันที ส่วนบรรทัดที่ยังไม่พร้อมใช้สีพื้นสำรอง",
            "Repaired lines are shown as they become available; other lines use a fallback color.",
        ));
        let slots = app_model.lock().slots.clone();
        let mut active = false;
        for (index, slot) in slots.iter().enumerate() {
            if !slot.overlay_mode || slot.rect.is_none() {
                continue;
            }
            active = true;
            let Some(handles) = inpaint_slots.get(index) else {
                continue;
            };
            let prefix = format!("{} {}: ", tr(thai, "พื้นที่", "Region"), index + 1);
            if handles.state.lock().transparency_unavailable {
                ui.colored_label(egui::Color32::from_rgb(235, 150, 0), format!("{prefix}{}", tr(thai, "overlay แบบโปร่งใสไม่พร้อมใช้งาน จึงแสดงพื้นสีสำรอง", "Per-pixel overlay transparency is unavailable; using a solid background.")));
                continue;
            }
            if slot.last_translation.trim().is_empty() || slot.last_ocr_lines.is_empty() {
                ui.label(format!(
                    "{prefix}{}",
                    tr(
                        thai,
                        "รอคำแปลและตำแหน่งข้อความ",
                        "Waiting for translated text with positions."
                    )
                ));
                continue;
            }
            let frame = handles.frame.lock().clone();
            if frame.as_ref().is_none_or(|f| {
                !crate::user_interface::adaptive_inpaint::frame_matches_translation(
                    f,
                    slot.displayed_frame_hash,
                )
            }) {
                ui.label(format!(
                    "{prefix}{}",
                    tr(
                        thai,
                        "รอภาพที่จับให้ตรงกับคำแปลที่แสดง",
                        "Waiting for the captured image to match the displayed translation."
                    )
                ));
                continue;
            }
            let (progress, repaired) = handles.state.lock().progress();
            ui.label(format!(
                "{prefix}{}",
                format_inpaint_progress(&progress, repaired, thai)
            ));
            if let Some(error) = &progress.error_message {
                ui.colored_label(egui::Color32::from_rgb(230, 90, 90), i18n.error(error));
            }
        }
        if !active {
            ui.weak(tr(
                thai,
                "เปิด overlay และเริ่มแปลเพื่อดูสถานะ",
                "Enable an overlay region and start translation to see its status.",
            ));
        } else if ui
            .button(tr(thai, "ลอง Inpaint อีกครั้ง", "Retry inpainting"))
            .clicked()
        {
            for (index, slot) in slots.iter().enumerate() {
                if slot.overlay_mode && slot.rect.is_some() {
                    if let Some(handles) = inpaint_slots.get(index) {
                        handles.state.lock().retry();
                    }
                }
            }
            crate::user_interface::application::request_child_viewport_repaints(
                ui.ctx(),
                &app_model.lock(),
            );
        }
    }
    ui.add_space(8.0);

    egui::Grid::new("overlay_grid")
        .num_columns(2)
        .spacing([20.0, 10.0])
        .show(ui, |ui| {
            // Color pickers — dim them when Auto Inpaint is active
            let manual = settings.inpaint_mode == InpaintMode::Manual;
            let alpha = if manual { 1.0 } else { 0.4 };

            ui.add_enabled_ui(manual, |ui| {
                ui.set_opacity(alpha);
                ui.label(format!("{}:", i18n.bg_color));
            });
            ui.add_enabled_ui(manual, |ui| {
                ui.set_opacity(alpha);
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgba_unmultiplied(&mut settings.overlay_bg_color);
                    if !manual {
                        ui.weak(i18n.tr("(auto)", "(อัตโนมัติ)"));
                    }
                });
            });
            ui.end_row();

            ui.add_enabled_ui(manual, |ui| {
                ui.set_opacity(alpha);
                ui.label(format!("{}:", i18n.text_color));
            });
            ui.add_enabled_ui(manual, |ui| {
                ui.set_opacity(alpha);
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgba_unmultiplied(&mut settings.overlay_text_color);
                    if !manual {
                        ui.weak(i18n.tr("(auto contrast)", "(เลือกความคมชัดอัตโนมัติ)"));
                    }
                });
            });
            ui.end_row();

            ui.label(tr(thai, "ขอบตัวอักษร", "Text outline"));
            ui.checkbox(&mut settings.overlay_text_outline_enabled, "");
            ui.end_row();

            ui.label(tr(thai, "สีขอบตัวอักษร:", "Outline color:"));
            ui.add_enabled_ui(settings.overlay_text_outline_enabled, |ui| {
                ui.color_edit_button_srgba_unmultiplied(&mut settings.overlay_text_outline_color);
            });
            ui.end_row();

            ui.label(tr(thai, "ความหนาขอบ:", "Outline thickness:"));
            ui.add_enabled_ui(settings.overlay_text_outline_enabled, |ui| {
                ui.add(egui::Slider::new(&mut settings.overlay_text_outline_width, 0.5..=3.0).suffix(" px"));
            });
            ui.end_row();

            ui.label(i18n.auto_font_size);
            ui.checkbox(&mut settings.overlay_auto_font_size, "").on_hover_text(i18n.auto_font_size_hint);
            ui.end_row();

            ui.label(tr(thai, "ยึดตำแหน่งข้อความต้นฉบับ", "Keep source text position"));
            ui.add_enabled(settings.overlay_auto_font_size, egui::Checkbox::new(&mut settings.overlay_keep_source_position, ""))
                .on_hover_text(tr(thai,
                    "จัดคำแปลรอบตำแหน่งข้อความที่ OCR ตรวจพบ และหลีกเลี่ยงข้อความข้างเคียง ใช้ร่วมกับปรับขนาดตัวอักษรอัตโนมัติ",
                    "Center translations on detected source text and avoid neighboring text. Requires auto-fit font size."));
            ui.end_row();

            ui.label(i18n.tr("Follow source text angle", "ตามมุมเอียงของข้อความต้นฉบับ"));
            ui.add_enabled(!settings.img_proc.deskew, egui::Checkbox::new(&mut settings.overlay_follow_text_geometry, "")).on_hover_text(
                i18n.tr("Experimental: follows angled text detected by Built-in PaddleOCR or Windows OCR. Windows uses one angle per image. Use Full Frame and disable Deskew.", "ทดลองจัดข้อความตามมุมที่ Built-in PaddleOCR หรือ Windows OCR ตรวจพบ โดย Windows ใช้มุมเดียวต่อภาพ ให้ใช้โหมดเต็มเฟรมและปิดการปรับแนวเอียง")
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.font_size));
            ui.add(egui::Slider::new(&mut settings.overlay_font_size, 8.0..=48.0).suffix("px"));
            ui.end_row();

            ui.label(format!("{}:", i18n.padding));
            ui.add(egui::Slider::new(&mut settings.overlay_padding, 0.0..=20.0).suffix("px"));
            ui.end_row();

            ui.label(format!("{}:", i18n.corner_radius));
            ui.add(
                egui::Slider::new(&mut settings.overlay_corner_radius, 0.0..=20.0).suffix("px"),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.text_align));
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut settings.overlay_text_align,
                    crate::infrastructure::settings::TextAlign::Left,
                    i18n.align_left,
                );
                ui.radio_value(
                    &mut settings.overlay_text_align,
                    crate::infrastructure::settings::TextAlign::Center,
                    i18n.align_center,
                );
                ui.radio_value(
                    &mut settings.overlay_text_align,
                    crate::infrastructure::settings::TextAlign::Right,
                    i18n.align_right,
                );
            });
            ui.end_row();
        });
}

fn capture_may_include_overlay(settings: &Settings) -> bool {
    !settings.hide_from_capture
        && settings.capture_method != crate::infrastructure::settings::CaptureMethod::Gdi
}

fn tr<'a>(thai: bool, th: &'a str, en: &'a str) -> &'a str {
    if thai { th } else { en }
}

fn format_inpaint_progress(
    progress: &crate::core::usecases::adaptive_inpaint::AdaptiveProgress,
    repaired: usize,
    thai: bool,
) -> String {
    use crate::core::usecases::adaptive_inpaint::AdaptivePhase;
    let phase = match progress.phase {
        AdaptivePhase::Waiting => tr(thai, "รอ overlay", "Waiting for overlay"),
        AdaptivePhase::Queued => tr(thai, "รอคิวประมวลผล", "Waiting for worker"),
        AdaptivePhase::FastRepair => tr(thai, "กำลังซ่อมพื้นเรียบ", "Repairing simple backgrounds"),
        AdaptivePhase::LoadingInpaint => tr(thai, "กำลังโหลดโมเดล Inpaint", "Loading inpaint model"),
        AdaptivePhase::Inpainting => tr(thai, "กำลัง Inpaint เบื้องหลัง", "Inpainting in background"),
        AdaptivePhase::Finished => tr(thai, "เสร็จแล้ว", "Finished"),
        AdaptivePhase::Failed => tr(thai, "ประมวลผลไม่สำเร็จ", "Failed"),
    };
    let mut text = if thai {
        format!(
            "{phase} — ตรวจแล้ว {}/{}, ซ่อมแล้ว {repaired}",
            progress.processed, progress.total
        )
    } else {
        format!(
            "{phase} — {}/{} processed, {repaired} repaired",
            progress.processed, progress.total
        )
    };
    if progress.rejected > 0 {
        text.push_str(&if thai {
            format!(", ข้าม {} (mask หรือพื้นที่ไม่เหมาะสม)", progress.rejected)
        } else {
            format!(", {} skipped (mask/crop unsuitable)", progress.rejected)
        });
    }
    if progress.broad_masks > 0 {
        text.push_str(&if thai {
            format!(", mask กว้างเกิน {}", progress.broad_masks)
        } else {
            format!(", {} masks too broad", progress.broad_masks)
        });
    }
    if progress.tightened_masks > 0 {
        text.push_str(&if thai {
            format!(", ลดขอบ mask แล้ว {}", progress.tightened_masks)
        } else {
            format!(", {} masks tightened", progress.tightened_masks)
        });
    }
    if progress.unavailable_masks > 0 {
        text.push_str(&if thai {
            format!(", สร้าง mask หรือพื้นที่ไม่ได้ {}", progress.unavailable_masks)
        } else {
            format!(", mask/crop unavailable for {}", progress.unavailable_masks)
        });
    }
    text.push_str(&if thai {
        format!(", AI ซ่อม {}", progress.ai_repaired)
    } else {
        format!(", {} repaired by AI", progress.ai_repaired)
    });
    if progress.cpu_fallback {
        text.push_str(tr(
            thai,
            ", ใช้ CPU สำรองหลัง GPU ทำงานไม่สำเร็จ",
            ", using CPU after GPU failure",
        ));
    }
    if progress.missing_inpaint_model {
        text.push_str(tr(thai, ", ไม่พบโมเดล Inpaint", ", inpaint model missing"));
    }
    if progress.errors > 0 {
        text.push_str(&if thai {
            format!(", ข้อผิดพลาด {} รายการ", progress.errors)
        } else {
            format!(", {} errors", progress.errors)
        });
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::usecases::adaptive_inpaint::{AdaptivePhase, AdaptiveProgress};

    #[test]
    fn inpaint_status_explains_rejected_and_missing_models() {
        let progress = AdaptiveProgress {
            phase: AdaptivePhase::Finished,
            total: 3,
            processed: 3,
            rejected: 1,
            unavailable_masks: 1,
            tightened_masks: 2,
            cpu_fallback: true,
            missing_inpaint_model: true,
            ..Default::default()
        };
        let text = format_inpaint_progress(&progress, 1, false);
        assert!(text.contains("3/3 processed"));
        assert!(text.contains("1 repaired"));
        assert!(text.contains("1 skipped"));
        assert!(text.contains("mask/crop unavailable for 1"));
        assert!(text.contains("2 masks tightened"));
        assert!(text.contains("inpaint model missing"));
        assert!(text.contains("using CPU after GPU failure"));
        let thai = format_inpaint_progress(&progress, 1, true);
        assert!(thai.contains("ตรวจแล้ว 3/3"));
        assert!(thai.contains("ข้าม 1"));
        assert!(thai.contains("ใช้ CPU สำรอง"));
    }

    #[test]
    fn capture_warning_matches_the_selected_capture_method() {
        use crate::infrastructure::settings::CaptureMethod;
        let mut settings = Settings {
            hide_from_capture: false,
            capture_method: CaptureMethod::Gdi,
            ..Default::default()
        };
        assert!(!capture_may_include_overlay(&settings));
        settings.capture_method = CaptureMethod::Wgc;
        assert!(capture_may_include_overlay(&settings));
        settings.capture_method = CaptureMethod::Dxgi;
        assert!(capture_may_include_overlay(&settings));
        settings.hide_from_capture = true;
        assert!(!capture_may_include_overlay(&settings));
    }
}
