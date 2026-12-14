use std::sync::Arc;

use eframe::egui;
use parking_lot::Mutex;

use crate::core::region_slot_state::AppModel;

/// Renders a simple text-based popup window for a translation region.
pub fn render_popup_viewport(
    ctx: &egui::Context,
    slot_idx: usize,
    model_arc: &Arc<Mutex<AppModel>>,
    language: crate::infrastructure::settings::UiLanguage,
) {
    let i18n = crate::user_interface::i18n::get_i18n(language);
    let title = format!("{} {} (Popup)", i18n.region, slot_idx + 1);
    let viewport_id = egui::ViewportId::from_hash_of(format!("popup_{}", slot_idx));
    let model_arc_inner = model_arc.clone();

    ctx.show_viewport_deferred(
        viewport_id,
        egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([400.0, 200.0])
            .with_visible(false)
            .with_always_on_top(),
        move |ctx, class| {
            #[cfg(target_os = "windows")]
            crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
            let (last_ocr_text, last_trans_lines, preview_waiting, preview_untranslated) = {
                let m = model_arc_inner.lock();
                if slot_idx >= m.slots.len() {
                    return;
                }
                let slot = &m.slots[slot_idx];
                let preview = !slot.pending_text.trim().is_empty()
                    && slot.pending_text.trim() != slot.last_ocr_text.trim();
                let text = if preview {
                    &slot.pending_text
                } else {
                    &slot.last_ocr_text
                };
                (
                    text.clone(),
                    slot.last_trans_lines.clone(),
                    preview && slot.pending_translation,
                    preview && !slot.pending_translation,
                )
            };

            if ctx.input(|i| i.viewport().close_requested()) {
                let mut m = model_arc_inner.lock();
                if slot_idx < m.slots.len() {
                    m.slots[slot_idx].popup_open = false;
                }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }

            let show_content = |ui: &mut egui::Ui| {
                if !last_ocr_text.is_empty() {
                    ui.label("OCR:");
                    ui.monospace(&last_ocr_text);
                }
                ui.separator();
                ui.label(i18n.tr("Translation:", "คำแปล:"));
                if preview_waiting {
                    ui.monospace(i18n.tr("(translating...)", "(กำลังแปล...)"));
                } else if preview_untranslated {
                    ui.monospace(i18n.tr("(translation unavailable)", "(ไม่สามารถแปลได้)"));
                } else if last_trans_lines.is_empty() {
                    ui.monospace(i18n.tr("(waiting...)", "(กำลังรอ...)"));
                } else {
                    for line in &last_trans_lines {
                        ui.label(line);
                    }
                }
            };

            if matches!(class, egui::ViewportClass::Embedded) {
                egui::Window::new(&title).show(ctx, show_content);
            } else {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, show_content);
                });
            }
            if !matches!(class, egui::ViewportClass::Embedded) {
                crate::user_interface::viewport_visibility::show_after_first_frame(
                    ctx,
                    egui::Id::new(("popup_first_frame", slot_idx)),
                );
            }
        },
    );
}
