use crate::infrastructure::settings::Settings;
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::ports::FrameRgba;
use crate::infrastructure::settings::ImageProcessingSettings;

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
    SAMPLE.get_or_init(|| {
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
        FrameRgba { width: w, height: h, data: Arc::new(data) }
    }).clone()
}

fn preview_image(frame: FrameRgba, settings: &ImageProcessingSettings) -> Option<egui::ColorImage> {
    let (data, w, h) = crate::core::usecases::image_processing_usecase::process_image_for_ocr(
        &frame.data, frame.width, frame.height, settings,
    );
    let image = image::RgbaImage::from_raw(w, h, data)?;
    // Limit the texture upload; processing still uses the selected OCR settings.
    let image = if w > 800 || h > 800 {
        let ratio = (800.0 / w as f32).min(800.0 / h as f32);
        image::imageops::thumbnail(&image, ((w as f32 * ratio) as u32).max(1), ((h as f32 * ratio) as u32).max(1))
    } else {
        image
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize], image.as_raw(),
    ))
}

fn show_preview(ui: &mut egui::Ui, ctx: &egui::Context, frame: FrameRgba, settings: &ImageProcessingSettings) {
    if let Err(message) = crate::core::usecases::image_processing_usecase::validate_output_size(frame.width, frame.height, settings) {
        ui.colored_label(egui::Color32::LIGHT_RED, message);
        return;
    }
    let id = egui::Id::new("image_processing_preview_state");
    let state = ctx.data_mut(|data| {
        data.get_temp::<Arc<Mutex<PreviewState>>>(id).unwrap_or_else(|| {
            let state = Arc::new(Mutex::new(PreviewState::default()));
            data.insert_temp(id, state.clone());
            state
        })
    });
    let mut preview = state.lock().unwrap_or_else(|e| e.into_inner());
    let settings_changed = preview.last_settings.as_ref() != Some(settings);
    let frame_changed = preview.last_frame.as_ref().is_none_or(|old| {
        old.width != frame.width || old.height != frame.height || !Arc::ptr_eq(&old.data, &frame.data)
    });
    if settings_changed || frame_changed {
        preview.last_frame = Some(frame);
        preview.last_settings = Some(settings.clone());
        preview.pending = true;
        if settings_changed {
            preview.settings_changed = Some(Instant::now());
        }
    }
    if let Some((completed_settings, image)) = preview.completed.take() {
        if completed_settings == *settings {
            preview.texture = Some(ctx.load_texture("img_proc_preview", image, egui::TextureOptions::LINEAR));
        }
    }
    let wait = preview.settings_changed.map(|at| Duration::from_millis(120).saturating_sub(at.elapsed())).unwrap_or_default();
    if preview.pending && !preview.running && wait.is_zero() {
        preview.pending = false;
        preview.running = true;
        let frame = preview.last_frame.as_ref().unwrap().clone();
        let job_settings = settings.clone();
        let worker_state = state.clone();
        let worker_ctx = ctx.clone();
        std::thread::spawn(move || {
            let image = std::panic::catch_unwind(|| preview_image(frame, &job_settings)).ok().flatten();
            let mut state = worker_state.lock().unwrap_or_else(|e| e.into_inner());
            state.running = false;
            if let Some(image) = image {
                state.completed = Some((job_settings, image));
            }
            drop(state);
            worker_ctx.request_repaint_of(egui::ViewportId::from_hash_of("settings_viewport"));
        });
    } else if preview.pending && !preview.running {
        ctx.request_repaint_after(wait);
    }
    if let Some(handle) = &preview.texture {
        ui.add(egui::Image::new(handle).max_width(ui.available_width().min(handle.size()[0] as f32)));
    }
    if preview.running || preview.pending {
        ui.label(egui::RichText::new("Updating preview…").weak());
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
    super::section_header(ui, "Live Preview Processed Image");
    ui.label("Real-time preview of filters applied before OCR engine extraction:");
    ui.add_space(4.0);

    let frame = if let Some(frame) = captured_frame {
        if frame.width > 0 {
            ui.label(
                egui::RichText::new(format!("Using live captured frame ({}x{})", frame.width, frame.height))
                    .color(egui::Color32::LIGHT_GREEN),
            );
        }
        frame.clone()
    } else {
        ui.label(
            egui::RichText::new(
                "Using placeholder sample text (capture screen to view live frame)",
            )
            .color(egui::Color32::LIGHT_YELLOW),
        );
        placeholder_frame()
    };
    ui.add_space(4.0);

    show_preview(ui, ctx, frame, img_proc);
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    // --- CONTROLS SECTION ---
    egui::Grid::new("img_proc_grid")
        .num_columns(2)
        .spacing([20.0, 10.0])
        .show(ui, |ui| {
            ui.label("Grayscale:");
            ui.checkbox(&mut img_proc.grayscale, "Convert to Monochrome");
            ui.end_row();

            ui.label("Invert Colors:");
            ui.checkbox(&mut img_proc.invert, "Negative Mapping (White on Black)");
            ui.end_row();

            ui.label(format!("{}:", i18n.img_binarize));
            ui.horizontal(|ui| {
                ui.checkbox(&mut img_proc.binarize, "Enable");
                if img_proc.binarize {
                    ui.add_space(10.0);
                    ui.add(
                        egui::Slider::new(&mut img_proc.binary_threshold, 0..=255).text("Level"),
                    );
                }
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.img_adaptive));
            ui.checkbox(
                &mut img_proc.adaptive_threshold,
                "Local Box-filter Mean (Best for gradients)",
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
            ui.checkbox(&mut img_proc.sharpen, "3x3 Spatial Edge Boost");
            ui.end_row();

            ui.label(format!("{}:", i18n.img_denoise));
            ui.checkbox(&mut img_proc.denoise, "Box Smoothing Filter");
            ui.end_row();

            ui.label(format!("{}:", i18n.img_morphology));
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::None,
                    "None",
                );
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::Dilation,
                    "Dilation (Thick)",
                );
                ui.radio_value(
                    &mut img_proc.morphology,
                    crate::infrastructure::settings::MorphologyOp::Erosion,
                    "Erosion (Thin)",
                );
            });
            ui.end_row();

            ui.label(format!("{}:", i18n.img_resize));
            ui.add(egui::Slider::new(&mut img_proc.resize_scale, 0.5..=4.0).suffix("x"));
            ui.end_row();

            ui.label(format!("{}:", i18n.img_antialias));
            ui.checkbox(
                &mut img_proc.anti_alias_removal,
                "Quantize Boundary Smoothing",
            );
            ui.end_row();

            ui.label(format!("{}:", i18n.img_deskew));
            ui.checkbox(&mut img_proc.deskew, "Auto Alignment Correction");
            ui.end_row();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_limits_texture_size_and_preserves_aspect_ratio() {
        let image = preview_image(placeholder_frame(), &ImageProcessingSettings { resize_scale: 4.0, ..Default::default() }).unwrap();
        assert_eq!(image.size, [800, 160]);
    }
}
