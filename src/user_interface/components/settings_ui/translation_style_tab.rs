use crate::infrastructure::settings::Settings;
use eframe::egui;

pub fn render_tab_translation_behavior(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    ui.heading(i18n.tab_translation_behavior);
    ui.add_space(8.0);

    let is_llm = !matches!(
        settings.provider,
        crate::infrastructure::settings::TranslationProvider::Google
            | crate::infrastructure::settings::TranslationProvider::DeepL
    );
    if !is_llm {
        ui.label(egui::RichText::new(i18n.llm_style_unsupported).weak());
    }

    ui.add_enabled_ui(is_llm, |ui| {
        let beh = &mut settings.trans_behavior;

        super::section_header(ui, i18n.beh_preset_modes);
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut beh.preset,
                crate::infrastructure::settings::TranslationStylePreset::Standard,
                i18n.tr("Standard", "มาตรฐาน"),
            );
            ui.radio_value(
                &mut beh.preset,
                crate::infrastructure::settings::TranslationStylePreset::JrpgMode,
                i18n.tr("JRPG Mode", "โหมด JRPG"),
            );
            ui.radio_value(
                &mut beh.preset,
                crate::infrastructure::settings::TranslationStylePreset::AnimeSubtitle,
                i18n.tr("Anime Subtitle", "ซับไตเติลอนิเมะ"),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut beh.preset,
                crate::infrastructure::settings::TranslationStylePreset::VisualNovel,
                i18n.tr("Visual Novel", "วิชวลโนเวล"),
            );
            ui.radio_value(
                &mut beh.preset,
                crate::infrastructure::settings::TranslationStylePreset::StreamerMode,
                i18n.tr("Streamer Mode", "โหมดสตรีมเมอร์"),
            );
        });

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        super::section_header(ui, i18n.beh_sliders);
        egui::Grid::new("behavior_sliders_grid")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                ui.label(i18n.tr("Style Balance:", "สมดุลรูปแบบการแปล:"));
                ui.add(
                    egui::Slider::new(&mut beh.literal_natural_slider, 0.0..=1.0)
                        .text(i18n.tr("Literal ↔ Natural", "ตรงตัว ↔ เป็นธรรมชาติ")),
                );
                ui.end_row();

                ui.label(i18n.tr("AI Creativity:", "ความสร้างสรรค์ของ AI:"));
                ui.add(
                    egui::Slider::new(&mut beh.creativity, 0.0..=1.0).text(i18n.tr("Low (Strict) ↔ High", "ต่ำ (เคร่งครัด) ↔ สูง")),
                );
                ui.end_row();
            });

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        super::section_header(ui, i18n.beh_tone_rules);
        ui.horizontal(|ui| {
            ui.label(i18n.tr("Voice Tone:", "น้ำเสียง:"));
            egui::ComboBox::from_id_salt("tone_combobox")
                .selected_text(match beh.tone {
                    crate::infrastructure::settings::TranslationTone::Auto => i18n.tr("Auto", "อัตโนมัติ"),
                    crate::infrastructure::settings::TranslationTone::Formal => i18n.tr("Formal / Polite", "ทางการ / สุภาพ"),
                    crate::infrastructure::settings::TranslationTone::Casual => i18n.tr("Casual / Lively", "เป็นกันเอง / สดใส"),
                    crate::infrastructure::settings::TranslationTone::Polite => i18n.tr("Standard Public Polite", "สุภาพทั่วไป"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut beh.tone,
                        crate::infrastructure::settings::TranslationTone::Auto,
                        i18n.tr("Auto", "อัตโนมัติ"),
                    );
                    ui.selectable_value(
                        &mut beh.tone,
                        crate::infrastructure::settings::TranslationTone::Formal,
                        i18n.tr("Formal / Polite", "ทางการ / สุภาพ"),
                    );
                    ui.selectable_value(
                        &mut beh.tone,
                        crate::infrastructure::settings::TranslationTone::Casual,
                        i18n.tr("Casual / Lively", "เป็นกันเอง / สดใส"),
                    );
                    ui.selectable_value(
                        &mut beh.tone,
                        crate::infrastructure::settings::TranslationTone::Polite,
                        i18n.tr("Standard Public Polite", "สุภาพทั่วไป"),
                    );
                });
        });

        ui.add_space(10.0);
        super::section_header(ui, i18n.beh_strict_pres);
        egui::Grid::new("preservations_grid")
            .num_columns(2)
            .spacing([15.0, 8.0])
            .show(ui, |ui| {
                ui.checkbox(&mut beh.preserve_formatting, i18n.tr("Preserve Formatting", "คงรูปแบบข้อความ"));
                ui.checkbox(&mut beh.preserve_line_breaks, i18n.tr("Preserve Line Breaks", "คงการขึ้นบรรทัดใหม่"));
                ui.end_row();

                ui.checkbox(&mut beh.preserve_punctuation, i18n.tr("Preserve Punctuation", "คงเครื่องหมายวรรคตอน"));
                ui.checkbox(&mut beh.preserve_honorifics, i18n.tr("Preserve Honorifics (-san)", "คงคำเรียกยกย่อง (-san)"));
                ui.end_row();

                ui.checkbox(&mut beh.preserve_emojis, i18n.tr("Preserve Emojis / Kaomojis", "คงอิโมจิ / คาโอโมจิ"));
                ui.checkbox(&mut beh.contextual_translation, i18n.tr("Contextual Adaptation", "ปรับคำแปลตามบริบท"));
                ui.end_row();

                ui.checkbox(&mut beh.profanity_filter, i18n.tr("Safe Profanity Filter", "กรองคำหยาบ"));
                ui.end_row();
            });

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(8.0);

        super::section_header(ui, i18n.beh_prompt_cust);
        ui.checkbox(
            &mut beh.custom_prompts.enabled,
            i18n.tr("Enable Custom AI Prompts Overrides", "ใช้คำสั่ง AI ที่กำหนดเอง"),
        );
        if beh.custom_prompts.enabled {
            ui.add_space(4.0);
            egui::CollapsingHeader::new(i18n.tr("Edit Prompt Templates", "แก้ไขแม่แบบคำสั่ง"))
                .id_salt("translation_prompt_templates")
                .default_open(true)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(i18n.tr("Placeholders: {source_lang}, {target_lang}, {text}, {count}, {numbered_lines}", "ตัวแปร: {source_lang}, {target_lang}, {text}, {count}, {numbered_lines}")).small().color(egui::Color32::GRAY));
                    ui.add_space(6.0);

                    ui.label(i18n.tr("System Prompt (Role & Guidelines):", "คำสั่งระบบ (บทบาทและแนวทาง):"));
                    ui.add(egui::TextEdit::multiline(&mut beh.custom_prompts.system_prompt).desired_rows(3).desired_width(f32::INFINITY));
                    ui.add_space(6.0);

                    ui.label(i18n.tr("Single-line User Prompt Template:", "แม่แบบคำสั่งสำหรับข้อความบรรทัดเดียว:"));
                    ui.add(egui::TextEdit::multiline(&mut beh.custom_prompts.single_line_user_prompt).desired_rows(2).desired_width(f32::INFINITY));
                    ui.add_space(6.0);

                    ui.label(i18n.tr("Multi-line Batch User Prompt Template:", "แม่แบบคำสั่งสำหรับหลายบรรทัด:"));
                    ui.add(egui::TextEdit::multiline(&mut beh.custom_prompts.multi_line_user_prompt).desired_rows(2).desired_width(f32::INFINITY));
                    ui.add_space(4.0);

                    if ui.button(i18n.tr("Reset to Default Prompts", "คืนค่าแม่แบบคำสั่ง")).clicked() {
                        beh.custom_prompts = crate::infrastructure::settings::CustomPromptSettings {
                            enabled: true,
                            ..Default::default()
                        };
                    }
                });
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(8.0);

        super::section_header(ui, i18n.tr("AI Memory & Context", "ความจำและบริบทของ AI"));
        ui.horizontal(|ui| {
            ui.label(i18n.tr("Context Memory:", "จำนวนบริบทย้อนหลัง:"));
            ui.add(
                egui::Slider::new(&mut settings.realtime.context_window_size, 0..=5)
                    .text(i18n.tr("Segments", "ข้อความ")),
            );
            ui.label(
                egui::RichText::new(i18n.tr("Remember past chat history for better contextual translation", "ใช้ข้อความก่อนหน้าเพื่อช่วยแปลตามบริบท"))
                    .small()
                    .color(egui::Color32::GRAY),
            );
        });
    });
}
