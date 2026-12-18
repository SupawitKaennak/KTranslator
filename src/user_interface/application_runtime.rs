use eframe::egui;

use super::application::App;
use crate::core::background_result_dispatcher::ResultDispatcher;

fn download_uses_ocr_engine(kind: crate::core::types::DownloadKind) -> bool {
    matches!(
        kind,
        crate::core::types::DownloadKind::MangaOcr | crate::core::types::DownloadKind::Paddle(_)
    )
}

fn download_uses_detector(kind: crate::core::types::DownloadKind) -> bool {
    matches!(
        kind,
        crate::core::types::DownloadKind::BubbleYolo(_)
            | crate::core::types::DownloadKind::ComicTextBubble
    )
}

impl App {
    fn tick_downloads(&mut self, ctx: &egui::Context) {
        // 1b. Handle Download Triggers
        while let Ok(request) = self.downloads.trigger_rx.try_recv() {
            {
                let mut model = self.model.lock();
                if model.download_progress.is_downloading {
                    tracing::warn!(
                        "Ignoring model download request while another download is active"
                    );
                    continue;
                }
                model.download_progress = crate::core::types::DownloadProgress {
                    current_file: "Preparing model download".to_string(),
                    progress: 0.0,
                    is_downloading: true,
                    error: None,
                    kind: Some(request),
                };
            }
            let actual_tx = self.downloads.progress_tx.clone();
            let ctx_clone = ctx.clone();
            // DROPPING THE CURRENT ENGINE TO RELEASE FILE LOCKS!
            // If the user clicks Reinstall, the current engine might be locking the .onnx files.
            // By replacing it with WindowsOcr, the old engine's Arc drops and ONNX Runtime releases the file handles.
            if download_uses_ocr_engine(request) {
                self.services.ocr_engine = std::sync::Arc::new(
                    crate::adapters::ocr::windows_native_ocr_adapter::WindowsOcr::new(),
                );
                self.force_reprocess_all_slots();
            }
            if download_uses_detector(request) {
                self.coordinator.invalidate_detectors();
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
                        while let Some(mut msg) = proxy_rx.recv().await {
                            msg.kind = Some(request);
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
                        crate::user_interface::application_services::ModelDownloadRequest::BubbleYolo(model) => {
                            crate::infrastructure::asset_download_manager::download_bubble_yolo_model(proxy_tx.clone(), true, model).await
                        }
                        crate::user_interface::application_services::ModelDownloadRequest::ComicTextBubble => {
                            crate::infrastructure::asset_download_manager::download_comic_text_model(proxy_tx.clone()).await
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
                            kind: Some(request),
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
                let ocr_download = prog.kind.is_some_and(download_uses_ocr_engine);
                if ocr_download {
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
                if prog.kind.is_some_and(download_uses_detector) && prog.error.is_none() {
                    self.coordinator.invalidate_detectors();
                }
                if ocr_download || prog.error.is_none() {
                    self.force_reprocess_all_slots();
                }
            }

            ctx.request_repaint();
        }
    }

    pub(super) fn tick_background(&mut self, ctx: &egui::Context) -> bool {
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
                self.wake.clone(),
            );
        }
        processed_any
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;
    use crate::core::types::DownloadKind;
    #[test]
    fn downloading_comic_detector_does_not_reload_paddle_or_manga() {
        assert!(download_uses_detector(DownloadKind::ComicTextBubble));
        assert!(!download_uses_ocr_engine(DownloadKind::ComicTextBubble));
        assert!(download_uses_ocr_engine(DownloadKind::Paddle(
            crate::core::settings::PpocrModelSuite::CnEnMobile
        )));
        assert!(!download_uses_detector(DownloadKind::Paddle(
            crate::core::settings::PpocrModelSuite::CnEnMobile
        )));
        assert!(!download_uses_ocr_engine(DownloadKind::Inpaint));
        assert!(!download_uses_detector(DownloadKind::Inpaint));
    }
}
