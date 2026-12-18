use eframe::egui;
use parking_lot::Mutex;
use std::sync::{Arc, mpsc};

use crate::{
    adapters::{
        capture::capture_adapter_factory::CaptureAdapterFactory, translate::create_translator,
    },
    core::{
        coordinator::BackgroundCoordinator,
        region_slot_state::{AppModel, SlotRuntimeState},
    },
    infrastructure::{
        platform::{self, PlatformServices},
        settings::Settings,
    },
    user_interface::{
        application::App,
        application_services::{AppCaches, DownloadManager, PipelineServices},
        font_loader_setup,
    },
};

pub fn build_app(cc: &eframe::CreationContext<'_>, settings: Settings) -> App {
    crate::infrastructure::history_recorder::set_recording_enabled(
        settings.history_recording_enabled,
    );
    #[cfg(target_os = "windows")]
    if let Some(render_state) = &cc.wgpu_render_state {
        crate::user_interface::alpha_overlay_presenter::install_gpu_poller(
            &cc.egui_ctx,
            render_state.device.clone(),
        );
        crate::user_interface::alpha_overlay_presenter::set_gpu_poll_interval(
            &cc.egui_ctx,
            settings.realtime.overlay_gpu_poll_ms,
        );
    }
    // ── Font setup: multi-script support ─────────────────────────────
    // egui's default fonts cover Latin, Cyrillic, and Greek.
    // We add the following fallbacks so every translated script renders:
    //   • Thai          → NotoSansThai (embedded, guaranteed)
    //   • CJK           → Microsoft YaHei / MS Gothic / Malgun Gothic (Windows system)
    //   • Arabic/Hebrew → Arial / Tahoma (Windows system)
    //   • Devanagari    → Nirmala UI / Mangal (Windows system)
    font_loader_setup::setup_fonts(&cc.egui_ctx);

    let graphics_runtime =
        crate::user_interface::graphics_backend::GraphicsRuntimeInfo::from_context(
            cc,
            settings.perf.graphics_backend,
        );
    if let (Some(backend), Some(adapter)) =
        (graphics_runtime.actual, &graphics_runtime.adapter_name)
    {
        tracing::info!(?backend, %adapter, "Graphics renderer initialized");
    }
    let platform: Arc<dyn PlatformServices> = Arc::from(platform::create_platform());
    platform.boost_process_priority();

    let translator = create_translator(&settings);

    let (err_tx, err_rx) = mpsc::channel();

    if settings.dark_mode {
        let mut visuals = egui::Visuals::dark();
        visuals.window_corner_radius = 6.0.into();
        visuals.widgets.noninteractive.corner_radius = 6.0.into();
        visuals.widgets.inactive.corner_radius = 6.0.into();
        visuals.widgets.hovered.corner_radius = 6.0.into();
        visuals.widgets.active.corner_radius = 6.0.into();
        visuals.widgets.open.corner_radius = 6.0.into();
        cc.egui_ctx.set_visuals(visuals);
    } else {
        let mut visuals = egui::Visuals::light();
        visuals.window_corner_radius = 6.0.into();
        visuals.widgets.noninteractive.corner_radius = 6.0.into();
        visuals.widgets.inactive.corner_radius = 6.0.into();
        visuals.widgets.hovered.corner_radius = 6.0.into();
        visuals.widgets.active.corner_radius = 6.0.into();
        visuals.widgets.open.corner_radius = 6.0.into();
        cc.egui_ctx.set_visuals(visuals);
    }

    let coordinator = BackgroundCoordinator::new(
        Arc::new(|settings| {
            if settings.text_detector == crate::core::settings::TextDetectorMode::ComicTextBubble {
                return Arc::new(
                    crate::adapters::ocr::comic_text_detector_adapter::ComicTextDetector::new(
                        settings.perf.gpu_backend,
                        settings.perf.vram_limit_mb,
                        settings.perf.worker_threads,
                    ),
                ) as Arc<dyn crate::core::ports::BubbleDetector>;
            }
            Arc::new(
                crate::adapters::ocr::yolo_bubble_detector_adapter::YoloBubbleDetector::new(
                    settings.perf.gpu_backend,
                    settings.perf.vram_limit_mb,
                    settings.perf.worker_threads,
                    settings.bubble_yolo_model,
                ),
            )
        }),
        Arc::new(crate::infrastructure::history_service::SharedTranslationHistory),
    );

    let err_handler = crate::core::usecases::error_handler::ErrorHandler::new();
    let (ocr_engine, _) =
        crate::adapters::ocr::ocr_adapter_factory::OcrAdapterFactory::create_engine(&settings);

    let (dt_tx, dt_rx) = std::sync::mpsc::channel();
    let (dp_tx, dp_rx) = tokio::sync::mpsc::unbounded_channel();

    let caches = AppCaches {
        translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
        text_translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
        block_translation: Arc::new(Mutex::new(indexmap::IndexMap::new())),
    };

    let downloads = DownloadManager {
        trigger_tx: dt_tx,
        trigger_rx: dt_rx,
        progress_tx: dp_tx,
        progress_rx: dp_rx,
    };

    let services = PipelineServices {
        capture: CaptureAdapterFactory::create(settings.capture_method),
        platform: platform.clone(),
        ocr_engine,
        translator,
    };

    App {
        #[cfg(target_os = "windows")]
        tray: match crate::user_interface::tray::Tray::new(cc) {
            Ok(tray) => Some(tray),
            Err(error) => {
                tracing::warn!(
                    ?error,
                    "System tray unavailable; normal minimization remains enabled"
                );
                None
            }
        },
        #[cfg(target_os = "windows")]
        overlay_context: cc.egui_ctx.clone(),
        model: Arc::new(Mutex::new(AppModel::new_default())),
        settings,
        graphics_runtime,
        show_settings: false,
        settings_fetch_models_pending: false,
        err_handler,
        settings_ctrl: crate::core::usecases::settings_controller::SettingsController::new(),
        region_session: None,
        region_finish: Arc::new(Mutex::new(None)),
        services,
        coordinator,
        wake: crate::user_interface::repaint::callback(cc.egui_ctx.clone()),
        slots_runtime: vec![SlotRuntimeState::new()],
        ui_cadence: Default::default(),
        available_screens: screenshots::Screen::all()
            .unwrap_or_default()
            .into_iter()
            .map(|s| {
                let w = s.display_info.width;
                let h = s.display_info.height;
                let label = if s.display_info.is_primary {
                    format!("Primary {}x{} (Screen {})", w, h, s.display_info.id)
                } else {
                    format!("{}x{} (Screen {})", w, h, s.display_info.id)
                };
                (s.display_info.id, label)
            })
            .collect(),
        caches,
        error_dismiss_tx: err_tx,
        error_dismiss_rx: err_rx,
        downloads,
        settings_sync_pending: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        settings_save_pending: false,
        settings_save_state: Arc::new(
            crate::user_interface::application_services::SettingsSaveState::default(),
        ),
        last_settings_update_ms: 0,
        reprocess_pending: false,
        last_reprocess_update_ms: 0,
    }
}
