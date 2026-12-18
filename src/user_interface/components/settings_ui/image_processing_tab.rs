use crate::infrastructure::settings::Settings;
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::ports::FrameRgba;
use crate::infrastructure::settings::ImageProcessingSettings;

const PREVIEW_HEIGHT: f32 = 160.0;
const PREVIEW_STATUS_HEIGHT: f32 = 20.0;

#[derive(Default)]
struct PreviewState {
    last_frame: Option<FrameRgba>,
    last_settings: Option<ImageProcessingSettings>,
    settings_changed: Option<Instant>,
    pending: bool,
    running: bool,
    completed: Option<(ImageProcessingSettings, egui::ColorImage)>,
    texture: Option<egui::TextureHandle>,
}

fn placeholder_frame() -> FrameRgba {
    static SAMPLE: std::sync::OnceLock<FrameRgba> = std::sync::OnceLock::new();
    SAMPLE
        .get_or_init(|| {
            let (w, h) = (400, 80);
            let mut data = vec![240u8; (w * h * 4) as usize];
            for y in 20..60 {
                for x in 40..360 {
                    if (x / 15) % 2 == 0 && (y / 5) % 2 == 0 {
                        let i = ((y * w + x) * 4) as usize;
                        data[i..i + 4].copy_from_slice(&[40, 40, 40, 255]);
                    }
                }
            }
            FrameRgba {
                width: w,
                height: h,
                data: Arc::new(data),
            }
        })
        .clone()
}

