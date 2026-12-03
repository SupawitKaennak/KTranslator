use crate::core::region_slot_state::SlotRuntimeState;
use crate::core::{
    region_slot_state::AppModel,
    types::{LanguageTag, Rect},
};
use crate::infrastructure::settings::UiLanguage;
use crate::user_interface::i18n::get_i18n;
use eframe::egui;

pub struct SlotUiResponse {
    pub do_crop: bool,
    pub should_remove: bool,
}

fn language_picker(ui: &mut egui::Ui, id: &str, current: &mut String, include_auto: bool) -> bool {
    use crate::core::ocr_languages::{language_label, PADDLE_LANGUAGES};

    let selected = if current == "auto" {
        "Auto Detect".to_string()
    } else {
        language_label(current)
    };

    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(210.0)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            let filter_id = egui::Id::new(id).with("filter");
            let mut filter = ui
                .ctx()
                .data(|d| d.get_temp::<String>(filter_id))
                .unwrap_or_default();
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .hint_text("Search")
                    .desired_width(190.0),
            );
            ui.ctx()
                .data_mut(|d| d.insert_temp(filter_id, filter.clone()));

            let query = filter.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    if include_auto
                        && (query.is_empty() || "auto detect".contains(&query))
                    {
                        if ui
                            .selectable_value(current, "auto".to_string(), "Auto Detect")
                            .clicked()
                        {
                            changed = true;
                        }
                    }
                    let mut langs: Vec<_> = PADDLE_LANGUAGES.iter().collect();
                    langs.sort_by(|a, b| a.name.cmp(b.name));
                    for lang in langs {
                        let label = format!("{} ({})", lang.name, lang.code);
                        if !query.is_empty()
                            && !label.to_lowercase().contains(&query)
                            && !lang.code.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        if ui
                            .selectable_value(current, lang.code.to_string(), label)
                            .clicked()
                        {
                            changed = true;
                        }
                    }
                });
        });
    changed
}

