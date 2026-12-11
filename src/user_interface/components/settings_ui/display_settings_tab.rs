use crate::infrastructure::settings::{InpaintMaskMode, InpaintMode, InpaintModel, Settings};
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
    let thai = use_thai(settings.ui_language);
    ui.heading(i18n.tab_overlay);
    ui.add_space(8.0);

    super::section_header(ui, i18n.overlay_customization);
    ui.add_space(4.0);

    // ── Inpaint Mode ──────────────────────────────────────────────────────
    ui.label("Overlay Mode:");
    ui.horizontal(|ui| {
        ui.radio_value(
            &mut settings.inpaint_mode,
            InpaintMode::Manual,
            "🎨 Manual Color",
        )
        .on_hover_text("Use the color pickers below to set overlay colors manually.");
        ui.radio_value(
            &mut settings.inpaint_mode,
            InpaintMode::AutoSample,
            "✨ Auto Inpaint (Manga)",
        )
        .on_hover_text(
            "Samples surrounding pixels to match the background color of each text box.\n\
             Best for manga with white or solid-color backgrounds.\n\
             Text color is chosen automatically for maximum readability.",
        );
    });
    ui.radio_value(
        &mut settings.inpaint_mode,
        InpaintMode::Adaptive,
        "✨ Adaptive Inpaint (LaMa)",
    )
    .on_hover_text("Uses a text segmentation model and LaMa on complex backgrounds.");
    if settings.inpaint_mode == InpaintMode::Adaptive {
        ui.horizontal(|ui| {
            ui.label(tr(thai, "วิธีสร้าง Mask:", "Text mask:"));
            egui::ComboBox::from_id_salt("adaptive_mask_mode")
                .selected_text(match settings.inpaint_mask_mode {
                    InpaintMaskMode::ComicTextMask => "Comic Text Mask",
                    InpaintMaskMode::Classic => "Classic (without Comic Text Mask)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut settings.inpaint_mask_mode, InpaintMaskMode::ComicTextMask, "Comic Text Mask");
                    ui.selectable_value(&mut settings.inpaint_mask_mode, InpaintMaskMode::Classic, "Classic (without Comic Text Mask)");
                });
        });
        if settings.inpaint_mask_mode == InpaintMaskMode::Classic {
            ui.weak(tr(thai, "Classic ใช้สีสร้าง mask แล้วส่งให้ LaMa โดยตรง อาจลบเส้นภาพที่อยู่ใกล้ข้อความ", "Classic creates a color-based mask and sends it to LaMa; nearby artwork can be affected."));
        } else {
            ui.weak(tr(thai, "พื้นเรียบซ่อมแบบเร็ว พื้นที่มีลวดลายใช้ Text Mask และ LaMa", "Solid backgrounds use fast repair. Complex backgrounds use Text Mask and LaMa."));
        }
        if capture_may_include_overlay(settings) {
            ui.colored_label(egui::Color32::from_rgb(235, 150, 0), tr(thai, "การจับภาพอาจติด overlay และเริ่ม Inpaint ซ้ำ ปรับโหมดแคปจอได้ที่หน้า General", "Screen capture can include the overlay and restart inpainting. Adjust Screenshot Mode in General."));
        }
        if settings.inpaint_mask_mode == InpaintMaskMode::Classic {
            // This mode does not load or require the text segmentation model.
        } else if crate::infrastructure::asset_download_manager::check_text_mask_exists() {
            ui.label("✅ Comic Text Mask installed");
        } else {
            ui.horizontal(|ui| {
                ui.label("Comic Text Mask is required for complex backgrounds.");
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new("Download text mask (~55 MiB)"),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx.send(
                        crate::user_interface::application_services::ModelDownloadRequest::TextMask,
                    );
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("AI model:");
            egui::ComboBox::from_id_salt("adaptive_inpaint_model")
                .selected_text(settings.inpaint_model.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.inpaint_model,
                        InpaintModel::BigLama,
                        InpaintModel::BigLama.label(),
                    );
                    ui.selectable_value(
                        &mut settings.inpaint_model,
                        InpaintModel::LamaManga,
                        InpaintModel::LamaManga.label(),
                    );
                });
        });
        if settings.inpaint_model == InpaintModel::LamaManga {
            ui.weak("Fine-tuned for manga and anime; quality varies with the image and mask.");
        }
        if crate::infrastructure::asset_download_manager::check_inpaint_model_exists(
            settings.inpaint_model,
        ) {
            ui.label(format!("✅ {} installed", settings.inpaint_model.label()));
        } else {
            ui.horizontal(|ui| {
                ui.label("Model not installed (solid-background repair remains available).");
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new("Download model (~198 MiB)"),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx.send(
                        crate::user_interface::application_services::ModelDownloadRequest::Inpaint(
                            settings.inpaint_model,
                        ),
                    );
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            });
        }
        if download_progress.is_downloading
            && (download_progress.current_file.contains("LaMa")
                || download_progress.current_file.contains("Text Mask"))
        {
            ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
        }
        if let Some(error) = &download_progress.error {
            ui.colored_label(egui::Color32::RED, format!("Model download: {error}"));
        }
        ui.add_space(6.0);
        ui.strong(tr(
            thai,
            "สถานะ Inpaint (อัปเดตอัตโนมัติ)",
            "Inpaint status (updates automatically)",
        ));
        ui.weak(tr(thai, "บรรทัดที่ซ่อมสำเร็จจะแสดงทันที ส่วนบรรทัดที่ยังไม่พร้อมใช้สีพื้นสำรอง", "Repaired lines are shown as they become available; other lines use a fallback color."));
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
                ui.colored_label(egui::Color32::from_rgb(230, 90, 90), error);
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
                        ui.weak("(auto)");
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
                        ui.weak("(auto contrast)");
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

            ui.label("Follow source text angle");
            ui.add_enabled(!settings.img_proc.deskew, egui::Checkbox::new(&mut settings.overlay_follow_text_geometry, "")).on_hover_text(
                "Experimental: follows angled text detected by Built-in PaddleOCR or Windows OCR. Windows uses one angle per image. Use Full Frame and disable Deskew."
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

fn use_thai(language: crate::infrastructure::settings::UiLanguage) -> bool {
    use crate::infrastructure::settings::UiLanguage;
    match language {
        UiLanguage::Thai => true,
        UiLanguage::English => false,
        UiLanguage::System => {
            sys_locale::get_locale().is_some_and(|locale| locale.starts_with("th"))
        }
    }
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
        AdaptivePhase::LoadingTextMask => {
            tr(thai, "กำลังโหลดโมเดล Text Mask", "Loading text-mask model")
        }
        AdaptivePhase::Segmenting => tr(thai, "กำลังแยกตัวอักษร", "Finding text pixels"),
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
    if progress.no_text > 0 {
        text.push_str(&if thai {
            format!(", ไม่พบข้อความ {}", progress.no_text)
        } else {
            format!(", {} with no detected text", progress.no_text)
        });
    }
    if progress.broad_masks > 0 {
        text.push_str(&if thai {
            format!(", mask กว้างเกิน {}", progress.broad_masks)
        } else {
            format!(", {} masks too broad", progress.broad_masks)
        });
    }
    if progress.invalid_regions > 0 {
        text.push_str(&if thai {
            format!(", พื้นที่ใช้ไม่ได้ {}", progress.invalid_regions)
        } else {
            format!(", {} invalid regions", progress.invalid_regions)
        });
    }
    if progress.refined_masks > 0 {
        text.push_str(&if thai {
            format!(", ปรับ mask แล้ว {}", progress.refined_masks)
        } else {
            format!(", {} masks refined", progress.refined_masks)
        });
    }
    text.push_str(&if thai {
        format!(", LaMa ซ่อม {}", progress.ai_repaired)
    } else {
        format!(", {} repaired by LaMa", progress.ai_repaired)
    });
    if progress.cpu_fallback {
        text.push_str(tr(
            thai,
            ", ใช้ CPU สำรองหลัง GPU ทำงานไม่สำเร็จ",
            ", using CPU after GPU failure",
        ));
    }
    if progress.missing_text_mask {
        text.push_str(tr(
            thai,
            ", ไม่พบโมเดล Text Mask",
            ", text-mask model missing",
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
            no_text: 1,
            refined_masks: 1,
            cpu_fallback: true,
            missing_inpaint_model: true,
            ..Default::default()
        };
        let text = format_inpaint_progress(&progress, 1, false);
        assert!(text.contains("3/3 processed"));
        assert!(text.contains("1 repaired"));
        assert!(text.contains("1 skipped"));
        assert!(text.contains("inpaint model missing"));
        assert!(text.contains("no detected text"));
        assert!(text.contains("masks refined"));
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
