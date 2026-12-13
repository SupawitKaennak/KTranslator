use crate::infrastructure::settings::{Settings, UiLanguage};
use eframe::egui;

pub fn render_tab_general(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    ui.heading(i18n.tab_general);
    ui.add_space(8.0);

    super::section_header(ui, i18n.ui_language);
    egui::ComboBox::from_id_salt("ui_lang_combo")
        .width(200.0)
        .selected_text(match settings.ui_language {
            UiLanguage::System => i18n.system_default,
            UiLanguage::Thai => "ไทย",
            UiLanguage::English => "English",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut settings.ui_language,
                UiLanguage::System,
                i18n.system_default,
            );
            ui.selectable_value(&mut settings.ui_language, UiLanguage::Thai, "ไทย");
            ui.selectable_value(&mut settings.ui_language, UiLanguage::English, "English");
        });

    ui.add_space(12.0);
    super::section_header(ui, i18n.capture_section);

    ui.horizontal(|ui| {
        ui.label(format!("{}:", i18n.capture_method_label));
        let selected_text = match settings.capture_method {
            crate::infrastructure::settings::CaptureMethod::Gdi => i18n.capture_method_gdi,
            crate::infrastructure::settings::CaptureMethod::Wgc => i18n.capture_method_wgc,
            crate::infrastructure::settings::CaptureMethod::Dxgi => i18n.capture_method_dxgi,
        };
        egui::ComboBox::from_id_salt("capture_method_combo")
            .width(320.0)
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut settings.capture_method,
                    crate::infrastructure::settings::CaptureMethod::Gdi,
                    i18n.capture_method_gdi,
                );
                ui.selectable_value(
                    &mut settings.capture_method,
                    crate::infrastructure::settings::CaptureMethod::Wgc,
                    i18n.capture_method_wgc,
                );
                ui.selectable_value(
                    &mut settings.capture_method,
                    crate::infrastructure::settings::CaptureMethod::Dxgi,
                    i18n.capture_method_dxgi,
                );
            });
    });

    ui.add_space(6.0);
    let mut allow = !settings.hide_from_capture;
    if ui.checkbox(&mut allow, i18n.allow_capture).changed() {
        settings.hide_from_capture = !allow;
    }
    if !settings.hide_from_capture
        && settings.capture_method != crate::infrastructure::settings::CaptureMethod::Gdi
    {
        ui.label(
            egui::RichText::new(i18n.capture_overlay_warning)
                .small()
                .color(ui.visuals().warn_fg_color),
        );
    }
    if settings.capture_method == crate::infrastructure::settings::CaptureMethod::Wgc {
        ui.label(egui::RichText::new(i18n.capture_wgc_border).small().weak());
    }

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);
    super::section_header(ui, i18n.tr("Privacy", "ความเป็นส่วนตัว"));
    if ui
        .checkbox(
            &mut settings.history_recording_enabled,
            i18n.tr(
                "Save new translations to local history",
                "บันทึกคำแปลใหม่ในประวัติบนเครื่อง",
            ),
        )
        .changed()
    {
        crate::infrastructure::history_recorder::set_recording_enabled(
            settings.history_recording_enabled,
        );
    }
    ui.small(i18n.tr(
        "OCR text and translations are stored locally for review. Turning this off stops new records; existing entries remain and approved entries can still be reused.",
        "ข้อความ OCR และคำแปลจะถูกเก็บในเครื่องเพื่อตรวจสอบ เมื่อปิดจะหยุดบันทึกรายการใหม่ แต่รายการเดิมยังอยู่และรายการที่อนุมัติแล้วยังใช้ซ้ำได้",
    ));

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    // ── Realtime Stability ──
    super::section_header(ui, i18n.beh_stability);
    ui.label(
        egui::RichText::new(i18n.realtime_stability_desc)
            .small()
            .color(egui::Color32::GRAY),
    );
    ui.add_space(6.0);

    let real = &mut settings.realtime;
    egui::Grid::new("realtime_stability_grid")
        .num_columns(2)
        .spacing([20.0, 12.0])
        .show(ui, |ui| {
            ui.label(i18n.subtitle_persistence);
            ui.horizontal(|ui| {
                ui.add(
                    egui::Slider::new(&mut real.subtitle_persistence_ms, 0..=10000)
                        .step_by(500.0)
                        .text("ms"),
                );
                ui.label(
                    egui::RichText::new(i18n.subtitle_persistence_hint)
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
            ui.end_row();
        });

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    super::section_header(ui, i18n.reset_settings);
    let confirm_id = egui::Id::new("confirm_reset_defaults");
    let mut confirm = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(confirm_id))
        .unwrap_or(false);

    if ui
        .button(
            egui::RichText::new(i18n.reset_defaults).color(egui::Color32::from_rgb(220, 80, 80)),
        )
        .clicked()
    {
        confirm = true;
        ui.ctx().data_mut(|d| d.insert_temp(confirm_id, true));
    }

    if confirm {
        ui.add_space(4.0);
        ui.colored_label(
            egui::Color32::from_rgb(255, 180, 80),
            i18n.reset_confirm_msg,
        );
        ui.horizontal(|ui| {
            if ui.button(i18n.reset_confirm_yes).clicked() {
                *settings = settings.reset_preserving_secrets();
                ui.ctx().data_mut(|d| d.insert_temp(confirm_id, false));
            }
            if ui.button(i18n.cancel).clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(confirm_id, false));
            }
        });
    }

    ui.add_space(16.0);
    ui.small(format!("KTranslator v{}", env!("KTRANSLATOR_APP_VERSION")));
}
