use crate::infrastructure::settings::Settings;
use crate::user_interface::i18n::get_i18n;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod about_tab;
mod ai_provider_tab;
mod debugging_tab;
mod dictionary_rules_tab;
mod dictionary_transfer;
mod display_settings_tab;
mod general_tab;
mod image_processing_tab;
mod ocr_system_tab;
mod performance_tuning_tab;
mod text_cleaning_tab;
mod translation_history_tab;
mod translation_style_tab;

use about_tab::render_tab_about;
use ai_provider_tab::render_tab_ai_provider;
use debugging_tab::render_tab_debugging;
use dictionary_rules_tab::render_tab_custom_rules;
use display_settings_tab::render_tab_overlay;
use general_tab::render_tab_general;
use image_processing_tab::render_tab_image_processing;
use ocr_system_tab::render_tab_ocr;
use performance_tuning_tab::render_tab_performance;
use text_cleaning_tab::render_tab_text_processing;
use translation_style_tab::render_tab_translation_behavior;

pub struct SettingsWindowResponse {
    pub close_clicked: bool,
}

const SETTINGS_FIRST_FRAME_ID: &str = "settings_window_first_frame_presented";

pub(crate) fn prepare_settings_window(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<bool>(egui::Id::new(SETTINGS_FIRST_FRAME_ID)));
}

fn show_settings_after_first_frame(ctx: &egui::Context) {
    let first_frame = ctx.data_mut(|data| {
        let id = egui::Id::new(SETTINGS_FIRST_FRAME_ID);
        if data.get_temp::<bool>(id).unwrap_or(false) {
            false
        } else {
            data.insert_temp(id, true);
            true
        }
    });
    if first_frame {
        // eframe processes viewport commands after presenting the current frame.
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    }
}

#[cfg(test)]
mod window_visibility_tests {
    use super::*;

    fn render_frame(ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
        ctx.run(egui::RawInput::default(), show_settings_after_first_frame)
            .viewport_output[&egui::ViewportId::ROOT]
            .commands
            .clone()
    }

    #[test]
    fn settings_are_shown_once_per_open_even_after_reopening() {
        let ctx = egui::Context::default();
        for _ in 0..2 {
            prepare_settings_window(&ctx);
            assert!(render_frame(&ctx).contains(&egui::ViewportCommand::Visible(true)));
            assert!(!render_frame(&ctx).contains(&egui::ViewportCommand::Visible(true)));
        }
    }
}

#[derive(Clone)]
pub struct SlotDebugInfo {
    pub status: String,
    pub ocr_text: String,
    pub identical_frames: u32,
    pub ocr_lines_count: usize,
    pub trans_lines_count: usize,
    pub busy: bool,
    pub processing: bool,
    pub diagnostics: Arc<Mutex<crate::core::pipeline_diagnostics::RegionDiagnostics>>,
    pub unstable_since_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    AiProvider,
    TranslationBehavior,
    Performance,
    Ocr,
    TextProcessing,
    ImageProcessing,
    CustomRules,
    Overlay,
    Debugging,
    About,
}

/// Runtime information shown in the settings viewport.
pub struct SettingsViewportData<'a> {
    pub slots_runtime: &'a [crate::core::region_slot_state::SlotRuntimeState],
    pub cache_counts: (usize, usize),
    pub(crate) graphics_runtime: crate::user_interface::graphics_backend::GraphicsRuntimeInfo,
    pub(crate) ui_cadence: crate::user_interface::application::UiCadence,
}

#[derive(Clone)]
struct InpaintSlotHandles {
    state: Arc<Mutex<crate::core::usecases::adaptive_inpaint::AdaptiveState>>,
    frame: Arc<Mutex<Option<crate::core::ports::FrameRgba>>>,
}

