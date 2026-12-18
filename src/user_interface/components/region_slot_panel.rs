use crate::core::region_slot_state::SlotRuntimeState;
use crate::core::{
    region_slot_state::AppModel,
    types::{LanguageTag, MIN_REGION_HEIGHT_PX, MIN_REGION_WIDTH_PX, Rect},
};
use crate::infrastructure::settings::UiLanguage;
use crate::user_interface::i18n::get_i18n;
use eframe::egui;

pub struct SlotUiResponse {
    pub do_crop: bool,
    pub should_remove: bool,
}

fn language_picker(
    ui: &mut egui::Ui,
    id: &str,
    current: &mut String,
    include_auto: bool,
    i18n: &crate::user_interface::i18n::I18n,
) -> bool {
    use crate::core::ocr_languages::PADDLE_LANGUAGES;

    let selected = if current == "auto" {
        i18n.auto_detect.to_string()
    } else if !i18n.is_thai {
        crate::core::ocr_languages::language_label(current)
    } else {
        PADDLE_LANGUAGES
            .iter()
            .find(|lang| lang.code.eq_ignore_ascii_case(current))
            .map(|lang| {
                format!(
                    "{} ({})",
                    i18n.language_name(lang.code, lang.name),
                    lang.code
                )
            })
            .unwrap_or_else(|| current.clone())
    };

    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(210.0)
        .height(220.0)
        .selected_text(selected)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let filter_id = egui::Id::new(id).with("filter");
            let mut filter = ui
                .ctx()
                .data(|d| d.get_temp::<String>(filter_id))
                .unwrap_or_default();
            ui.add(
                egui::TextEdit::singleline(&mut filter)
                    .id(filter_id.with("input"))
                    .hint_text(i18n.tr("Search", "ค้นหา"))
                    .desired_width(190.0),
            );
            ui.ctx()
                .data_mut(|d| d.insert_temp(filter_id, filter.clone()));

            let query = filter.trim().to_lowercase();
            egui::ScrollArea::vertical()
                // Keep the popup height stable even when filtering to one result.
                // Otherwise egui remembers the short popup and reopens it clipped.
                .max_height(180.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if include_auto
                        && (query.is_empty()
                            || "auto detect".contains(&query)
                            || i18n.auto_detect.to_lowercase().contains(&query))
                        && ui
                            .selectable_value(current, "auto".to_string(), i18n.auto_detect)
                            .clicked()
                    {
                        changed = true;
                    }
                    let mut langs: Vec<_> = PADDLE_LANGUAGES.iter().collect();
                    langs.sort_by(|a, b| a.name.cmp(b.name));
                    for lang in langs {
                        let label = format!(
                            "{} ({})",
                            i18n.language_name(lang.code, lang.name),
                            lang.code
                        );
                        if !query.is_empty()
                            && !label.to_lowercase().contains(&query)
                            && !lang.code.to_lowercase().contains(&query)
                            && !lang.name.to_lowercase().contains(&query)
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
    if changed {
        ui.ctx().memory_mut(|memory| memory.close_popup());
        ui.ctx()
            .data_mut(|data| data.remove::<String>(egui::Id::new(id).with("filter")));
    }
    changed
}

fn manual_position_editor(
    ui: &mut egui::Ui,
    slot: &mut crate::core::region_slot_state::RegionSlot,
    hint: &str,
) {
    let mut rect = slot.rect.or(slot.manual_rect_draft).unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
    });
    let has_region = slot.rect.is_some();
    let min_width = if has_region { MIN_REGION_WIDTH_PX } else { 0.0 };
    let min_height = if has_region {
        MIN_REGION_HEIGHT_PX
    } else {
        0.0
    };

    ui.horizontal(|ui| {
        ui.label("X:");
        ui.add(egui::DragValue::new(&mut rect.x).speed(1.0));
        ui.add_space(8.0);
        ui.label("Y:");
        ui.add(egui::DragValue::new(&mut rect.y).speed(1.0));
        ui.add_space(8.0);
        ui.label("W:");
        ui.add(
            egui::DragValue::new(&mut rect.w)
                .speed(1.0)
                .range(min_width..=9999.0),
        );
        ui.add_space(8.0);
        ui.label("H:");
        ui.add(
            egui::DragValue::new(&mut rect.h)
                .speed(1.0)
                .range(min_height..=9999.0),
        );
    });

    if rect.w >= MIN_REGION_WIDTH_PX && rect.h >= MIN_REGION_HEIGHT_PX {
        slot.set_capture_rect(rect);
        slot.manual_rect_draft = None;
    } else {
        // A zero or incomplete draft is never passed to the capture pipeline.
        slot.manual_rect_draft = Some(rect);
        ui.label(egui::RichText::new(hint).small().weak());
    }
}

