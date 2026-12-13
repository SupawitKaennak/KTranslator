use std::sync::{mpsc, Arc};

use eframe::egui;
use parking_lot::Mutex;

use crate::{
    adapters::translate::create_translator,
    core::{
        background_result_dispatcher::ResultDispatcher, coordinator::BackgroundCoordinator,
        region_slot_state::AppModel, region_slot_state::SlotRuntimeState,
    },
    infrastructure::settings::{save_settings, Settings},
    user_interface::{
        components::{region_slot_panel::render_slot_item, settings_ui::{show_settings_window, SettingsViewportData}},
        i18n::get_i18n,
        live_frame,
        region_selection_overlay::{RegionOutcome, RegionPicker},
        transparent_overlay_renderer,
    },
};

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

/// Request repaint on all active child viewports (overlay, live frame, popup).
pub(crate) fn request_child_viewport_repaints(ctx: &egui::Context, model: &AppModel) {
    for (i, slot) in model.slots.iter().enumerate() {
        if slot.enabled {
            if slot.show_frame && slot.rect.is_some() {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("frame_live_{i}")));
            }
            if slot.overlay_mode && slot.rect.is_some() {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("frame_overlay_{i}")));
            }
        }
        if slot.popup_open {
            ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("popup_{i}")));
        }
    }
}

/// Capture settings change the pixels a pending worker can return.
fn invalidate_capture_work(model: &mut AppModel, runtimes: &mut [SlotRuntimeState]) {
    for (index, slot) in model.slots.iter_mut().enumerate() {
        slot.language_version = slot.language_version.wrapping_add(1);
        slot.pending_text.clear();
        slot.pending_translation = false;
        slot.next_tick_at_ms = 0;
        slot.stable_hash = 0;
        slot.stable_since_ms = 0;
        if let Some(runtime) = runtimes.get_mut(index) {
            runtime.last_hash = 0;
            runtime.pending_result = None;
            runtime.last_stable_ocr_text.clear();
            runtime.identical_frames_count = 0;
        }
    }
}

pub struct App {
    #[cfg(target_os = "windows")]
    pub(crate) tray: Option<crate::user_interface::tray::Tray>,
    #[cfg(target_os = "windows")]
    pub(crate) overlay_context: egui::Context,
    pub(crate) model: Arc<Mutex<AppModel>>,
    pub(crate) settings: Settings,
    pub(crate) graphics_runtime: crate::user_interface::graphics_backend::GraphicsRuntimeInfo,
    pub(crate) show_settings: bool,
    /// true once when user opens Settings: try to fetch models from API
    pub(crate) settings_fetch_models_pending: bool,
    pub(crate) err_handler: crate::core::usecases::error_handler::ErrorHandler,
    pub(crate) settings_ctrl: crate::core::usecases::settings_controller::SettingsController,

    /// Fullscreen region pick / adjust overlay (one at a time).
    pub(crate) region_session: Option<RegionPicker>,
    pub(crate) region_finish: Arc<Mutex<Option<RegionOutcome>>>,

    pub(crate) services: crate::user_interface::application_services::PipelineServices,

    // Background processing
    pub(crate) coordinator: BackgroundCoordinator,
    pub(crate) slots_runtime: Vec<SlotRuntimeState>,

    /// Available displays for capturing (ID, Label)
    pub(crate) available_screens: Vec<(u32, String)>,

    pub(crate) caches: crate::user_interface::application_services::AppCaches,

    /// Channel to signal error dismissal from the error viewport
    pub(crate) error_dismiss_tx: mpsc::Sender<()>,
    pub(crate) error_dismiss_rx: mpsc::Receiver<()>,

    pub(crate) downloads: crate::user_interface::application_services::DownloadManager,

    /// Shared flag: settings viewport sets this; main window reads it for cross-viewport sync.
    pub(crate) settings_sync_pending: Arc<std::sync::atomic::AtomicBool>,