fn preview_image(frame: FrameRgba, settings: &ImageProcessingSettings) -> Option<egui::ColorImage> {
    let (data, w, h) = crate::core::usecases::image_processing_usecase::process_image_for_ocr(
        &frame.data,
        frame.width,
        frame.height,
        settings,
    );
    let image = image::RgbaImage::from_raw(w, h, data)?;
    // Limit the texture upload; processing still uses the selected OCR settings.
    let image = if w > 800 || h > 800 {
        let ratio = (800.0 / w as f32).min(800.0 / h as f32);
        image::imageops::thumbnail(
            &image,
            ((w as f32 * ratio) as u32).max(1),
            ((h as f32 * ratio) as u32).max(1),
        )
    } else {
        image
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

fn preview_image_rect(area: egui::Rect, dimensions: [usize; 2]) -> Option<egui::Rect> {
    let [w, h] = dimensions;
    if w == 0 || h == 0 {
        return None;
    }
    let source = egui::vec2(w as f32, h as f32);
    let scale = (area.width() / source.x).min(area.height() / source.y);
    Some(egui::Rect::from_center_size(area.center(), source * scale))
}

fn show_preview(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    frame: FrameRgba,
    settings: &ImageProcessingSettings,
    i18n: &crate::user_interface::i18n::I18n,
) {
    let validation_error = crate::core::usecases::image_processing_usecase::validate_output_size(
        frame.width,
        frame.height,
        settings,
    )
    .err();
    let id = egui::Id::new("image_processing_preview_state");
    let state = ctx.data_mut(|data| {
        data.get_temp::<Arc<Mutex<PreviewState>>>(id)
            .unwrap_or_else(|| {
                let state = Arc::new(Mutex::new(PreviewState::default()));
                data.insert_temp(id, state.clone());
                state
            })
    });
    let mut preview = state.lock().unwrap_or_else(|e| e.into_inner());
    let settings_changed = preview.last_settings.as_ref() != Some(settings);
    let frame_changed = preview.last_frame.as_ref().is_none_or(|old| {
        old.width != frame.width
            || old.height != frame.height
            || !Arc::ptr_eq(&old.data, &frame.data)
    });
    if validation_error.is_none() && (settings_changed || frame_changed) {
        preview.last_frame = Some(frame);
        preview.last_settings = Some(settings.clone());
        preview.pending = true;
        if settings_changed {
            preview.settings_changed = Some(Instant::now());
        }
    }
    if let Some((completed_settings, image)) = preview.completed.take() {
        if validation_error.is_none() && completed_settings == *settings {
            preview.texture =
                Some(ctx.load_texture("img_proc_preview", image, egui::TextureOptions::LINEAR));
        }
    }
    let wait = preview
        .settings_changed
        .map(|at| Duration::from_millis(120).saturating_sub(at.elapsed()))
        .unwrap_or_default();
    if validation_error.is_some() {
        // Re-evaluate the latest frame/settings if the user corrects an invalid size.
        preview.pending = false;
        preview.last_frame = None;
        preview.last_settings = None;
    } else if preview.pending && !preview.running && wait.is_zero() {
        preview.pending = false;
        preview.running = true;
        let frame = preview.last_frame.as_ref().unwrap().clone();
        let job_settings = settings.clone();
        let worker_state = state.clone();
        let worker_ctx = ctx.clone();
        std::thread::spawn(move || {
            let image = std::panic::catch_unwind(|| preview_image(frame, &job_settings))
                .ok()
                .flatten();
            let mut state = worker_state.lock().unwrap_or_else(|e| e.into_inner());
            state.running = false;
            if let Some(image) = image {
                state.completed = Some((job_settings, image));
            }
            drop(state);
            worker_ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    } else if preview.pending && !preview.running {
        ctx.request_repaint_after(wait);
    }
    if validation_error.is_none() && preview.running {
        // The worker wakes the root; this bounded repaint also wakes the open
        // settings viewport without reopening it after it has been closed.
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    // Keep both the image and status rows the same size while the image,
    // processing state, or validation result changes.
    let width = ui.available_width().max(1.0);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, PREVIEW_HEIGHT), egui::Sense::hover());
    ui.painter()
        .rect_filled(area, 4.0, ui.visuals().faint_bg_color);
    if validation_error.is_none() {
        if let Some(handle) = &preview.texture {
            if let Some(image_rect) = preview_image_rect(area, handle.size()) {
                ui.painter().image(
                    handle.id(),
                    image_rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
    }
    let (status_area, status_response) = ui.allocate_exact_size(
        egui::vec2(width, PREVIEW_STATUS_HEIGHT),
        egui::Sense::hover(),
    );
    let status = if let Some(message) = validation_error {
        Some((i18n.error(&message), egui::Color32::LIGHT_RED, true))
    } else if preview.running || preview.pending {
        Some((
            i18n.tr("Updating preview…", "กำลังอัปเดตภาพตัวอย่าง…")
                .to_owned(),
            ui.visuals().weak_text_color(),
            false,
        ))
    } else {
        None
    };
    if let Some((message, color, is_error)) = status {
        // Drawing does not allocate a conditional widget ID before the controls.
        ui.painter().with_clip_rect(status_area).text(
            status_area.left_center(),
            egui::Align2::LEFT_CENTER,
            &message,
            egui::TextStyle::Body.resolve(ui.style()),
            color,
        );
        if is_error {
            status_response.on_hover_text(message);
        }
    }
}

pub fn render_tab_image_processing(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    captured_frame: Option<&crate::core::ports::FrameRgba>,
) {
    ui.heading(i18n.tab_image_processing);
    ui.add_space(8.0);

    let img_proc = &mut settings.img_proc;

    // --- LIVE PREVIEW SECTION ---
    super::section_header(
        ui,
        i18n.tr("Live Preview Processed Image", "ภาพตัวอย่างหลังปรับแต่ง"),
    );
    ui.label(i18n.tr(
        "Real-time preview of filters applied before OCR engine extraction:",
        "แสดงภาพตัวอย่างตัวกรองที่ใช้ก่อนส่งให้ OCR แบบเรียลไทม์:",
    ));
    ui.add_space(4.0);

    let (frame, source_label, source_color) =
        if let Some(frame) = captured_frame.filter(|frame| frame.width > 0 && frame.height > 0) {
            (
                frame.clone(),
                format!(
                    "{} ({}x{})",
                    i18n.tr("Using live captured frame", "ใช้ภาพที่จับจากหน้าจอ"),
                    frame.width,
                    frame.height
                ),
                egui::Color32::LIGHT_GREEN,
            )
        } else {
            (
                placeholder_frame(),
                i18n.tr(
                    "Using placeholder sample text (capture screen to view live frame)",
                    "ใช้ภาพตัวอย่างชั่วคราว (จับภาพหน้าจอเพื่อดูภาพจริง)",
                )
                .to_owned(),
                egui::Color32::LIGHT_YELLOW,
            )
        };
    ui.add(egui::Label::new(egui::RichText::new(source_label).color(source_color)).truncate());
    ui.add_space(4.0);

    ui.push_id("image_processing_preview", |ui| {
        show_preview(ui, ctx, frame, img_proc, i18n);
    });
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    // --- CONTROLS SECTION ---
    egui::Grid::new("img_proc_grid")
        .num_columns(2)
        .spacing([20.0, 10.0])
        .show(ui, |ui| {
            ui.label(i18n.tr("Grayscale:", "ระดับสีเทา:"));
            ui.checkbox(
                &mut img_proc.grayscale,
                i18n.tr("Convert to Monochrome", "แปลงเป็นภาพขาวดำ"),
            );
            ui.end_row();

            ui.label(i18n.tr("Invert Colors:", "กลับสี:"));
            ui.checkbox(
                &mut img_proc.invert,
                i18n.tr("Negative Mapping (White on Black)", "กลับสีเป็นภาพเนกาทีฟ"),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_binarize));
            ui.horizontal(|ui| {
                ui.checkbox(&mut img_proc.binarize, i18n.tr("Enable", "เปิดใช้"));
                if img_proc.binarize {
                    ui.add_space(10.0);
                    ui.add(
                        egui::Slider::new(&mut img_proc.binary_threshold, 0..=255)
                            .text(i18n.tr("Level", "ระดับ")),
                    );
                }
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.img_adaptive));
            ui.checkbox(
                &mut img_proc.adaptive_threshold,
                i18n.tr(
                    "Local Box-filter Mean (Best for gradients)",
                    "ใช้ค่าเฉลี่ยเฉพาะบริเวณ (เหมาะกับพื้นไล่สี)",
                ),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_contrast));
            ui.add(egui::Slider::new(&mut img_proc.contrast, 0.0..=3.0));
            ui.end_row();

            ui.label(format!("{}:", i18n.img_brightness));
            ui.add(egui::Slider::new(&mut img_proc.brightness, -255..=255));
            ui.end_row();

            ui.label(format!("{}:", i18n.img_gamma));
            ui.add(egui::Slider::new(&mut img_proc.gamma, 0.1..=5.0));
            ui.end_row();

            ui.label(format!("{}:", i18n.img_sharpen));
            ui.checkbox(
                &mut img_proc.sharpen,
                i18n.tr("3x3 Spatial Edge Boost", "เพิ่มความคมของขอบ 3×3"),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_denoise));
            ui.checkbox(
                &mut img_proc.denoise,
                i18n.tr("Box Smoothing Filter", "ตัวกรองลดสัญญาณรบกวน"),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_morphology));
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::None,
                    i18n.tr("None", "ไม่ใช้"),
                );
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::Dilation,
                    i18n.tr("Dilation (Thick)", "ขยายตัวอักษรให้หนาขึ้น"),
                );
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::Erosion,
                    i18n.tr("Erosion (Thin)", "ลดขนาดตัวอักษรให้บางลง"),
                );
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.img_resize));
            ui.add(egui::Slider::new(&mut img_proc.resize_scale, 0.5..=4.0).suffix("x"));
            ui.end_row();

            ui.label(format!("{}:", i18n.img_antialias));
            ui.checkbox(
                &mut img_proc.anti_alias_removal,
                i18n.tr("Quantize Boundary Smoothing", "ปรับขอบหลังย่อขยายให้เรียบ"),
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_deskew));
            ui.checkbox(
                &mut img_proc.deskew,
                i18n.tr("Auto Alignment Correction", "ปรับแนวเอียงอัตโนมัติ"),
            );
            ui.end_row();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_limits_texture_size_and_preserves_aspect_ratio() {
        let image = preview_image(
            placeholder_frame(),
            &ImageProcessingSettings {
                resize_scale: 4.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(image.size, [800, 160]);
    }

    #[test]
    fn changing_preview_image_and_status_does_not_move_controls() {
        let ctx = egui::Context::default();
        let settings = ImageProcessingSettings::default();
        let frame = placeholder_frame();
        let i18n =
            crate::user_interface::i18n::get_i18n(crate::core::settings::UiLanguage::English);
        let mut bottoms = Vec::new();
        for (size, running, invalid) in [
            (None, true, false),
            (Some([500, 40]), false, false),
            (Some([80, 500]), true, false),
            (Some([500, 40]), false, true),
        ] {
            let texture = size.map(|size| {
                ctx.load_texture(
                    "test-preview",
                    egui::ColorImage::new(size, egui::Color32::WHITE),
                    egui::TextureOptions::LINEAR,
                )
            });
            let current_frame = if invalid {
                FrameRgba {
                    width: 0,
                    ..frame.clone()
                }
            } else {
                frame.clone()
            };
            let state = Arc::new(Mutex::new(PreviewState {
                last_frame: Some(current_frame.clone()),
                last_settings: Some(settings.clone()),
                running,
                texture,
                ..Default::default()
            }));
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::new("image_processing_preview_state"), state)
            });
            let mut bottom = 0.0;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_preview(ui, ctx, current_frame.clone(), &settings, i18n);
                    bottom = ui.next_widget_position().y;
                });
            });
            bottoms.push(bottom);
        }
        assert!(
            bottoms
                .iter()
                .all(|bottom| (*bottom - bottoms[0]).abs() < 0.1),
            "{bottoms:?}"
        );
    }

    #[test]
    fn preview_fits_images_without_changing_their_aspect_ratio() {
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, PREVIEW_HEIGHT));
        for size in [[800, 160], [200, 800]] {
            let image_rect = preview_image_rect(area, size).unwrap();
            assert!(area.contains_rect(image_rect));
            let image_ratio = image_rect.width() / image_rect.height();
            let expected_ratio = size[0] as f32 / size[1] as f32;
            assert!((image_ratio - expected_ratio).abs() < 0.001);
        }
        assert!(preview_image_rect(area, [0, 10]).is_none());
    }

    #[test]
    fn controls_remain_clickable_when_preview_status_changes() {
        let ctx = egui::Context::default();
        let settings = ImageProcessingSettings::default();
        let frame = placeholder_frame();
        let state = Arc::new(Mutex::new(PreviewState {
            last_frame: Some(frame.clone()),
            last_settings: Some(settings.clone()),
            ..Default::default()
        }));
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("image_processing_preview_state"),
                state.clone(),
            )
        });
        let i18n =
            crate::user_interface::i18n::get_i18n(crate::core::settings::UiLanguage::English);
        let mut checked = false;
        let mut slider_value = 0.1_f32;
        let mut frame_ui = |running: bool, events: Vec<egui::Event>| {
            state.lock().unwrap().running = running;
            let mut controls = None;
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
                    show_preview(ui, ctx, frame.clone(), &settings, i18n);
                    let checkbox = ui.checkbox(&mut checked, "Grayscale");
                    let slider =
                        ui.add(egui::Slider::new(&mut slider_value, 0.0..=1.0).show_value(false));
                    controls = Some((checkbox, slider));
                });
            });
            controls.unwrap()
        };
        let (initial_check, _) = frame_ui(false, vec![]);
        frame_ui(false, vec![]);
        let click = initial_check.rect.center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (pressed_check, _) = frame_ui(
            true,
            vec![egui::Event::PointerMoved(click), button(click, true)],
        );
        let (released_check, slider) = frame_ui(false, vec![button(click, false)]);
        assert_eq!(initial_check.id, pressed_check.id);
        assert_eq!(initial_check.id, released_check.id);
        let start = egui::pos2(slider.rect.left() + 10.0, slider.rect.center().y);
        let end = egui::pos2(slider.rect.right() - 4.0, slider.rect.center().y);
        let (_, pressed_slider) = frame_ui(
            true,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        let (_, moved_slider) = frame_ui(false, vec![egui::Event::PointerMoved(end)]);
        let (_, released_slider) = frame_ui(true, vec![button(end, false)]);
        assert_eq!(slider.id, pressed_slider.id);
        assert_eq!(slider.id, moved_slider.id);
        assert_eq!(slider.id, released_slider.id);
        drop(frame_ui);
        assert!(
            checked,
            "checkbox should accept a click across a preview update"
        );
        assert!(
            slider_value > 0.7,
            "slider did not follow the drag: {slider_value}"
        );
    }
}