/// Renders the settings viewport with vertical tabs.
/// Returns a response indicating if save or close was requested.
pub fn show_settings_window(
    ctx: &egui::Context,
    settings_arc: Arc<Mutex<Settings>>,
    ctrl: &crate::core::usecases::settings_controller::SettingsController,
    model_arc: Arc<Mutex<crate::core::region_slot_state::AppModel>>,
    download_trigger_tx: std::sync::mpsc::Sender<
        crate::user_interface::application_services::ModelDownloadRequest,
    >,
    viewport_data: SettingsViewportData<'_>,
    settings_sync_pending: Arc<std::sync::atomic::AtomicBool>,
) -> SettingsWindowResponse {
    let close_flag = Arc::new(AtomicBool::new(false));

    let close_flag_inner = close_flag.clone();
    let settings_inner = settings_arc.clone();
    let ctrl_inner = ctrl.clone();
    let model_inner = model_arc.clone();
    let sync_flag = settings_sync_pending.clone();

    // Extract the pristine captured frame from the first active slot that has one
    let sample_frame = viewport_data
        .slots_runtime
        .iter()
        .find_map(|slot| slot.last_frame.lock().clone());

    let previews: Vec<String> = model_inner
        .lock()
        .slots
        .iter()
        .map(|slot| slot.pending_text.clone())
        .collect();
    let debug_infos: Vec<SlotDebugInfo> = viewport_data
        .slots_runtime
        .iter()
        .enumerate()
        .map(|(index, slot)| SlotDebugInfo {
            status: slot.status.clone(),
            ocr_text: previews
                .get(index)
                .filter(|text| !text.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| slot.last_stable_ocr_text.clone()),
            identical_frames: slot.identical_frames_count,
            ocr_lines_count: slot.persistent_ocr_lines.lock().len(),
            trans_lines_count: slot.persistent_trans_lines.lock().len(),
            busy: slot.busy,
            processing: slot.processing,
            diagnostics: slot.diagnostics.clone(),
            unstable_since_ms: slot.first_unstable_at,
        })
        .collect();
    let cache_counts = viewport_data.cache_counts;
    let graphics_runtime = viewport_data.graphics_runtime;
    let ui_cadence = viewport_data.ui_cadence;
    let inpaint_slots: Vec<InpaintSlotHandles> = viewport_data
        .slots_runtime
        .iter()
        .map(|runtime| InpaintSlotHandles {
            state: runtime.adaptive_inpaint.clone(),
            frame: runtime.last_frame.clone(),
        })
        .collect();

    let viewport_id = egui::ViewportId::from_hash_of("settings_viewport");

    let i18n = {
        let s = settings_inner.lock();
        get_i18n(s.ui_language)
    };

    ctx.show_viewport_deferred(
        viewport_id,
        egui::ViewportBuilder::default()
            .with_title(format!("KTranslator - {}", i18n.settings))
            .with_inner_size([900.0, 500.0])
            .with_resizable(true)
            .with_visible(false)
            .with_always_on_top(),
        move |ctx, _| {
            #[cfg(target_os = "windows")]
            crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
            let download_progress = model_inner.lock().download_progress.clone();

            if download_progress.is_downloading {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                close_flag_inner.store(true, Ordering::Relaxed);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings_close_requested"), true));
                ctx.request_repaint();
            }

            let active_tab: SettingsTab = ctx
                .data(|d| d.get_temp(egui::Id::new("settings_active_tab")))
                .unwrap_or(SettingsTab::General);

            // ── Left Sidebar (Vertical Tabs) ──
            egui::SidePanel::left("settings_tabs_panel")
                .resizable(false)
                .exact_width(200.0)
                .frame(egui::Frame::side_top_panel(ctx.style().as_ref()).inner_margin(8.0))
                .show(ctx, |ui| {
                    ui.add_space(8.0);
                    ui.heading(egui::RichText::new(i18n.settings.to_string()).strong());
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);

                    let tabs = [
                        (SettingsTab::General, i18n.tab_general),
                        (SettingsTab::AiProvider, i18n.tab_ai_provider),
                        (
                            SettingsTab::TranslationBehavior,
                            i18n.tab_translation_behavior,
                        ),
                        (SettingsTab::Performance, i18n.tab_performance),
                        (SettingsTab::Ocr, i18n.tab_ocr),
                        (SettingsTab::TextProcessing, i18n.tab_text_processing),
                        (SettingsTab::ImageProcessing, i18n.tab_image_processing),
                        (SettingsTab::CustomRules, i18n.tab_custom_rules),
                        (SettingsTab::Overlay, i18n.tab_overlay),
                        (SettingsTab::Debugging, i18n.tab_debugging),
                        (SettingsTab::About, i18n.tr("About", "เกี่ยวกับ")),
                    ];

                    egui::ScrollArea::vertical()
                        .id_salt("settings_tabs_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (tab, label) in tabs {
                                let selected = active_tab == tab;
                                let text = egui::RichText::new(label).size(14.0);
                                let text = if selected { text.strong() } else { text };
                                let btn = ui.add_sized(
                                    [ui.available_width(), 32.0],
                                    egui::SelectableLabel::new(selected, text),
                                );
                                if btn.clicked() {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(egui::Id::new("settings_active_tab"), tab)
                                    });
                                }
                            }
                        });
                });

            // ── Right Content Panel ──
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut settings = settings_inner.lock();
                let initial_settings = settings.clone();
                let i18n = get_i18n(settings.ui_language);

                egui::ScrollArea::vertical().show(ui, |ui| match active_tab {
                    SettingsTab::General => render_tab_general(ui, &mut settings, i18n),
                    SettingsTab::AiProvider => {
                        render_tab_ai_provider(ui, ctx, &mut settings, i18n, &ctrl_inner)
                    }
                    SettingsTab::TranslationBehavior => {
                        render_tab_translation_behavior(ui, &mut settings, i18n)
                    }
                    SettingsTab::Performance => render_tab_performance(
                        ui,
                        &mut settings,
                        i18n,
                        cache_counts,
                        &graphics_runtime,
                    ),
                    SettingsTab::Ocr => render_tab_ocr(
                        ui,
                        &mut settings,
                        i18n,
                        &download_progress,
                        &download_trigger_tx,
                    ),
                    SettingsTab::TextProcessing => {
                        render_tab_text_processing(ui, &mut settings, i18n)
                    }
                    SettingsTab::ImageProcessing => render_tab_image_processing(
                        ui,
                        ctx,
                        &mut settings,
                        i18n,
                        sample_frame.as_ref(),
                    ),
                    SettingsTab::CustomRules => render_tab_custom_rules(ui, &mut settings, i18n),
                    SettingsTab::Overlay => render_tab_overlay(
                        ui,
                        &mut settings,
                        i18n,
                        &download_progress,
                        &download_trigger_tx,
                        &model_inner,
                        &inpaint_slots,
                    ),
                    SettingsTab::Debugging => {
                        render_tab_debugging(ui, &mut settings, &debug_infos, &ui_cadence, i18n)
                    }
                    SettingsTab::About => render_tab_about(ui, i18n),
                });

                // If any setting was actually modified, notify the main window to sync
                // the child viewports (like overlay) so settings take effect in real-time.
                if *settings != initial_settings {
                    sync_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                    let snapshot = model_inner.lock().clone();
                    crate::user_interface::application::request_child_viewport_repaints(
                        ctx, &snapshot,
                    );
                }

                // Downloads and preview workers request their own repaint. Debugging
                // contains live counters and needs an occasional refresh while open.
                if matches!(active_tab, SettingsTab::Debugging | SettingsTab::Overlay) {
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                }
            });
            show_settings_after_first_frame(ctx);
        },
    );

    SettingsWindowResponse {
        close_clicked: close_flag.load(Ordering::Relaxed),
    }
}

pub fn section_header(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).strong().size(14.0));
    ui.add_space(2.0);
}

pub fn check_file_exists(rel_path: &str) -> bool {
    let valid = |path: &std::path::Path| {
        let min_bytes = if path.extension().and_then(|ext| ext.to_str()) == Some("onnx") {
            1024 * 1024
        } else {
            0
        };
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > min_bytes)
    };
    if valid(std::path::Path::new(rel_path)) {
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if valid(&dir.join(rel_path)) {
                return true;
            }
        }
    }
    false
}