    pub(crate) settings_save_pending: bool,
    pub(crate) settings_save_state: Arc<crate::user_interface::application_services::SettingsSaveState>,
    pub(crate) last_settings_update_ms: u64,
    pub(crate) reprocess_pending: bool,
    pub(crate) last_reprocess_update_ms: u64,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        crate::user_interface::application_initializer::build_app(cc, settings)
    }

    fn reset_slots_and_caches(
        model: &mut AppModel,
        slots_runtime: &mut [SlotRuntimeState],
        caches: &mut crate::user_interface::application_services::AppCaches,
    ) {
        for slot in &mut model.slots {
            slot.language_version = slot.language_version.wrapping_add(1);
            slot.last_ocr_text.clear();
            slot.last_translation.clear();
            slot.last_ocr_lines.clear();
            slot.displayed_frame_hash = 0;
            slot.last_trans_lines.clear();
            slot.last_yolo_bubbles.clear();
            slot.stable_hash = 0;
            slot.stable_since_ms = 0;
            slot.next_tick_at_ms = 0;
            slot.pending_text.clear();
            slot.pending_translation = false;
        }
        for runtime in slots_runtime {
            runtime.error_streak = 0;
            runtime.last_hash = 0;
            runtime.first_unstable_at = 0;
            runtime.last_stable_ocr_text.clear();
            runtime.identical_frames_count = 0;
            runtime.pending_result = None;
            runtime.last_detected_source_lang = None;
            runtime.persistent_translation.lock().take();
            runtime.persistent_ocr_lines.lock().clear();
            runtime.persistent_trans_lines.lock().clear();
            runtime.recent_translations.clear();
        }
        caches.translation = Arc::new(Mutex::new(indexmap::IndexMap::new()));
        caches.text_translation = Arc::new(Mutex::new(indexmap::IndexMap::new()));
        caches.block_translation = Arc::new(Mutex::new(indexmap::IndexMap::new()));
    }

    fn force_reprocess_all_slots(&mut self) {
        let mut model = self.model.lock();
        Self::reset_slots_and_caches(&mut model, &mut self.slots_runtime, &mut self.caches);
    }

    fn apply_settings_update(&mut self, ctx: &egui::Context, updated: Settings) {
        let current_engine_type =
            crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::get_active_engine_type(
                &updated,
            );
        let old_engine_type =
            crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::get_active_engine_type(
                &self.settings,
            );
        let onnx_config_changed = updated.perf.gpu_backend != self.settings.perf.gpu_backend
            || updated.perf.vram_limit_mb != self.settings.perf.vram_limit_mb
            || updated.perf.worker_threads != self.settings.perf.worker_threads;
        let rebuild_ocr = current_engine_type != old_engine_type
            || onnx_config_changed
            || updated.ppocr_model != self.settings.ppocr_model;
        let rebuild_capture = updated.capture_method != self.settings.capture_method;
        let capture_visibility_changed = updated.hide_from_capture != self.settings.hide_from_capture;
        let theme_changed = updated.dark_mode != self.settings.dark_mode;

        let rules_or_glossary_changed = updated.regex_rules != self.settings.regex_rules
            || updated.glossary_entries != self.settings.glossary_entries
            || updated.translation_history_revision != self.settings.translation_history_revision
            || updated.enable_llm_ocr_correction != self.settings.enable_llm_ocr_correction;
        let cache_limit_changed =
            updated.perf.max_cache_entries != self.settings.perf.max_cache_entries;
        let realtime_changed = updated.realtime != self.settings.realtime;
        let txt_proc_changed = updated.txt_proc != self.settings.txt_proc;
        let img_proc_changed = updated.img_proc != self.settings.img_proc;
        let text_detector_changed = updated.text_detector != self.settings.text_detector;
        let ocr_mode_changed = updated.ocr_mode != self.settings.ocr_mode;
        let smart_merge_changed = updated.smart_merge != self.settings.smart_merge
            || updated.manga_smart_merge != self.settings.manga_smart_merge;
        let overlay_display_changed = updated.overlay_bg_color != self.settings.overlay_bg_color
            || updated.overlay_text_color != self.settings.overlay_text_color
            || updated.overlay_text_outline_enabled != self.settings.overlay_text_outline_enabled
            || updated.overlay_text_outline_color != self.settings.overlay_text_outline_color
            || updated.overlay_text_outline_width != self.settings.overlay_text_outline_width
            || updated.overlay_font_size != self.settings.overlay_font_size
            || updated.overlay_auto_font_size != self.settings.overlay_auto_font_size
            || updated.overlay_follow_text_geometry != self.settings.overlay_follow_text_geometry
            || updated.overlay_keep_source_position != self.settings.overlay_keep_source_position
            || updated.inpaint_mode != self.settings.inpaint_mode
            || updated.overlay_padding != self.settings.overlay_padding
            || updated.overlay_corner_radius != self.settings.overlay_corner_radius
            || updated.overlay_text_align != self.settings.overlay_text_align
            || updated.show_yolo_debug_borders != self.settings.show_yolo_debug_borders;

        let rebuild_trans = updated.translator_config_changed(&self.settings);

        if text_detector_changed || onnx_config_changed {
            self.coordinator.invalidate_detectors();
        }

        self.settings = updated;
        crate::infrastructure::history_recorder::set_recording_enabled(self.settings.history_recording_enabled);
        if theme_changed {
            let mut visuals = if self.settings.dark_mode { egui::Visuals::dark() } else { egui::Visuals::light() };
            visuals.window_corner_radius = 6.0.into();
            visuals.widgets.noninteractive.corner_radius = 6.0.into();
            visuals.widgets.inactive.corner_radius = 6.0.into();
            visuals.widgets.hovered.corner_radius = 6.0.into();
            visuals.widgets.active.corner_radius = 6.0.into();
            visuals.widgets.open.corner_radius = 6.0.into();
            ctx.set_visuals(visuals);
        }
        if capture_visibility_changed {
            #[cfg(target_os = "windows")]
            crate::user_interface::alpha_overlay_presenter::update_capture_visibility(ctx, self.settings.hide_from_capture);
            for (index, runtime) in self.slots_runtime.iter().enumerate() {
                let hwnd = runtime.frame_live_hwnd.load(std::sync::atomic::Ordering::Relaxed);
                if hwnd != 0 {
                    let _ = crate::infrastructure::win32::apply_overlay_attributes(hwnd, self.settings.hide_from_capture);
                }
                // Force the viewport to verify and retry the setting on its next draw.
                ctx.data_mut(|data| {
                    data.remove::<bool>(egui::Id::new(("last_hide", index)));
                    data.remove::<u8>(egui::Id::new(("last_alpha", index)));
                });
            }
            // Re-capture promptly and reject work started before the visibility change.
            if !rebuild_capture { invalidate_capture_work(&mut self.model.lock(), &mut self.slots_runtime); }
        }
        self.settings_save_pending = true;
        self.settings_save_state.mark_changed();
        self.last_settings_update_ms = crate::core::utils::now_ms();

        if cache_limit_changed {
            self.enforce_cache_limits();
        }

        if rebuild_trans {
            self.services.translator = create_translator(&self.settings);
        }
        if rebuild_capture {
            self.services.capture.set_active(false);
            self.services.capture = crate::adapters::capture::capture_adapter_factory::CaptureAdapterFactory::create(self.settings.capture_method);
            // In-flight work belongs to the previous source. Ignore its late
            // results while allowing the existing worker to finish safely.
            invalidate_capture_work(&mut self.model.lock(), &mut self.slots_runtime);
            self.reprocess_pending = true;
            self.last_reprocess_update_ms = crate::core::utils::now_ms();
        }
        if realtime_changed
            || txt_proc_changed
            || img_proc_changed
            || text_detector_changed
            || ocr_mode_changed
            || smart_merge_changed
            || rules_or_glossary_changed
            || rebuild_trans
        {
            self.reprocess_pending = true;
            self.last_reprocess_update_ms = crate::core::utils::now_ms();
        }

        if rebuild_ocr {
            let (new_engine, err_opt) =
                crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::create_engine(
                    &self.settings,
                );
            self.services.ocr_engine = new_engine;
            if let Some(err) = err_opt {
                self.err_handler.report_simple(err);
            }
        }

        if rebuild_ocr || text_detector_changed {
            self.force_reprocess_all_slots();
        }

        if overlay_display_changed || img_proc_changed || text_detector_changed {
            let snapshot = self.model.lock().clone();
            request_child_viewport_repaints(ctx, &snapshot);
        }

        ctx.request_repaint();
    }

    fn ui_popups(&mut self, ctx: &egui::Context) {
        let snapshot = { self.model.lock().clone() };
        for (i, slot) in snapshot.slots.iter().enumerate() {
            if !slot.popup_open {
                crate::user_interface::viewport_visibility::reset(ctx, egui::Id::new(("popup_first_frame", i)));
                continue;
            }
            transparent_overlay_renderer::render_popup_viewport(ctx, i, &self.model, self.settings.ui_language);
        }
    }

    fn ui_frames(&mut self, ctx: &egui::Context) {
        let snapshot = { self.model.lock().clone() };
        #[cfg(target_os = "windows")]
        {
            let active = snapshot.slots.iter().enumerate()
                .filter(|(_, slot)| slot.enabled && slot.overlay_mode && slot.rect.is_some())
                .map(|(index, _)| egui::ViewportId::from_hash_of(format!("frame_overlay_{index}")))
                .collect();
            crate::user_interface::alpha_overlay_presenter::retain(ctx, &active);
            let active_frames = snapshot.slots.iter().enumerate()
                .filter(|(_, slot)| crate::user_interface::graphics_backend::needs_native_frame_glass(self.graphics_runtime.actual) && slot.enabled && slot.show_frame && slot.rect.is_some())
                .map(|(index, _)| egui::ViewportId::from_hash_of(format!("frame_live_{index}")))
                .collect();
            crate::user_interface::native_frame_glass::retain(ctx, &active_frames);
        }
        for (i, slot) in snapshot.slots.iter().enumerate() {
            if !slot.enabled {
                if let Some(runtime) = self.slots_runtime.get(i) {
                    if runtime.overlay_hwnd.swap(0, std::sync::atomic::Ordering::Relaxed) != 0 {
                        let id = egui::ViewportId::from_hash_of(format!("frame_overlay_{i}"));
                        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Close);
                        ctx.data_mut(|data| data.remove::<bool>(egui::Id::new(("overlay_first_frame", i))));
                    }
                }
                continue;
            }
            if self.slots_runtime.len() <= i {
                self.slots_runtime.push(SlotRuntimeState::new());
            }

            transparent_overlay_renderer::render_overlay_viewport(
                ctx,
                i,
                &self.model,
                &self.slots_runtime[i],
                &self.settings,
                &self.services.platform,
            );

            live_frame::render_live_frame_viewport(
                ctx,
                i,
                &self.model,
                &self.slots_runtime[i],
                &self.settings,
                &self.services.platform,
                crate::user_interface::graphics_backend::needs_native_frame_glass(self.graphics_runtime.actual),
                crate::user_interface::graphics_backend::needs_native_frame_border(self.graphics_runtime.actual),
            );
        }
    }

    // -----------------------------------------------------------------------
    // Background processing: capture → compare → OCR+Translate (if changed)
    // -----------------------------------------------------------------------

    fn tick_downloads(&mut self, ctx: &egui::Context) {
        // 1b. Handle Download Triggers
        while let Ok(request) = self.downloads.trigger_rx.try_recv() {
            {
                let mut model = self.model.lock();
                if model.download_progress.is_downloading {
                    tracing::warn!("Ignoring model download request while another download is active");
                    continue;
                }
                model.download_progress = crate::core::types::DownloadProgress {
                    current_file: "Preparing model download".to_string(),
                    progress: 0.0,
                    is_downloading: true,
                    error: None,
                };
            }
            let actual_tx = self.downloads.progress_tx.clone();
            let ctx_clone = ctx.clone();
            // DROPPING THE CURRENT ENGINE TO RELEASE FILE LOCKS!
            // If the user clicks Reinstall, the current engine might be locking the .onnx files.
            // By replacing it with WindowsOcr, the old engine's Arc drops and ONNX Runtime releases the file handles.
            if matches!(request, crate::user_interface::application_services::ModelDownloadRequest::MangaOcr | crate::user_interface::application_services::ModelDownloadRequest::Paddle(_)) {
                self.services.ocr_engine = std::sync::Arc::new(crate::adapters::ocr::windows_native_ocr_adapter::WindowsOcr::new());
                self.force_reprocess_all_slots();
            }
            // Also idle the pipeline slots just in case they were holding any references
            for slot in &mut self.slots_runtime {
                slot.status = "Idle".to_string();
            }
            
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().unwrap();
                rt.block_on(async move {
                    let (proxy_tx, mut proxy_rx) = tokio::sync::mpsc::unbounded_channel::<crate::core::types::DownloadProgress>();
                    
                    // Relay task to wake up UI when progress updates
                    let proxy_handle = tokio::spawn(async move {
                        while let Some(msg) = proxy_rx.recv().await {
                            let _ = actual_tx.send(msg);
                            ctx_clone.request_repaint_of(egui::ViewportId::ROOT);
                        }
                    });

                    let result = match request {
                        crate::user_interface::application_services::ModelDownloadRequest::MangaOcr => {
                            crate::infrastructure::asset_download_manager::download_models(proxy_tx.clone(), true).await
                        }
                        crate::user_interface::application_services::ModelDownloadRequest::Paddle(ppocr_suite) => {
                            crate::infrastructure::asset_download_manager::download_ppocr_models(proxy_tx.clone(), true, ppocr_suite).await
                        }
                        crate::user_interface::application_services::ModelDownloadRequest::BubbleYolo => {
                            crate::infrastructure::asset_download_manager::download_bubble_yolo_model(proxy_tx.clone(), true).await
                        }
                        crate::user_interface::application_services::ModelDownloadRequest::Inpaint => {
                            crate::infrastructure::asset_download_manager::download_inpaint_model(proxy_tx.clone()).await
                        }
                    };
                    if let Err(err) = result {
                        let _ = proxy_tx.send(crate::core::types::DownloadProgress {
                            current_file: "Model download failed".to_string(),
                            progress: 0.0,
                            is_downloading: false,
                            error: Some(format!("{err:#}")),
                        });
                    }
                    drop(proxy_tx);

                    // Wait for the proxy task to process all pending messages before dropping the runtime
                    let _ = proxy_handle.await;
                });
            });
        }

        // 1c. Handle Download Progress
        while let Ok(prog) = self.downloads.progress_rx.try_recv() {
            let was_downloading = self.model.lock().download_progress.is_downloading;
            self.model.lock().download_progress = prog.clone();
            ctx.request_repaint(); // Wake up UI to show progress

            // If download just finished successfully, reload the engine
            if was_downloading && !prog.is_downloading {
                let factory_type =
                    crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::get_active_engine_type(
                        &self.settings,
                    );
                if factory_type == crate::infrastructure::settings::OcrEngineType::MangaOCR
                    || factory_type == crate::infrastructure::settings::OcrEngineType::BuiltinPaddle
                {
                    let (new_engine, err_opt) =
                        crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::create_engine(
                            &self.settings,
                        );
                    self.services.ocr_engine = new_engine;
                    if let Some(err) = err_opt {
                        self.err_handler.report_simple(err);
                    } else if prog.error.is_none() {
                        tracing::info!("{:?} reloaded successfully after download.", factory_type);
                    }
                }
                self.coordinator.invalidate_detectors();
                self.force_reprocess_all_slots();
            }

            ctx.request_repaint();
        }

    }

    fn tick_background(&mut self, ctx: &egui::Context) -> bool {
        // 1. Process pending signals from popups/error window
        while self.error_dismiss_rx.try_recv().is_ok() {
            self.err_handler.clear_all();
        }

        self.tick_downloads(ctx);

        // 1. Delegate background logic to coordinator (Process Results FIRST)
        let processed_any = ResultDispatcher::process_results(
            &self.coordinator.bg_rx,
            &self.model,
            &mut self.slots_runtime,
            &self.err_handler,
            &self.settings,
        );

        if processed_any {
            ctx.request_repaint(); // Wake up main window immediately to start fade animation
        }

        // Do not run OCR with the temporary Windows engine while a model is
        // being replaced; restore the selected engine when the download ends.
        let downloading_models = self.model.lock().download_progress.is_downloading;
        if !downloading_models {
            self.coordinator.tick(
                &self.model,
                &mut self.slots_runtime,
                &self.services.capture,
                &self.services.ocr_engine,
                &self.services.translator,
                &self.caches.translation,
                &self.caches.text_translation,
                &self.caches.block_translation,
                &self.settings,
                &self.services.platform,
                ctx.clone(),
            );
        }
        processed_any
    }

    fn ui_settings(&mut self, ctx: &egui::Context) -> bool {
        if !self.show_settings {
            return false;
        }

        let settings_arc = self.settings_ctrl.begin_edit(&self.settings);

        let cache_counts = (
            self.caches.translation.lock().len(),
            self.caches
                .text_translation
                .lock()
                .len()
                .saturating_add(self.caches.block_translation.lock().len()),
        );
        let resp = show_settings_window(
            ctx,
            settings_arc.clone(),
            &self.settings_ctrl,
            self.model.clone(),
            self.downloads.trigger_tx.clone(),
            SettingsViewportData { slots_runtime: &self.slots_runtime, cache_counts, graphics_runtime: self.graphics_runtime.clone() },
            self.settings_sync_pending.clone(),
        );

        let updated = settings_arc.lock().clone();
        let mut settings_changed = false;
        if updated != self.settings {
            settings_changed = true;
            self.apply_settings_update(ctx, updated);
        }

        let close_requested = ctx
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("settings_close_requested")))
            .unwrap_or(false);

        if resp.close_clicked || close_requested {
            self.show_settings = false;
            self.settings_ctrl.end_edit();
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("settings_viewport"),
                egui::ViewportCommand::Close,
            );
            ctx.request_repaint();
        }

        settings_changed
            || self
                .settings_sync_pending
                .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    fn ui_error_popup(&mut self, ctx: &egui::Context) {
        if !self.err_handler.has_errors() {
            crate::user_interface::viewport_visibility::reset(ctx, egui::Id::new("error_first_frame"));
            return;
        }

        let viewport_id = egui::ViewportId::from_hash_of("error_popup");
        let i18n = get_i18n(self.settings.ui_language);
        let tx = self.error_dismiss_tx.clone();
        let errors: Vec<String> = self
            .err_handler
            .get_all_errors()
            .into_iter()
            .map(|e| e.message)
            .collect();

        ctx.show_viewport_deferred(
            viewport_id,
            egui::ViewportBuilder::default()
                .with_title(i18n.tr("KTranslator - Error Report", "KTranslator - รายงานข้อผิดพลาด"))
                .with_inner_size([450.0, 220.0])
                .with_visible(false)
                .with_always_on_top()
                .with_decorations(true)
                .with_resizable(false),
            move |ctx, _| {
                #[cfg(target_os = "windows")]
                crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
                if ctx.input(|i| i.viewport().close_requested()) {
                    let _ = tx.send(());
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }

                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(10.0);
                        ui.heading(
                            egui::RichText::new(i18n.tr("[!] System Error", "[!] ข้อผิดพลาดของระบบ"))
                                .color(egui::Color32::from_rgb(255, 80, 80))
                                .strong(),
                        );
                        ui.add_space(10.0);

                        egui::ScrollArea::vertical()
                            .max_height(120.0)
                            .show(ui, |ui| {
                                for err in &errors {
                                    ui.label(egui::RichText::new(i18n.error(err)).size(14.0));
                                    ui.add_space(4.0);
                                }
                            });

                        ui.add_space(15.0);
                        if ui
                            .button(egui::RichText::new(i18n.tr(" Dismiss All Errors ", " ปิดข้อความผิดพลาดทั้งหมด ")).size(16.0))
                            .clicked()
                        {
                            let _ = tx.send(());
                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                    });
                });
                crate::user_interface::viewport_visibility::show_after_first_frame(ctx, egui::Id::new("error_first_frame"));
            },
        );
    }

    /// Enforces cache size limits by removing oldest entries if cache exceeds max_cache_entries
    fn enforce_cache_limits(&self) {
        let max_entries = self.settings.perf.max_cache_entries;

        // Trim translation cache
        {
            let mut cache = self.caches.translation.lock();
            if cache.len() > max_entries {
                let to_remove = cache.len() - max_entries;
                cache.drain(..to_remove);
                tracing::info!(
                    "Trimmed translation cache: removed {} oldest entries",
                    to_remove
                );
            }
        }

        // Trim text translation cache
        {
            let mut cache = self.caches.text_translation.lock();
            if cache.len() > max_entries {
                let to_remove = cache.len() - max_entries;
                cache.drain(..to_remove);
                tracing::info!("Trimmed text cache: removed {} oldest entries", to_remove);
            }
        }

        // Trim per-block translation cache
        {
            let mut cache = self.caches.block_translation.lock();
            if cache.len() > max_entries {
                let to_remove = cache.len() - max_entries;
                cache.drain(..to_remove);
                tracing::info!("Trimmed block cache: removed {} oldest entries", to_remove);
            }
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "windows")]
        let settings_visibility = if let Some(tray) = &mut self.tray {
            let was_hidden = tray.is_hidden();
            let thai = get_i18n(self.settings.ui_language).tr("English", "Thai") == "Thai";
            tray.update(ctx, thai);
            (tray.is_hidden() != was_hidden).then_some(!tray.is_hidden())
        } else {
            None
        };
        #[cfg(target_os = "windows")]
        crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
        if self.settings_save_pending {
            let now = crate::core::utils::now_ms();
            if now.saturating_sub(self.last_settings_update_ms) > 1000 {
                self.settings_save_pending = false;
                let settings_clone = self.settings.clone();
                let save_state = self.settings_save_state.clone();
                let revision = save_state.revision();
                let errors = self.err_handler.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    if let Err(e) = save_state.save_if_current(revision, || save_settings(&settings_clone)) {
                        errors.report_simple(format!("Failed to save settings: {e:#}"));
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }

        if self.reprocess_pending {
            let now = crate::core::utils::now_ms();
            if now.saturating_sub(self.last_reprocess_update_ms) > 500 {
                self.reprocess_pending = false;
                self.force_reprocess_all_slots();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        let i18n = get_i18n(self.settings.ui_language);
        let processed_any = self.tick_background(ctx);
        self.ui_error_popup(ctx);

        // Apply capture exclusion to main window and settings window if they are open
        let main_title = "KTranslator";
        if let Some(hwnd) = self.services.platform.find_window_by_title(main_title) {
            self.services.platform.set_window_capture_exclusion(hwnd, self.settings.hide_from_capture);
        }
        let settings_title = format!("KTranslator - {}", i18n.settings);
        if let Some(hwnd) = self.services.platform.find_window_by_title(&settings_title) {
            self.services.platform.set_window_capture_exclusion(hwnd, self.settings.hide_from_capture);
        }

        // Track if user interacted with UI to trigger a child sync (e.g. clicked Clear Cache)
        let ui_interacted = ctx.is_using_pointer() || ctx.wants_keyboard_input() || ctx.input(|i| i.pointer.any_click());
        let settings_sync_pending = self
            .settings_sync_pending
            .load(std::sync::atomic::Ordering::Relaxed);
        let should_sync_children = processed_any || ui_interacted || settings_sync_pending;

        if let Some(out) = self.region_finish.lock().take() {
            match out {
                RegionOutcome::Done { slot, rect } => {
                    if let Some(s) = self.model.lock().slots.get_mut(slot) {
                        s.rect = Some(rect);
                    }
                }
                RegionOutcome::Cancelled => {}
                RegionOutcome::Error(error) => { self.err_handler.report_simple(error); }
            }
            self.region_session = None;
        }

        let mut required_height: f32 = 0.0;
        let mut required_width: f32 = 520.0;

        egui::TopBottomPanel::top("top_bar")
            .frame(egui::Frame::side_top_panel(ctx.style().as_ref()).inner_margin(8.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("KTranslator");
                    ui.add_space(12.0);

                    let mut model = self.model.lock();
                    let running = &mut model.running;

                    let (btn_text, btn_color) = if *running {
                        (i18n.stop_capture, egui::Color32::from_rgb(200, 50, 50))
                    } else {
                        (i18n.start_capture, egui::Color32::from_rgb(50, 150, 50))
                    };

                    let button = egui::Button::new(
                        egui::RichText::new(btn_text)
                            .color(egui::Color32::WHITE)
                            .strong(),
                    )
                    .fill(btn_color)
                    .min_size(egui::vec2(100.0, 24.0));

                    if ui.add(button).clicked() {
                        *running = !*running;
                        self.services.capture.set_active(*running);
                        if *running {
                            // Reset all timers to trigger immediately when starting manually
                            for slot in &mut model.slots {
                                slot.next_tick_at_ms = 0;
                            }
                            for runtime in &mut self.slots_runtime {
                                runtime.error_streak = 0;
                            }
                            // Also clear errors when manually starting
                            self.err_handler.clear_all();
                        } else {
                            // In-flight native OCR/network calls may still finish. Invalidate
                            // their results while keeping the slot occupied until they exit.
                            for slot in &mut model.slots {
                                slot.language_version = slot.language_version.wrapping_add(1);
                                slot.pending_text.clear();
                                slot.pending_translation = false;
                            }
                        }
                    }

                    ui.add_space(8.0);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme_icon = if self.settings.dark_mode {
                            "🌙"
                        } else {
                            "🔆"
                        };
                        if ui
                            .button(theme_icon)
                            .on_hover_text(i18n.toggle_dark_mode)
                            .clicked()
                        {
                            self.settings.dark_mode = !self.settings.dark_mode;
                            if let Some(edit_arc) = &self.settings_ctrl.settings_edit {
                                edit_arc.lock().dark_mode = self.settings.dark_mode;
                            }
                            let mut visuals = if self.settings.dark_mode {
                                egui::Visuals::dark()
                            } else {
                                egui::Visuals::light()
                            };
                            // Re-apply common rounding
                            visuals.window_corner_radius = 6.0.into();
                            visuals.widgets.noninteractive.corner_radius = 6.0.into();
                            visuals.widgets.inactive.corner_radius = 6.0.into();
                            visuals.widgets.hovered.corner_radius = 6.0.into();
                            visuals.widgets.active.corner_radius = 6.0.into();
                            visuals.widgets.open.corner_radius = 6.0.into();
                            ctx.set_visuals(visuals);
                            self.settings_sync_pending
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            self.settings_save_pending = true;
                            self.settings_save_state.mark_changed();
                            self.last_settings_update_ms = crate::core::utils::now_ms();
                        }

                        if ui
                            .button("⚙")
                            .on_hover_text(i18n.open_settings_desc)
                            .clicked()
                        {
                            // Clear any leftover "poison pill" close requests from a previous session
                            ctx.data_mut(|d| {
                                d.remove_temp::<bool>(egui::Id::new("settings_close_requested"))
                            });
                            crate::user_interface::components::settings_ui::prepare_settings_window(ctx);
                            self.show_settings = true;
                            self.settings_fetch_models_pending = true;
                            let _ = self.settings_ctrl.begin_edit(&self.settings);
                        }

                        if ui
                            .button("🔄")
                            .on_hover_text(i18n.clear_cache_desc)
                            .clicked()
                        {
                            Self::reset_slots_and_caches(
                                &mut model,
                                &mut self.slots_runtime,
                                &mut self.caches,
                            );
                            self.settings_ctrl.reset_models_cache();
                        }
                    });
                });
                required_height += ui.min_size().y;
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let slot_count = self.model.lock().slots.len();

            let mut remove_idx = None;
            let content_resp = ui.vertical(|ui| {
                for i in 0..slot_count {
                    let mut model = self.model.lock();
                    let resp = render_slot_item(
                        ui,
                        i,
                        &mut model,
                        &self.slots_runtime[i],
                        &self.available_screens,
                        self.settings.ui_language,
                    );
                    if resp.should_remove {
                        remove_idx = Some(i);
                    }
                    if resp.do_crop && self.region_session.is_none() {
                        let display_id = model.slots[i].display_id;
                        drop(model);
                        *self.region_finish.lock() = None;
                        match RegionPicker::start(i, display_id, ui.ctx().clone(), self.region_finish.clone()) {
                            Ok(picker) => {
                                self.region_session = Some(picker);
                            }
                            Err(error) => { self.err_handler.report_simple(format!("{error:#}")); }
                        }
                    }
                    ui.add_space(8.0);
                }

                ui.add_space(8.0);
                if ui.button(format!("➕ {}", i18n.add_region)).clicked() {
                    let mut model = self.model.lock();
                    model.add_slot();
                    self.slots_runtime.push(SlotRuntimeState::new());
                }

                ui.add_space(8.0);
                ui.separator();
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(i18n.tip_borderless).small().weak());
                });
            });

            required_height += content_resp.response.rect.height();
            // Pin the width to prevent the feedback loop growth bug
            required_width = 560.0;
            // Add padding for the window bottom
            required_height += 40.0;

            if let Some(idx) = remove_idx {
                self.region_session = None;
                self.region_finish.lock().take();
                let mut model = self.model.lock();
                model.slots.remove(idx);
                if idx < self.slots_runtime.len() {
                    self.slots_runtime.remove(idx);
                }

                // Re-align Region IDs so they match array index
                for (i, slot) in model.slots.iter_mut().enumerate() {
                    slot.id.0 = i;
                }
            }
        });



        let settings_changed = self.ui_settings(ctx);
        #[cfg(target_os = "windows")]
        if self.show_settings {
            if let Some(visible) = settings_visibility {
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::from_hash_of("settings_viewport"),
                    egui::ViewportCommand::Visible(visible),
                );
            }
        }
        // Only address the settings viewport after it has been declared for
        // this frame. Waking a closed viewport from a worker can create a
        // default, visible native window in egui while a sibling is rendering.
        if self.show_settings {
            ctx.request_repaint_of(egui::ViewportId::from_hash_of("settings_viewport"));
        }
        self.ui_popups(ctx);
        self.ui_frames(ctx);

        if settings_changed {
            let snapshot = self.model.lock().clone();
            request_child_viewport_repaints(ctx, &snapshot);
        }

        let mut min_wait_ms = u64::MAX;
        if self.model.lock().running && self.coordinator.has_capacity(&self.settings) {
            let now = crate::core::utils::now_ms();
            let m = self.model.lock();
            for (i, slot) in m.slots.iter().enumerate() {
                if slot.enabled && slot.rect.is_some() && !self.slots_runtime[i].busy
                    && slot.next_tick_at_ms != u64::MAX {
                    let wait = slot.next_tick_at_ms.saturating_sub(now);
                    min_wait_ms = min_wait_ms.min(wait);
                }
            }
        }

        if min_wait_ms != u64::MAX {
            ctx.request_repaint_after(std::time::Duration::from_millis(min_wait_ms.max(5)));
        }

        // Keep polling while any slot has a background task running or if a download is active.
        // Without this, eframe may sleep and never call update() to collect results.
        let is_downloading = self.model.lock().download_progress.is_downloading;
        let any_slot_busy = self.slots_runtime.iter().any(|r| r.busy);
        if any_slot_busy || is_downloading {
            // Workers and downloads request repaint on progress/completion; this
            // timer is only a safety fallback if a wakeup is missed.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        
        // Sync active child viewports only when their visual state might have changed.
        // This avoids spamming wgpu with 144+ repaint requests per second unnecessarily,
        // which was causing severe lock contention, stuttering, and eventual GPU deadlocks.
        if should_sync_children {
            let m = self.model.lock();
            for (i, slot) in m.slots.iter().enumerate() {
                if slot.enabled {
                    if slot.show_frame && slot.rect.is_some() {
                        ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("frame_live_{}", i)));
                    }
                    if slot.overlay_mode && slot.rect.is_some() {
                        ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("frame_overlay_{}", i)));
                    }
                }
                if slot.popup_open {
                    ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!("popup_{}", i)));
                }
            }
        }
        crate::user_interface::viewport_visibility::show_after_first_frame(ctx, egui::Id::new("main_first_frame"));
    }

    fn on_exit(&mut self) {
        if let Err(error) = crate::infrastructure::history_recorder::shutdown() {
            tracing::error!("Failed to finish writing translation history: {error:#}");
        }
        #[cfg(target_os = "windows")]
        crate::user_interface::alpha_overlay_presenter::shutdown(&self.overlay_context);
        if self.settings_save_state.needs_save() {
            let revision = self.settings_save_state.revision();
            if let Err(error) = self.settings_save_state.save_if_current(revision, || save_settings(&self.settings)) {
                tracing::error!("Failed to save settings on exit: {error:#}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_interface::application_services::AppCaches;

    #[test]
    fn capture_setting_change_invalidates_pending_work_and_schedules_capture() {
        let mut model = AppModel::new_default();
        model.slots[0].next_tick_at_ms = u64::MAX;
        model.slots[0].pending_text = "old".into();
        model.slots[0].pending_translation = true;
        model.slots[0].stable_hash = 42;
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].last_hash = 42;
        runtime[0].last_stable_ocr_text = "old".into();
        runtime[0].identical_frames_count = 4;
        runtime[0].pending_result = Some(crate::core::region_slot_state::PendingStableResult {
            ocr_text: "old".into(), translated: "old".into(), frame_hash: 42,
            ocr_lines: Vec::new(), trans_lines: Vec::new(), yolo_bubbles: Vec::new(), detected_source_lang: None,
        });
        invalidate_capture_work(&mut model, &mut runtime);
        assert_eq!(model.slots[0].language_version, 1);
        assert_eq!(model.slots[0].next_tick_at_ms, 0);
        assert!(model.slots[0].pending_text.is_empty());
        assert!(!model.slots[0].pending_translation);
        assert_eq!(model.slots[0].stable_hash, 0);
        assert_eq!(runtime[0].last_hash, 0);
        assert!(runtime[0].last_stable_ocr_text.is_empty());
        assert_eq!(runtime[0].identical_frames_count, 0);
        assert!(runtime[0].pending_result.is_none());
    }

    #[test]
    fn reprocess_invalidates_old_work_and_detaches_its_caches() {
        let mut model = AppModel::new_default();
        model.slots[0].last_translation = "old translation".into();
        let mut runtime = vec![SlotRuntimeState::new()];
        runtime[0].busy = true;
        runtime[0].active_version = Some(0);
        let mut caches = AppCaches {
            translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
            text_translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
            block_translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
        };
        let old_cache = caches.block_translation.clone();
        App::reset_slots_and_caches(&mut model, &mut runtime, &mut caches);
        assert_eq!(model.slots[0].language_version, 1);
        assert!(model.slots[0].last_translation.is_empty());
        assert!(runtime[0].busy);
        old_cache.lock().insert((42, None, "en".into()), "old".into());
        assert!(caches.block_translation.lock().is_empty());
    }
}
