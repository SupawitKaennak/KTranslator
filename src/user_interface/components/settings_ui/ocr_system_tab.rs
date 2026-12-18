use crate::infrastructure::settings::Settings;
use crate::user_interface::application_services::ModelDownloadRequest;
use eframe::egui;

pub fn render_tab_ocr(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    download_progress: &crate::core::types::DownloadProgress,
    download_trigger_tx: &std::sync::mpsc::Sender<ModelDownloadRequest>,
) {
    ui.heading(i18n.tab_ocr);
    ui.add_space(8.0);

    super::section_header(ui, i18n.ocr_engine_mode_setup);
    ui.add_space(4.0);

    let modes = [
        (
            crate::infrastructure::settings::OcrMode::Game,
            i18n.mode_game,
        ),
        (
            crate::infrastructure::settings::OcrMode::Manga,
            i18n.mode_manga,
        ),
        (
            crate::infrastructure::settings::OcrMode::Document,
            i18n.mode_document,
        ),
    ];
    for (mode, label) in modes {
        ui.radio_value(&mut settings.ocr_mode, mode, label);
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    // Show engine config for the selected mode
    let (engine_ref, mode_name) = match settings.ocr_mode {
        crate::infrastructure::settings::OcrMode::Game => {
            (&mut settings.game_ocr_engine, i18n.mode_game)
        }
        crate::infrastructure::settings::OcrMode::Manga => {
            (&mut settings.manga_ocr_engine, i18n.mode_manga)
        }
        crate::infrastructure::settings::OcrMode::Document => {
            (&mut settings.document_ocr_engine, i18n.mode_document)
        }
    };

    super::section_header(ui, &format!("{} — {}", i18n.choose_ocr, mode_name));
    ui.add_space(4.0);
    ui.radio_value(
        engine_ref,
        crate::infrastructure::settings::OcrEngineType::Windows,
        i18n.ocr_windows_desc,
    );
    ui.radio_value(
        engine_ref,
        crate::infrastructure::settings::OcrEngineType::BuiltinPaddle,
        i18n.ocr_builtin_paddle_desc,
    );
    ui.radio_value(
        engine_ref,
        crate::infrastructure::settings::OcrEngineType::MangaOCR,
        i18n.ocr_manga_desc,
    );

    // MangaOCR: download section
    if *engine_ref == crate::infrastructure::settings::OcrEngineType::MangaOCR {
        ui.add_space(8.0);
        if download_progress.is_downloading
            && download_progress.kind == Some(ModelDownloadRequest::MangaOcr)
        {
            ui.label(format!(
                "{}: {}",
                i18n.downloading,
                i18n.download_name(&download_progress.current_file)
            ));
            ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
        } else {
            if let Some(err) = &download_progress.error
                && download_progress.kind == Some(ModelDownloadRequest::MangaOcr)
            {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    format!("{}: {}", i18n.tr("Error", "ข้อผิดพลาด"), i18n.error(err)),
                );
            }
            let models_exist = crate::adapters::ocr::manga_ocr_onnx_adapter::resolve_models_dir(
                std::path::Path::new("models/manga-ocr"),
            )
            .is_ok();

            if !models_exist {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    i18n.models_not_found,
                );
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new(i18n.download_install),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx.send(ModelDownloadRequest::MangaOcr);
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            } else {
                ui.colored_label(
                    egui::Color32::from_rgb(100, 255, 100),
                    i18n.models_installed,
                );
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new(i18n.reinstall_update),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx.send(ModelDownloadRequest::MangaOcr);
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            }
        }
    }

    // Built-in PaddleOCR: configuration & downloader
    if *engine_ref == crate::infrastructure::settings::OcrEngineType::BuiltinPaddle {
        ui.add_space(8.0);

        // Configuration dropdowns
        ui.horizontal(|ui| {
            ui.label(i18n.ppocr_variant_label);
            egui::ComboBox::from_id_salt("ppocr_model_suite_combo")
                .selected_text(match settings.ppocr_model {
                    crate::infrastructure::settings::PpocrModelSuite::CnEnMobile
                    | crate::infrastructure::settings::PpocrModelSuite::JapaneseMobile => {
                        i18n.ppocr_suite_cnen_mobile
                    }
                    crate::infrastructure::settings::PpocrModelSuite::KoreanMobile => {
                        i18n.ppocr_suite_ko_mobile
                    }
                    crate::infrastructure::settings::PpocrModelSuite::ThaiMobile => {
                        i18n.ppocr_suite_th_mobile
                    }
                    crate::infrastructure::settings::PpocrModelSuite::LatinMobile => {
                        i18n.ppocr_suite_latin_mobile
                    }
                    crate::infrastructure::settings::PpocrModelSuite::CyrillicMobile => {
                        i18n.ppocr_suite_cyrillic_mobile
                    }
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.ppocr_model,
                        crate::infrastructure::settings::PpocrModelSuite::CnEnMobile,
                        i18n.ppocr_suite_cnen_mobile,
                    );
                    ui.selectable_value(
                        &mut settings.ppocr_model,
                        crate::infrastructure::settings::PpocrModelSuite::KoreanMobile,
                        i18n.ppocr_suite_ko_mobile,
                    );
                    ui.selectable_value(
                        &mut settings.ppocr_model,
                        crate::infrastructure::settings::PpocrModelSuite::ThaiMobile,
                        i18n.ppocr_suite_th_mobile,
                    );
                    ui.selectable_value(
                        &mut settings.ppocr_model,
                        crate::infrastructure::settings::PpocrModelSuite::LatinMobile,
                        i18n.ppocr_suite_latin_mobile,
                    );
                    ui.selectable_value(
                        &mut settings.ppocr_model,
                        crate::infrastructure::settings::PpocrModelSuite::CyrillicMobile,
                        i18n.ppocr_suite_cyrillic_mobile,
                    );
                });
        });

        ui.label(egui::RichText::new(i18n.ppocr_suite_hint).small().weak());
        ui.checkbox(
            &mut settings.paddle_page_tiling,
            i18n.tr("Detailed page OCR (slower)", "OCR หน้าภาพละเอียด (ช้าลง)"),
        ).on_hover_text(i18n.tr(
            "Split large upscaled images into overlapping parts for PaddleOCR. Uses more time and memory; small images stay unchanged.",
            "แบ่งภาพขยายขนาดใหญ่เป็นส่วนซ้อนกันเพื่อให้ PaddleOCR ตรวจละเอียดขึ้น ใช้เวลาและหน่วยความจำเพิ่ม ภาพขนาดเล็กใช้วิธีเดิม",
        ));
        ui.add_space(6.0);

        if download_progress.is_downloading
            && download_progress.kind == Some(ModelDownloadRequest::Paddle(settings.ppocr_model))
        {
            ui.label(format!(
                "{}: {}",
                i18n.downloading,
                i18n.download_name(&download_progress.current_file)
            ));
            ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
        } else {
            if let Some(err) = &download_progress.error
                && download_progress.kind
                    == Some(ModelDownloadRequest::Paddle(settings.ppocr_model))
            {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    format!("{}: {}", i18n.tr("Error", "ข้อผิดพลาด"), i18n.error(err)),
                );
            }

            // Check status dynamically based on current configuration suite folder
            let folder_name = settings.ppocr_model.folder_name();

            let base_p = format!("models/ppocr/{}", folder_name);
            let det_path = format!("{}/det.onnx", base_p);
            let rec_path = format!("{}/rec.onnx", base_p);
            let dict_path = format!("{}/dict.txt", base_p);

            let det_exists = super::check_file_exists(&det_path);
            let rec_exists = super::check_file_exists(&rec_path);
            let dict_exists = super::check_file_exists(&dict_path);

            if det_exists && rec_exists && dict_exists {
                ui.colored_label(
                    egui::Color32::from_rgb(100, 255, 100),
                    format!("✔ {} ({})", i18n.models_found, folder_name),
                );
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new(i18n.reinstall_update),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx
                        .send(ModelDownloadRequest::Paddle(settings.ppocr_model));
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            } else {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    format!("⚠ {}: models/ppocr/{}", i18n.missing_models, folder_name),
                );
                ui.label(i18n.ppocr_download_hint);
                if ui
                    .add_enabled(
                        !download_progress.is_downloading,
                        egui::Button::new(i18n.ppocr_download_install),
                    )
                    .clicked()
                {
                    let _ = download_trigger_tx
                        .send(ModelDownloadRequest::Paddle(settings.ppocr_model));
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            }
        }
    }

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    super::section_header(ui, i18n.llm_ocr_post);
    ui.add_space(4.0);

    let supports_correction = !matches!(
        settings.provider,
        crate::infrastructure::settings::TranslationProvider::Google
            | crate::infrastructure::settings::TranslationProvider::DeepL
    );
    ui.add_enabled(
        supports_correction,
        egui::Checkbox::new(
            &mut settings.enable_llm_ocr_correction,
            i18n.llm_ocr_correction,
        ),
    );
    if !supports_correction {
        ui.label(egui::RichText::new(i18n.llm_correction_unsupported).weak());
    } else if settings.enable_llm_ocr_correction {
        ui.colored_label(egui::Color32::from_rgb(255, 180, 100), i18n.llm_ocr_warning);
    }

    ui.add_space(16.0);
    ui.separator();
    ui.add_space(8.0);

    // ── Advanced Text Detection Models ──
    super::section_header(ui, i18n.advanced_text_detection);
    ui.label(
        egui::RichText::new(i18n.text_detector_desc)
            .small()
            .color(egui::Color32::GRAY),
    );
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label(i18n.text_detector_mode);
        egui::ComboBox::from_id_salt("text_detector_mode")
            .selected_text(match settings.text_detector {
                crate::infrastructure::settings::TextDetectorMode::None => i18n.detector_none,
                crate::infrastructure::settings::TextDetectorMode::YoloBubble => i18n.detector_yolo,
                crate::infrastructure::settings::TextDetectorMode::ComicTextBubble => {
                    "Comic Text & Bubble (ogkalu)"
                }
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut settings.text_detector,
                    crate::infrastructure::settings::TextDetectorMode::None,
                    i18n.detector_none,
                );
                ui.selectable_value(
                    &mut settings.text_detector,
                    crate::infrastructure::settings::TextDetectorMode::YoloBubble,
                    i18n.detector_yolo,
                );
                ui.selectable_value(
                    &mut settings.text_detector,
                    crate::infrastructure::settings::TextDetectorMode::ComicTextBubble,
                    "Comic Text & Bubble (ogkalu)",
                );
            });
    });

    if settings.text_detector == crate::infrastructure::settings::TextDetectorMode::ComicTextBubble
    {
        ui.small(i18n.tr(
            "V4-S INT8 detects comic bubbles and text. OCR reads each detected region. Small or missed regions may require full-page OCR.",
            "V4-S INT8 ตรวจกรอบและข้อความในการ์ตูน แล้วให้ OCR อ่านแต่ละบริเวณ หากตรวจไม่ครบให้ลอง OCR แบบเต็มหน้า",
        ));
        ui.small(i18n.tr(
            "If GPU execution fails, this detector retries on CPU.",
            "หากใช้ GPU ไม่สำเร็จ โมเดลนี้จะลองทำงานด้วย CPU",
        ));
        if let Some(error) = &download_progress.error
            && download_progress.kind == Some(ModelDownloadRequest::ComicTextBubble)
        {
            ui.colored_label(
                egui::Color32::from_rgb(255, 100, 100),
                format!("{}: {}", i18n.tr("Error", "ข้อผิดพลาด"), i18n.error(error)),
            );
        }
        if download_progress.is_downloading
            && download_progress.kind == Some(ModelDownloadRequest::ComicTextBubble)
        {
            ui.label(i18n.tr("Downloading model…", "กำลังดาวน์โหลดโมเดล…"));
            ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
        } else if let Some(path) =
            crate::infrastructure::asset_download_manager::comic_text_model_path()
        {
            ui.label(i18n.tr(
                "Comic Text & Bubble V4-S is installed.",
                "ติดตั้ง Comic Text & Bubble V4-S แล้ว",
            ));
            ui.small(path.display().to_string());
            if ui
                .add_enabled(
                    !download_progress.is_downloading,
                    egui::Button::new(i18n.tr("Reinstall model", "ติดตั้งโมเดลใหม่")),
                )
                .clicked()
            {
                let _ = download_trigger_tx.send(ModelDownloadRequest::ComicTextBubble);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
        } else if ui
            .add_enabled(
                !download_progress.is_downloading,
                egui::Button::new(i18n.tr("Download V4-S (11 MB)", "ดาวน์โหลด V4-S (11 MB)")),
            )
            .clicked()
        {
            let _ = download_trigger_tx.send(ModelDownloadRequest::ComicTextBubble);
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    if settings.text_detector == crate::infrastructure::settings::TextDetectorMode::YoloBubble {
        use crate::core::settings::BubbleYoloModel;
        ui.horizontal(|ui| {
            ui.label(i18n.tr("YOLO model:", "รุ่น YOLO:"));
            egui::ComboBox::from_id_salt("bubble_yolo_model")
                .selected_text(match settings.bubble_yolo_model {
                    BubbleYoloModel::Nano => "YOLO26n (Nano)",
                    BubbleYoloModel::Small => "YOLO26s (Small)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut settings.bubble_yolo_model,
                        BubbleYoloModel::Nano,
                        "YOLO26n (Nano)",
                    );
                    ui.selectable_value(
                        &mut settings.bubble_yolo_model,
                        BubbleYoloModel::Small,
                        "YOLO26s (Small)",
                    );
                });
        });
        ui.small(i18n.tr(
            "Small may detect more text but uses more resources.",
            "รุ่น Small อาจตรวจพบข้อความมากขึ้น แต่ใช้ทรัพยากรมากกว่า",
        ));
        if let Some(error) = &download_progress.error
            && download_progress.kind
                == Some(ModelDownloadRequest::BubbleYolo(settings.bubble_yolo_model))
        {
            ui.colored_label(
                egui::Color32::from_rgb(255, 100, 100),
                format!("{}: {}", i18n.tr("Error", "ข้อผิดพลาด"), i18n.error(error)),
            );
        }
        let exists = crate::infrastructure::asset_download_manager::check_bubble_yolo_exists(
            settings.bubble_yolo_model,
        );
        if !exists {
            ui.add_space(8.0);
            if download_progress.is_downloading
                && download_progress.kind
                    == Some(ModelDownloadRequest::BubbleYolo(settings.bubble_yolo_model))
            {
                ui.horizontal(|ui| {
                    super::super::progress_spinner(ui, 18.0);
                    ui.label(format!(
                        "{}: {}",
                        i18n.tr("Downloading model", "กำลังดาวน์โหลดโมเดล"),
                        i18n.download_name(&download_progress.current_file)
                    ));
                });
                ui.add(egui::ProgressBar::new(download_progress.progress).show_percentage());
            } else {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(235, 120, 0),
                        format!(
                            "{} ({})",
                            i18n.tr("YOLO model is not installed", "ยังไม่ได้ติดตั้งโมเดล YOLO"),
                            settings.bubble_yolo_model.file_name()
                        ),
                    );
                    if ui
                        .add_enabled(
                            !download_progress.is_downloading,
                            egui::Button::new(match settings.bubble_yolo_model {
                                BubbleYoloModel::Nano => {
                                    i18n.tr("Download (6 MB)", "ดาวน์โหลด (6 MB)")
                                }
                                BubbleYoloModel::Small => {
                                    i18n.tr("Download (20 MB)", "ดาวน์โหลด (20 MB)")
                                }
                            }),
                        )
                        .clicked()
                    {
                        let _ = download_trigger_tx
                            .send(ModelDownloadRequest::BubbleYolo(settings.bubble_yolo_model));
                        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                    }
                });
            }
        } else {
            ui.add_space(8.0);
            ui.colored_label(
                egui::Color32::from_rgb(0, 180, 50),
                i18n.tr(
                    "✅ YOLO Speech Bubble model installed.",
                    "✅ ติดตั้งโมเดล YOLO Speech Bubble แล้ว",
                ),
            );
        }
    }
}