pub fn render_slot_item(
    ui: &mut egui::Ui,
    slot_idx: usize,
    model: &mut AppModel,
    runtime: &SlotRuntimeState,
    available_screens: &[(u32, String)],
    lang: UiLanguage,
) -> SlotUiResponse {
    let mut do_crop = false;
    let mut should_remove = false;

    let frame = egui::Frame::group(ui.style())
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(8.0)
        .inner_margin(10.0);

    frame.show(ui, |ui| {
        ui.set_min_width(500.0);

        // --- HEADER ROW ---
        let i18n = get_i18n(lang);

        ui.horizontal(|ui| {
            ui.heading(format!("{} {}", i18n.region, slot_idx + 1));

            let slot = &mut model.slots[slot_idx];

            ui.checkbox(&mut slot.enabled, i18n.active)
                .on_hover_text(i18n.active_hover);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if slot_idx > 0 && ui.button("🗑").on_hover_text(i18n.delete_hover).clicked() {
                    should_remove = true;
                }

                if ui
                    .button(i18n.select_area)
                    .on_hover_text(i18n.select_area_hover)
                    .clicked()
                {
                    do_crop = true;
                }
            });
        });

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        // --- SETTINGS ROW (Screen & Refresh) ---
        ui.horizontal(|ui| {
            ui.label(format!("{}:", i18n.screen));
            let slot = &mut model.slots[slot_idx];

            egui::ComboBox::from_id_salt(format!("disp_sel_{}", slot_idx))
                .selected_text({
                    available_screens
                        .iter()
                        .find(|(id, _)| *id == slot.display_id)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| "Primary".to_string())
                })
                .show_ui(ui, |ui| {
                    for (id, name) in available_screens {
                        ui.selectable_value(&mut slot.display_id, *id, name);
                    }
                });

            ui.add_space(20.0);
            ui.label(format!("{}:", i18n.refresh));
            ui.add(
                egui::DragValue::new(&mut slot.refresh_ms)
                    .speed(10.0)
                    .suffix("ms"),
            )
            .on_hover_text(i18n.refresh_hover);
        });

        ui.add_space(8.0);

        // --- TRANSLATION ROW (From/To) ---
        ui.horizontal(|ui| {
            let slot = &mut model.slots[slot_idx];

            ui.label(format!("{}:", i18n.from));

            // Define source language code: Default to "auto" (Auto Detect) if None
            let mut current_src = slot
                .source_lang
                .as_ref()
                .map(|l| l.0.clone())
                .unwrap_or_else(|| "auto".to_string());

            let src_changed = language_picker(
                ui,
                &format!("src_{slot_idx}"),
                &mut current_src,
                true,
            );

            if src_changed {
                let old_src = slot.source_lang.clone();
                if current_src == "auto" {
                    slot.source_lang = None;
                } else {
                    slot.source_lang = Some(LanguageTag(current_src));
                }
                tracing::info!(
                    "Slot {} source language forced/changed: {:?} -> {:?}",
                    slot_idx,
                    old_src,
                    slot.source_lang
                );
            }

            ui.add_space(10.0);
            ui.label(format!("{}:", i18n.to));

            let mut current_tgt = slot.target_lang.0.clone();
            let tgt_changed =
                language_picker(ui, &format!("tgt_{slot_idx}"), &mut current_tgt, false);

            if tgt_changed {
                slot.target_lang = LanguageTag(current_tgt);
            }
        });

        ui.add_space(8.0);

        // --- VIEW OPTIONS ROW ---
        ui.horizontal(|ui| {
            let slot = &mut model.slots[slot_idx];

            ui.checkbox(&mut slot.show_frame, i18n.show_frame.to_string())
                .on_hover_text(i18n.show_frame_hover);
            ui.add_space(10.0);
            ui.checkbox(&mut slot.overlay_mode, i18n.overlay_mode.to_string())
                .on_hover_text(i18n.overlay_mode_hover);
            ui.add_space(20.0);

            let popup_btn_text = if slot.popup_open {
                i18n.close_popup
            } else {
                i18n.open_popup
            };
            if ui
                .button(popup_btn_text)
                .on_hover_text(i18n.open_popup_hover)
                .clicked()
            {
                slot.popup_open = !slot.popup_open;
            }
        });

        ui.add_space(8.0);

        // --- ADVANCED / POSITION ROW ---
        egui::CollapsingHeader::new(i18n.manual_pos.to_string())
            .id_salt(format!("manual_adj_{slot_idx}"))
            .default_open(false)
            .show(ui, |ui| {
                let slot = &mut model.slots[slot_idx];

                if slot.rect.is_none() {
                    slot.rect = Some(Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 400.0,
                        h: 200.0,
                    });
                }
                if let Some(r) = slot.rect.as_mut() {
                    ui.horizontal(|ui| {
                        ui.label("X:");
                        ui.add(egui::DragValue::new(&mut r.x).speed(1.0));
                        ui.add_space(8.0);
                        ui.label("Y:");
                        ui.add(egui::DragValue::new(&mut r.y).speed(1.0));
                        ui.add_space(8.0);
                        ui.label("W:");
                        ui.add(
                            egui::DragValue::new(&mut r.w)
                                .speed(1.0)
                                .range(150.0..=9999.0),
                        );
                        ui.add_space(8.0);
                        ui.label("H:");
                        ui.add(
                            egui::DragValue::new(&mut r.h)
                                .speed(1.0)
                                .range(100.0..=9999.0),
                        );
                    });
                    let s = (*r).snap_to_pixels();
                    *r = s;
                }
            });

        // --- RESULTS AREA ---
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            if runtime.processing {
                ui.add(egui::Spinner::new().size(12.0));
            }

            let status_text = if runtime.status.is_empty() {
                i18n.idle
            } else {
                &runtime.status
            };
            ui.label(egui::RichText::new(status_text).size(13.0).strong());
        });
    });

    SlotUiResponse {
        do_crop,
        should_remove,
    }
}
