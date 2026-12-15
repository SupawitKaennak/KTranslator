use crate::infrastructure::settings::{OcrMode, Settings, TextDetectorMode};
use eframe::egui;

#[derive(Default)]
struct KaggleLoadState {
    busy: bool,
    loaded_count: Option<usize>,
    message: Option<String>,
}

fn render_frequency_dictionary(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    use std::sync::Arc;
    let id = egui::Id::new("kaggle_dictionary_load");
    let state = ui.ctx().data_mut(|data| {
        data.get_temp::<Arc<parking_lot::Mutex<KaggleLoadState>>>(id)
            .unwrap_or_else(|| {
                let state = Arc::new(parking_lot::Mutex::new(KaggleLoadState::default()));
                data.insert_temp(id, state.clone());
                state
            })
    });
    {
        let mut state = state.lock();
        if let Some(count) = state.loaded_count.take() {
            state.busy = false;
            settings.txt_proc.spell_dictionary_path =
                crate::core::spell_correction::KAGGLE_DICTIONARY.to_owned();
            state.message = Some(format!(
                "{} {count}",
                i18n.tr("English entries loaded:", "จำนวนคำภาษาอังกฤษที่โหลด:")
            ));
        }
    }
    ui.indent("frequency_dictionary", |ui| {
        let path = &settings.txt_proc.spell_dictionary_path;
        let kaggle = crate::core::spell_correction::KAGGLE_DICTIONARY;
        let selected = if path == kaggle { 1 } else { 0 };
        let mut choice = selected;
        ui.horizontal(|ui| {
            ui.label(i18n.tr("Dictionary", "พจนานุกรม"));
            ui.add_enabled_ui(!state.lock().busy, |ui| {
                egui::ComboBox::from_id_salt("symspell_dictionary")
                    .selected_text(match choice {
                        0 => i18n.tr("Built-in English (82K)", "ภาษาอังกฤษในโปรแกรม (82K)"),
                        1 => i18n.tr("Kaggle English (333K)", "ภาษาอังกฤษ Kaggle (333K)"),
                        _ => unreachable!(),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut choice,
                            0,
                            i18n.tr("Built-in English (82K)", "ภาษาอังกฤษในโปรแกรม (82K)"),
                        );
                        ui.selectable_value(
                            &mut choice,
                            1,
                            i18n.tr("Kaggle English (333K)", "ภาษาอังกฤษ Kaggle (333K)"),
                        );
                    });
            });
        });
        if choice == 0 && selected != 0 {
            settings.txt_proc.spell_dictionary_path.clear();
            state.lock().message = None;
        }
        if choice == 1 && selected != 1 {
            let state = state.clone();
            let ctx = ui.ctx().clone();
            state.lock().busy = true;
            std::thread::spawn(move || {
                let count = crate::core::spell_correction::prepare_kaggle_dictionary();
                state.lock().loaded_count = Some(count);
                ctx.request_repaint();
            });
        }
        ui.horizontal(|ui| {
            let busy = state.lock().busy;
            if busy {
                ui.spinner();
            }
        });
        if let Some(message) = &state.lock().message {
            ui.label(message);
        }
        ui.small(i18n.tr(
            "English SymSpell only. Wordninja uses its own dictionary.",
            "ใช้กับ SymSpell ภาษาอังกฤษ ส่วน Wordninja ใช้พจนานุกรมของตัวเอง",
        ));
    });
}

fn render_layout_sliders(
    ui: &mut egui::Ui,
    layout: &mut crate::infrastructure::settings::TextLayoutSettings,
    enabled: bool,
    i18n: &crate::user_interface::i18n::I18n,
) -> [egui::Response; 3] {
    ui.add_enabled_ui(enabled, |ui| {
        let x = ui
            .horizontal(|ui| {
                ui.label(i18n.tr(
                    "Horizontal Merge Tolerance (X-Gap):",
                    "ระยะรวมแนวนอน (X-Gap):",
                ));
                ui.add(
                    egui::Slider::new(&mut layout.merge_x_gap, 0.0..=5.0)
                        .step_by(0.01)
                        .max_decimals(2)
                        .text(i18n.tr("x char size", "เท่าของขนาดตัวอักษร")),
                )
            })
            .inner;
        let y = ui
            .horizontal(|ui| {
                ui.label(i18n.tr("Vertical Merge Tolerance (Y-Gap):", "ระยะรวมแนวตั้ง (Y-Gap):"));
                ui.add(
                    egui::Slider::new(&mut layout.merge_y_gap, 0.0..=5.0)
                        .step_by(0.01)
                        .max_decimals(2)
                        .text(i18n.tr("x char size", "เท่าของขนาดตัวอักษร")),
                )
            })
            .inner;
        let inline = ui
            .horizontal(|ui| {
                ui.label(i18n.tr(
                    "Inline Merge Tolerance (Same-Line X-Gap):",
                    "ระยะรวมข้อความบรรทัดเดียวกัน:",
                ));
                ui.add(
                    egui::Slider::new(&mut layout.inline_x_gap, 0.0..=5.0)
                        .step_by(0.01)
                        .max_decimals(2)
                        .text(i18n.tr("x char size", "เท่าของขนาดตัวอักษร")),
                )
            })
            .inner;
        [x, y, inline]
    })
    .inner
}