pub fn render_slot_item(
    ui: &mut egui::Ui,
    slot_idx: usize,
    model: &mut AppModel,
    runtime: &SlotRuntimeState,
    available_screens: &[(u32, String)],
    lang: UiLanguage,
    capture_interval_override_ms: Option<u64>,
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
                        .map(|(_, name)| {
                            if i18n.is_thai {
                                name.replace("Primary", "จอหลัก").replace("Screen", "จอ")
                            } else {
                                name.clone()
                            }
                        })
                        .unwrap_or_else(|| i18n.tr("Primary", "จอหลัก").to_string())
                })
                .show_ui(ui, |ui| {
                    for (id, name) in available_screens {
                        let label = if i18n.is_thai {
                            name.replace("Primary", "จอหลัก").replace("Screen", "จอ")
                        } else {
                            name.clone()
                        };
                        ui.selectable_value(&mut slot.display_id, *id, label);
                    }
                });

            ui.add_space(20.0);
            ui.label(format!("{}:", i18n.refresh));
            if let Some(mut global_interval) = capture_interval_override_ms {
                ui.add_enabled(
                    false,
                    egui::DragValue::new(&mut global_interval).suffix("ms"),
                )
                .on_hover_text(i18n.tr(
                    "Controlled by Performance Tuning for all regions.",
                    "กำหนดร่วมกันทุกพื้นที่ใน Performance Tuning",
                ));
            } else {
                ui.add(
                    egui::DragValue::new(&mut slot.refresh_ms)
                        .speed(10.0)
                        .suffix("ms"),
                )
                .on_hover_text(i18n.refresh_hover);
            }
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

            let src_changed =
                language_picker(ui, &format!("src_{slot_idx}"), &mut current_src, true, i18n);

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
            let tgt_changed = language_picker(
                ui,
                &format!("tgt_{slot_idx}"),
                &mut current_tgt,
                false,
                i18n,
            );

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
                manual_position_editor(ui, slot, i18n.manual_pos_hint);
            });

        // --- RESULTS AREA ---
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            if runtime.processing {
                super::progress_spinner(ui, 12.0);
            }

            let status_text = if runtime.status.is_empty() {
                i18n.idle
            } else {
                &runtime.status
            };
            ui.label(
                egui::RichText::new(i18n.status(status_text).as_ref())
                    .size(13.0)
                    .strong(),
            );
        });
    });

    SlotUiResponse {
        do_crop,
        should_remove,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_manual_editor(
        ctx: &egui::Context,
        slot: &mut crate::core::region_slot_state::RegionSlot,
    ) {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                manual_position_editor(ui, slot, "Select an area");
            });
        });
    }

    #[test]
    fn manual_editor_waits_for_valid_dimensions_before_creating_region() {
        let ctx = egui::Context::default();
        let mut slot = crate::core::region_slot_state::RegionSlot::default();
        render_manual_editor(&ctx, &mut slot);
        assert_eq!(slot.rect, None);
        assert_eq!(
            slot.manual_rect_draft,
            Some(Rect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0
            })
        );

        slot.manual_rect_draft = Some(Rect {
            x: 50.0,
            y: 60.0,
            w: 32.0,
            h: 0.0,
        });
        render_manual_editor(&ctx, &mut slot);
        assert_eq!(slot.rect, None);
        assert_eq!(slot.manual_rect_draft.unwrap().w, 32.0);

        slot.manual_rect_draft.as_mut().unwrap().h = 24.0;
        render_manual_editor(&ctx, &mut slot);
        assert_eq!(
            slot.rect,
            Some(Rect {
                x: 50.0,
                y: 60.0,
                w: 32.0,
                h: 24.0
            })
        );
        assert_eq!(slot.manual_rect_draft, None);

        // Selecting an area replaces an unfinished draft, rather than reviving it.
        slot.manual_rect_draft = Some(Rect {
            x: 1.0,
            y: 2.0,
            w: 50.0,
            h: 0.0,
        });
        slot.rect = Some(Rect {
            x: 100.0,
            y: 200.0,
            w: 80.0,
            h: 40.0,
        });
        render_manual_editor(&ctx, &mut slot);
        assert_eq!(
            slot.rect,
            Some(Rect {
                x: 100.0,
                y: 200.0,
                w: 80.0,
                h: 40.0
            })
        );
        assert_eq!(slot.manual_rect_draft, None);
    }

    fn run_picker_frame(
        ctx: &egui::Context,
        id: &str,
        current: &mut String,
        include_auto: bool,
        events: Vec<egui::Event>,
    ) -> egui::Id {
        let mut picker_id = egui::Id::NULL;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                picker_id = ui.make_persistent_id(egui::Id::new(id));
                language_picker(ui, id, current, include_auto, get_i18n(UiLanguage::English));
            });
        });
        picker_id
    }

    fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn language_menus_fit_small_window_with_visible_search() {
        let mut heights = Vec::new();
        for (id, include_auto) in [("src_0", true), ("tgt_0", false)] {
            let ctx = egui::Context::default();
            let mut current = "en".to_owned();
            let picker_id = std::cell::Cell::new(egui::Id::NULL);
            let mut frame = |events| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(560.0, 300.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.add_space(130.0);
                            picker_id.set(ui.make_persistent_id(egui::Id::new(id)));
                            language_picker(
                                ui,
                                id,
                                &mut current,
                                include_auto,
                                get_i18n(UiLanguage::English),
                            );
                        });
                    },
                );
            };
            frame(vec![]);
            ctx.memory_mut(|m| m.open_popup(picker_id.get().with("popup")));
            frame(vec![]);
            frame(vec![]);
            frame(vec![]);
            let popup = ctx
                .memory(|m| m.area_rect(picker_id.get().with("popup")))
                .unwrap();
            let search = ctx
                .read_response(egui::Id::new(id).with("filter").with("input"))
                .unwrap()
                .rect;
            assert!(
                popup.contains_rect(search),
                "{id}: popup={popup:?}, search={search:?}"
            );
            assert!(
                ctx.screen_rect().contains_rect(search),
                "{id}: search outside screen: {search:?}"
            );
            let list_pos = egui::pos2(search.center().x, search.max.y + 25.0);
            for _ in 0..4 {
                frame(vec![
                    egui::Event::PointerMoved(list_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -600.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            let search_after_scroll = ctx
                .read_response(egui::Id::new(id).with("filter").with("input"))
                .unwrap()
                .rect;
            assert!(
                (search_after_scroll.min.y - search.min.y).abs() <= 1.0,
                "{id}: search moved when scrolling: {search:?} -> {search_after_scroll:?}"
            );
            let filter_id = egui::Id::new(id).with("filter");
            ctx.data_mut(|d| d.insert_temp(filter_id, "thai".to_owned()));
            frame(vec![]);
            frame(vec![]);
            ctx.memory_mut(|m| m.close_popup());
            ctx.data_mut(|d| d.remove::<String>(filter_id));
            frame(vec![]);
            ctx.memory_mut(|m| m.open_popup(picker_id.get().with("popup")));
            frame(vec![]);
            frame(vec![]);
            frame(vec![]);
            let reopened = ctx
                .memory(|m| m.area_rect(picker_id.get().with("popup")))
                .unwrap();
            assert!(
                (reopened.height() - popup.height()).abs() <= 1.0,
                "{id}: popup shrank on reopen: {popup:?} -> {reopened:?}"
            );
            heights.push(popup.height());
        }
        assert!(
            (heights[0] - heights[1]).abs() <= 1.0,
            "menu heights differ: {heights:?}"
        );
    }

    #[test]
    fn source_and_target_search_accept_clicks_and_typing() {
        for (id, include_auto) in [("src_0", true), ("tgt_0", false)] {
            let ctx = egui::Context::default();
            let mut current = "en".to_string();
            let picker_id = run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            ctx.memory_mut(|memory| memory.open_popup(picker_id.with("popup")));
            run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            let filter_id = egui::Id::new(id).with("filter");
            let search = ctx
                .read_response(filter_id.with("input"))
                .expect("search field should be visible")
                .rect
                .center();

            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![
                    egui::Event::PointerMoved(search),
                    pointer_button(search, true),
                ],
            );
            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![pointer_button(search, false)],
            );
            assert!(
                egui::ComboBox::is_open(&ctx, picker_id),
                "{id} closed when clicking search"
            );

            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![egui::Event::Text("jap".to_string())],
            );
            assert_eq!(
                ctx.data(|data| data.get_temp::<String>(filter_id)),
                Some("jap".to_string())
            );
            assert!(egui::ComboBox::is_open(&ctx, picker_id));

            // After filtering, Japanese is the only visible result immediately below search.
            run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            let search_rect = ctx.read_response(filter_id.with("input")).unwrap().rect;
            let result = egui::pos2(search_rect.center().x, search_rect.max.y + 12.0);
            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![
                    egui::Event::PointerMoved(result),
                    pointer_button(result, true),
                ],
            );
            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![pointer_button(result, false)],
            );
            assert_eq!(current, "ja");
            assert!(!egui::ComboBox::is_open(&ctx, picker_id));
            assert_eq!(ctx.data(|data| data.get_temp::<String>(filter_id)), None);

            ctx.memory_mut(|memory| memory.open_popup(picker_id.with("popup")));
            run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            run_picker_frame(&ctx, id, &mut current, include_auto, vec![]);
            let outside = egui::pos2(700.0, 500.0);
            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![
                    egui::Event::PointerMoved(outside),
                    pointer_button(outside, true),
                ],
            );
            run_picker_frame(
                &ctx,
                id,
                &mut current,
                include_auto,
                vec![pointer_button(outside, false)],
            );
            assert!(
                !egui::ComboBox::is_open(&ctx, picker_id),
                "{id} should close on an outside click"
            );
        }
    }
}