pub fn render_tab_text_processing(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    ui.heading(i18n.tab_text_processing);
    ui.add_space(8.0);

    super::section_header(ui, i18n.txt_pre_trans);
    ui.add_space(4.0);
    ui.checkbox(settings.smart_merge_setting_mut(), i18n.smart_merge)
        .on_hover_text(i18n.smart_merge_hint);
    ui.checkbox(&mut settings.txt_proc.enable_wordninja, i18n.txt_wordninja);
    ui.checkbox(&mut settings.txt_proc.enable_ocr_merge, i18n.txt_ocr_merge);
    ui.checkbox(
        &mut settings.txt_proc.enable_spell_correction,
        i18n.txt_spell_correction,
    );
    render_frequency_dictionary(ui, settings, i18n);

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    super::section_header(ui, i18n.txt_ocr_cleaning);
    ui.label(egui::RichText::new(i18n.txt_proc_adv_desc).italics());
    ui.add_space(6.0);

    let merge_enabled = settings.smart_merge_enabled();
    let manga_yolo = settings.ocr_mode == OcrMode::Manga
        && settings.text_detector == TextDetectorMode::YoloBubble;
    let tp = &mut settings.txt_proc;

    egui::Grid::new("txt_proc_grid")
        .num_columns(2)
        .spacing([20.0, 8.0])
        .show(ui, |ui| {
            ui.checkbox(&mut tp.remove_duplicates, i18n.clean_remove_dups);
            ui.checkbox(&mut tp.merge_broken_lines, i18n.clean_merge_broken);
            ui.end_row();

            ui.checkbox(&mut tp.merge_subtitle_fragments, i18n.clean_merge_fragments);
            ui.checkbox(&mut tp.remove_garbage, i18n.clean_remove_garbage);
            ui.end_row();

            ui.checkbox(&mut tp.recurring_suppression, i18n.clean_recurring);
            ui.checkbox(&mut tp.repeated_char_collapse, i18n.clean_repeat_char);
            ui.end_row();

            ui.checkbox(&mut tp.consonant_spam_filter, i18n.clean_consonant_spam);
            ui.checkbox(&mut tp.kana_spam_filter, i18n.clean_kana_spam);
            ui.end_row();

            ui.checkbox(&mut tp.punctuation_normalization, i18n.clean_punc_norm);
            ui.end_row();
        });

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(format!("{}:", i18n.clean_min_len));
        ui.add(
            egui::Slider::new(&mut tp.min_text_length, 1..=10).suffix(i18n.tr(" chars", " ตัวอักษร")),
        );
    });
    if tp.min_text_length > 1 {
        ui.small(i18n.tr(
            "Short OCR lines may be discarded before grouping. For example, WHY needs a minimum of 3 or less.",
            "บรรทัด OCR ที่สั้นกว่าเกณฑ์อาจถูกตัดก่อนรวมข้อความ เช่น WHY ต้องตั้งขั้นต่ำไม่เกิน 3",
        ));
    }

    if tp.remove_garbage {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(format!("{}:", i18n.clean_spec_ratio));
            ui.add(egui::Slider::new(
                &mut tp.special_char_ratio_limit,
                0.1..=1.0,
            ));
        });
    }

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    super::section_header(
        ui,
        i18n.tr("Text Layout Analysis Heuristics", "ค่าปรับการจัดกลุ่มข้อความ"),
    );
    ui.label(egui::RichText::new(i18n.tr("Advanced tuning for bounding box merging. Lower values merge less (stricter), higher values merge more aggressively.", "ปรับระยะรวมกรอบข้อความ ค่าน้อยรวมยากขึ้น ค่ามากรวมง่ายขึ้น")).italics());
    ui.add_space(6.0);

    if !merge_enabled {
        ui.label(egui::RichText::new(i18n.merge_disabled_hint).weak());
    } else if manga_yolo {
        ui.label(egui::RichText::new(i18n.merge_yolo_hint).weak());
    }
    let _ = render_layout_sliders(ui, &mut tp.layout, merge_enabled, i18n);

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    // ── Language-Specific Processing Section ──
    super::section_header(ui, i18n.txt_lang_spec);
    ui.label(
        egui::RichText::new(i18n.tr(
            "Advanced rules optimized for specific writing systems and linguistic nuances:",
            "กฎสำหรับระบบตัวเขียนและลักษณะเฉพาะของแต่ละภาษา:",
        ))
        .italics(),
    );
    ui.add_space(8.0);

    egui::Grid::new("lang_spec_grid").num_columns(2).spacing([20.0, 12.0]).show(ui, |ui| {
        // Japanese
        ui.label(egui::RichText::new(i18n.lang_japanese).strong());
        ui.vertical(|ui| {
            ui.checkbox(&mut tp.jp_merge_vertical, i18n.jp_merge_v);
            ui.checkbox(&mut tp.jp_kana_normalization, i18n.jp_kana_norm);
            ui.checkbox(&mut tp.jp_remove_furigana, i18n.jp_strip_furi)
                .on_hover_text(i18n.tr("Removes kana enclosed in parentheses; does not detect separate furigana glyphs.", "ลบคานะในวงเล็บ แต่ไม่ตรวจฟุริงานะที่แยกเป็นตัวอักษร"));
        });
        ui.end_row();

        // Chinese
        ui.label(egui::RichText::new(i18n.tr("Chinese:", "ภาษาจีน:")).strong());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("cn_conv_sel")
                .selected_text(match tp.cn_conversion {
                    crate::infrastructure::settings::ChineseConversionMode::None => i18n.cn_no_conv,
                    crate::infrastructure::settings::ChineseConversionMode::SimplifiedToTraditional => i18n.cn_s2t,
                    crate::infrastructure::settings::ChineseConversionMode::TraditionalToSimplified => i18n.cn_t2s,
                })
                .show_ui(ui, |ui| {
                    use crate::infrastructure::settings::ChineseConversionMode::*;
                    ui.selectable_value(&mut tp.cn_conversion, None, i18n.cn_no_conv);
                    ui.selectable_value(&mut tp.cn_conversion, SimplifiedToTraditional, i18n.cn_s2t);
                    ui.selectable_value(&mut tp.cn_conversion, TraditionalToSimplified, i18n.cn_t2s);
                }).response.on_hover_text(i18n.tr("Uses an internal character mapping; context-dependent and unmapped conversions may be incomplete.", "ใช้ตารางแปลงอักษรภายใน คำที่ขึ้นกับบริบทหรือไม่มีในตารางอาจแปลงไม่ครบ"));
        });
        ui.end_row();

        // Thai
        ui.label(egui::RichText::new(i18n.tr("Thai:", "ภาษาไทย:")).strong());
        ui.vertical(|ui| {
            egui::ComboBox::from_id_salt("th_seg_sel")
                .selected_text(match tp.th_segmentation {
                    crate::infrastructure::settings::ThaiSegmentationMode::Standard => i18n.th_std_split,
                    crate::infrastructure::settings::ThaiSegmentationMode::DictionaryAssisted => i18n.th_dict_break,
                    crate::infrastructure::settings::ThaiSegmentationMode::SyllableLevel => i18n.th_syllable,
                })
                .show_ui(ui, |ui| {
                    use crate::infrastructure::settings::ThaiSegmentationMode::*;
                    ui.selectable_value(&mut tp.th_segmentation, Standard, i18n.th_std_split);
                    ui.selectable_value(&mut tp.th_segmentation, DictionaryAssisted, i18n.th_dict_break);
                    ui.selectable_value(&mut tp.th_segmentation, SyllableLevel, i18n.th_syllable);
                });
            ui.add_space(4.0);
            ui.checkbox(&mut tp.th_zero_width_cleanup, i18n.th_zw_cleanup);
        });
        ui.end_row();

        // Arabic
        ui.label(egui::RichText::new(i18n.lang_arabic).strong());
        ui.checkbox(&mut tp.ar_rtl_correction, i18n.ar_rtl_fix);
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::settings::TextLayoutSettings;

    #[test]
    fn disabled_sliders_ignore_pointer_and_keep_values_when_reenabled() {
        let ctx = egui::Context::default();
        let mut layout = TextLayoutSettings {
            merge_y_gap: 0.2,
            ..Default::default()
        };
        let mut slider_rect = egui::Rect::NOTHING;
        let screen = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 300.0),
        ));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let controls = render_layout_sliders(
                        ui,
                        &mut layout,
                        false,
                        crate::user_interface::i18n::get_i18n(
                            crate::infrastructure::settings::UiLanguage::English,
                        ),
                    );
                    assert!(controls.iter().all(|response| !response.enabled()));
                    slider_rect = controls[1].rect;
                });
            },
        );
        let pos = slider_rect.center();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: screen,
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let controls = render_layout_sliders(
                            ui,
                            &mut layout,
                            false,
                            crate::user_interface::i18n::get_i18n(
                                crate::infrastructure::settings::UiLanguage::English,
                            ),
                        );
                        assert!(!controls[1].enabled());
                    });
                },
            );
        }
        assert!((layout.merge_y_gap - 0.2).abs() < 0.001);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let controls = render_layout_sliders(
                        ui,
                        &mut layout,
                        true,
                        crate::user_interface::i18n::get_i18n(
                            crate::infrastructure::settings::UiLanguage::English,
                        ),
                    );
                    assert!(controls.iter().all(|response| response.enabled()));
                });
            },
        );
        assert!((layout.merge_y_gap - 0.2).abs() < 0.001);
    }
}
