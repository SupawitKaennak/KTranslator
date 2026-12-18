use crate::core::region_slot_state::AppModel;
use crate::core::region_slot_state::SlotRuntimeState;
use crate::core::types::{
    MIN_REGION_HEIGHT_PX, MIN_REGION_WIDTH_PX, physical_px_to_logical_points,
};
use crate::infrastructure::platform::PlatformServices;
use crate::infrastructure::settings::Settings;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Clone)]
struct CachedBlur {
    key: super::blur_background::BlurKey,
    texture: egui::TextureHandle,
    revision: u64,
}

#[derive(Clone)]
struct CachedBackgroundColors {
    frame: std::sync::Weak<Vec<u8>>,
    dimensions: [u32; 2],
    geometry: Vec<[u32; 4]>,
    fallback: [u8; 4],
    colors: Vec<[u8; 4]>,
}

fn sampled_background_colors(
    ctx: &egui::Context,
    slot_idx: usize,
    frame: &crate::core::ports::FrameRgba,
    lines: &[crate::core::ports::OcrTextLine],
    fallback: [u8; 4],
) -> Vec<[u8; 4]> {
    let id = egui::Id::new(("sampled_background_colors", slot_idx));
    let geometry: Vec<_> = lines
        .iter()
        .map(|line| {
            [
                line.x.to_bits(),
                line.y.to_bits(),
                line.w.to_bits(),
                line.h.to_bits(),
            ]
        })
        .collect();
    if let Some(cached) = ctx
        .data(|data| data.get_temp::<CachedBackgroundColors>(id))
        .filter(|cached| {
            cached.frame.ptr_eq(&Arc::downgrade(&frame.data))
                && cached.dimensions == [frame.width, frame.height]
                && cached.geometry == geometry
                && cached.fallback == fallback
        })
    {
        return cached.colors;
    }
    let colors = crate::core::usecases::inpainting::sample_bg_colors(frame, lines, fallback);
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            CachedBackgroundColors {
                frame: Arc::downgrade(&frame.data),
                dimensions: [frame.width, frame.height],
                geometry,
                fallback,
                colors: colors.clone(),
            },
        )
    });
    colors
}

fn cancel_pending_blur(ctx: &egui::Context, slot_idx: usize) {
    let id = egui::Id::new(("blur_background_worker", slot_idx));
    if let Some(worker) =
        ctx.data(|data| data.get_temp::<Arc<super::blur_background::BlurWorker>>(id))
    {
        worker.cancel_pending();
    }
}

fn blur_texture(
    ctx: &egui::Context,
    slot_idx: usize,
    frame: &crate::core::ports::FrameRgba,
    avoid_black: bool,
) -> Option<(egui::TextureHandle, u64)> {
    let id = egui::Id::new(("blur_background_texture", slot_idx));
    let worker_id = egui::Id::new(("blur_background_worker", slot_idx));
    let worker = ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(worker_id, || {
            Arc::new(super::blur_background::BlurWorker::default())
        })
        .clone()
    });
    let previous = ctx.data(|data| data.get_temp::<CachedBlur>(id));
    if let Some(cached) = previous
        .as_ref()
        .filter(|cached| cached.key.matches(frame, avoid_black))
    {
        return Some((cached.texture.clone(), cached.revision));
    }
    let Some((key, image)) = worker.request(frame, avoid_black, ctx) else {
        return previous
            .filter(|cached| cached.key.compatible(frame, avoid_black))
            .map(|cached| (cached.texture, cached.revision));
    };
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    let revision = previous
        .as_ref()
        .map_or(1, |cached| cached.revision.wrapping_add(1));
    let texture = if let Some(cached) = previous {
        let mut texture = cached.texture;
        texture.set(color_image, egui::TextureOptions::LINEAR);
        texture
    } else {
        ctx.load_texture(
            format!("blur-background-{slot_idx}"),
            color_image,
            egui::TextureOptions::LINEAR,
        )
    };
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            CachedBlur {
                key,
                texture: texture.clone(),
                revision,
            },
        )
    });
    Some((texture, revision))
}

/// Draw the matching captured area, or the existing color fallback if missing.
fn paint_background(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    color: egui::Color32,
    blur: Option<&egui::TextureHandle>,
    frame_rect: egui::Rect,
) {
    let Some(blur) = blur.filter(|_| frame_rect.is_positive()) else {
        painter.rect_filled(rect, radius, color);
        return;
    };
    if let Some(mesh) = super::blur_background::feathered_mesh(rect, frame_rect, blur.id()) {
        painter
            .with_clip_rect(frame_rect)
            .add(egui::Shape::mesh(mesh));
    }
}

/// `rgba` is the unmultiplied color selected by the user. Color-key avoidance
/// is only needed if the per-pixel alpha path cannot be initialized.
pub(super) fn overlay_color(rgba: [u8; 4], legacy_color_key: bool) -> egui::Color32 {
    let [mut r, mut g, mut b, a] = rgba;
    let alpha = a as f32 / 255.0;
    if legacy_color_key && a > 0 {
        let safe = (0.5 / alpha).ceil().clamp(1.0, 12.0) as u8;
        if r < safe && g < safe && b < safe {
            r = safe;
            g = safe;
            b = safe;
        }
    }
    egui::Color32::from_rgba_premultiplied(
        (r as f32 * alpha).round() as u8,
        (g as f32 * alpha).round() as u8,
        (b as f32 * alpha).round() as u8,
        a,
    )
}

/// Use the same shaped galley for the outline and the foreground, including
/// Thai mark positioning. Override glyph colors only for outline copies.
pub(super) fn outlined_text_shapes(
    pos: egui::Pos2,
    galley: Arc<egui::Galley>,
    color: egui::Color32,
    outline: Option<(f32, egui::Color32)>,
) -> Vec<egui::Shape> {
    let mut shapes = Vec::new();
    if let Some((width, border)) =
        outline.filter(|(width, color)| width.is_finite() && *width > 0.0 && color.a() > 0)
    {
        let width = width.clamp(0.0, 3.0);
        let rings = width.ceil() as usize;
        for ring in 1..=rings {
            let radius = width * ring as f32 / rings as f32;
            for direction in 0..12 {
                let angle = direction as f32 * std::f32::consts::TAU / 12.0;
                let offset = egui::vec2(angle.cos() * radius, angle.sin() * radius);
                shapes.push(egui::Shape::galley_with_override_text_color(
                    pos + offset,
                    galley.clone(),
                    border,
                ));
            }
        }
    }
    shapes.push(egui::Shape::galley(pos, galley, color));
    shapes
}

pub(super) fn outline_style(
    settings: &Settings,
    legacy_color_key: bool,
) -> Option<(f32, egui::Color32)> {
    settings.overlay_text_outline_enabled.then(|| {
        (
            settings.overlay_text_outline_width,
            overlay_color(settings.overlay_text_outline_color, legacy_color_key),
        )
    })
}

fn paint_outlined_text(
    painter: &egui::Painter,
    pos: egui::Pos2,
    galley: Arc<egui::Galley>,
    color: egui::Color32,
    outline: Option<(f32, egui::Color32)>,
) {
    for shape in outlined_text_shapes(pos, galley, color, outline) {
        painter.add(shape);
    }
}

/// Keep successful repairs visible even when another line in the block fails.
fn repaired_lines(
    patches: &[Option<Arc<crate::core::usecases::adaptive_inpaint::RepairPatch>>],
    translations: &[String],
) -> Vec<bool> {
    let mut repaired = vec![false; patches.len()];
    let mut i = 0;
    while i < patches.len() {
        let mut end = i + 1;
        while end < patches.len() && translations.get(end).is_none_or(|t| t.trim().is_empty()) {
            end += 1;
        }
        if translations.get(i).is_some_and(|t| !t.trim().is_empty())
            && patches[i..end].iter().any(Option::is_some)
        {
            repaired[i..end].fill(true);
        }
        i = end;
    }
    repaired
}

#[cfg(target_os = "windows")]
fn overlay_signature(
    ocr: &[crate::core::ports::OcrTextLine],
    translations: &[String],
    bubbles: &[crate::core::ports::OcrTextLine],
    fallback_text: &str,
    show_overlay: bool,
    settings: &Settings,
    full_rect: egui::Rect,
    ppp: f32,
    sampled_bg_colors: &[[u8; 4]],
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut hash_lines = |lines: &[crate::core::ports::OcrTextLine]| {
        lines.len().hash(&mut hash);
        for line in lines {
            line.text.hash(&mut hash);
            for value in [line.x, line.y, line.w, line.h] {
                value.to_bits().hash(&mut hash);
            }
            line.quad.is_some().hash(&mut hash);
            if let Some(quad) = line.quad {
                for point in quad {
                    for value in point {
                        value.to_bits().hash(&mut hash);
                    }
                }
            }
            line.bubble_idx.hash(&mut hash);
        }
    };
    hash_lines(ocr);
    hash_lines(bubbles);
    translations.hash(&mut hash);
    fallback_text.hash(&mut hash);
    show_overlay.hash(&mut hash);
    settings.overlay_bg_color.hash(&mut hash);
    settings.overlay_text_color.hash(&mut hash);
    settings.overlay_text_outline_enabled.hash(&mut hash);
    settings.overlay_text_outline_color.hash(&mut hash);
    for value in [
        settings.overlay_font_size,
        settings.overlay_padding,
        settings.overlay_corner_radius,
        settings.overlay_text_outline_width,
        full_rect.width(),
        full_rect.height(),
        ppp,
    ] {
        value.to_bits().hash(&mut hash);
    }
    settings.overlay_auto_font_size.hash(&mut hash);
    settings.overlay_keep_source_position.hash(&mut hash);
    settings.overlay_follow_text_geometry.hash(&mut hash);
    settings.smart_merge_enabled().hash(&mut hash);
    settings.show_yolo_debug_borders.hash(&mut hash);
    (settings.overlay_text_align as u8).hash(&mut hash);
    (settings.inpaint_mode as u8).hash(&mut hash);
    sampled_bg_colors.hash(&mut hash);
    hash.finish()
}

/// Convert physical screen pixels to logical viewport coordinates (rounded).
fn snap_logical(px: f32, ppp: f32) -> f32 {
    physical_px_to_logical_points(px, ppp)
}

fn available_text_area(
    base: egui::Rect,
    viewport: egui::Rect,
    others: &[egui::Rect],
) -> egui::Rect {
    let mut area = viewport;
    for other in others {
        let overlap_y = other.top() < base.bottom() && other.bottom() > base.top();
        let overlap_x = other.left() < base.right() && other.right() > base.left();
        if overlap_x && overlap_y {
            // Separate OCR blocks can have overlapping bounding boxes (for
            // example slanted comments). Partition by their centers instead
            // of giving both translations the same unrestricted area.
            let dx = other.center().x - base.center().x;
            let dy = other.center().y - base.center().y;
            let x_distance = dx.abs() / ((base.width() + other.width()) * 0.5).max(1.0);
            let y_distance = dy.abs() / ((base.height() + other.height()) * 0.5).max(1.0);
            if x_distance > y_distance && dx.abs() > 0.5 {
                let middle = (base.center().x + other.center().x) * 0.5;
                if dx > 0.0 {
                    area.max.x = area.max.x.min(middle);
                } else {
                    area.min.x = area.min.x.max(middle);
                }
            } else if dy.abs() > 0.5 {
                let middle = (base.center().y + other.center().y) * 0.5;
                if dy > 0.0 {
                    area.max.y = area.max.y.min(middle);
                } else {
                    area.min.y = area.min.y.max(middle);
                }
            }
            continue;
        }
        let separate_horizontally = if !overlap_x && !overlap_y {
            let dx = (other.center().x - base.center().x).abs()
                / (base.width() + other.width()).max(1.0);
            let dy = (other.center().y - base.center().y).abs()
                / (base.height() + other.height()).max(1.0);
            dx >= dy
        } else {
            overlap_y
        };
        let separate_vertically = if !overlap_x && !overlap_y {
            !separate_horizontally
        } else {
            overlap_x
        };
        if separate_horizontally && other.left() >= base.right() {
            area.max.x = area.max.x.min((base.right() + other.left()) * 0.5);
        } else if separate_horizontally && other.right() <= base.left() {
            area.min.x = area.min.x.max((base.left() + other.right()) * 0.5);
        }
        if separate_vertically && other.top() >= base.bottom() {
            area.max.y = area.max.y.min((base.bottom() + other.top()) * 0.5);
        } else if separate_vertically && other.bottom() <= base.top() {
            area.min.y = area.min.y.max((base.top() + other.bottom()) * 0.5);
        }
    }
    if area.is_positive() { area } else { viewport }
}

fn auto_font_limit(lines: &[crate::core::ports::OcrTextLine], ppp: f32, max_font: f32) -> f32 {
    let mut sizes: Vec<f32> = lines
        .iter()
        .map(|line| line.w.min(line.h) / ppp.max(0.1))
        .filter(|size| size.is_finite() && *size > 0.0)
        .collect();
    sizes.sort_by(f32::total_cmp);
    let source = sizes.get(sizes.len() / 2).copied().unwrap_or(max_font);
    (source * 1.1).clamp(6.0, max_font.max(6.0))
}

fn fit_rect(center: egui::Pos2, size: egui::Vec2, bounds: egui::Rect) -> egui::Rect {
    let size = size.min(bounds.size()).max(egui::Vec2::ZERO);
    let half = size * 0.5;
    let center = egui::pos2(
        center
            .x
            .clamp(bounds.left() + half.x, bounds.right() - half.x),
        center
            .y
            .clamp(bounds.top() + half.y, bounds.bottom() - half.y),
    );
    egui::Rect::from_center_size(center, size)
}

/// Fit around the detected text without moving its center to a bubble center
/// or away from a neighboring block. Fall back if the source is outside view.
fn fit_rect_at_source(base: egui::Rect, size: egui::Vec2, bounds: egui::Rect) -> egui::Rect {
    let center = base.center();
    if !bounds.contains(center) {
        return fit_rect(center, size, bounds);
    }
    let max_size = egui::vec2(
        2.0 * (center.x - bounds.left()).min(bounds.right() - center.x),
        2.0 * (center.y - bounds.top()).min(bounds.bottom() - center.y),
    )
    .max(egui::Vec2::ZERO);
    egui::Rect::from_center_size(center, size.min(max_size).max(egui::Vec2::ZERO))
}

/// Partition one detected bubble between independent OCR lines. The midpoint
/// between line centers prevents each translation from repainting the full bubble.
fn separate_bubble_line_area(
    base: egui::Rect,
    bounds: egui::Rect,
    others: &[egui::Rect],
) -> egui::Rect {
    let mut area = bounds;
    for other in others {
        let dx = other.center().x - base.center().x;
        let dy = other.center().y - base.center().y;
        let x_distance = dx.abs() / ((base.width() + other.width()) * 0.5).max(1.0);
        let y_distance = dy.abs() / ((base.height() + other.height()) * 0.5).max(1.0);
        if x_distance > y_distance && dx.abs() > 0.5 {
            let middle = (base.center().x + other.center().x) * 0.5;
            if dx > 0.0 {
                area.max.x = area.max.x.min(middle);
            } else {
                area.min.x = area.min.x.max(middle);
            }
        } else if dy.abs() > 0.5 {
            let middle = (base.center().y + other.center().y) * 0.5;
            if dy > 0.0 {
                area.max.y = area.max.y.min(middle);
            } else {
                area.min.y = area.min.y.max(middle);
            }
        }
    }
    if area.is_positive() {
        area
    } else {
        base.intersect(bounds)
    }
}

// egui does not treat zero-width spaces or word joiners as line-break rules.
// Break at our Thai cluster boundaries before passing text to its layout engine.
fn wrap_thai_for_width(text: &str, width: f32, mut char_width: impl FnMut(char) -> f32) -> String {
    let mut result = String::new();
    let mut token = String::new();
    let mut row_width = 0.0;
    let mut flush = |token: &mut String, result: &mut String, row_width: &mut f32| {
        if token.is_empty() {
            return;
        }
        let token_width: f32 = token.chars().map(&mut char_width).sum();
        if *row_width > 0.0 && *row_width + token_width > width {
            while result.ends_with(' ') {
                result.pop();
            }
            result.push('\n');
            *row_width = 0.0;
            if token == " " {
                token.clear();
                return;
            }
        }
        result.push_str(token);
        *row_width += token_width;
        token.clear();
    };
    for ch in text.chars() {
        match ch {
            '\u{200B}' => flush(&mut token, &mut result, &mut row_width),
            '\n' => {
                flush(&mut token, &mut result, &mut row_width);
                result.push('\n');
                row_width = 0.0;
            }
            ' ' => {
                flush(&mut token, &mut result, &mut row_width);
                if row_width > 0.0 {
                    token.push(' ');
                    flush(&mut token, &mut result, &mut row_width);
                }
            }
            _ => token.push(ch),
        }
    }
    flush(&mut token, &mut result, &mut row_width);
    result
}

/// Use the same Thai cluster wrapping and mark positioning in fixed-size and
/// automatic overlays. The supplied text already contains cluster boundaries.
fn layout_overlay_text(
    ctx: &egui::Context,
    text: &str,
    font_size: f32,
    color: egui::Color32,
    width: f32,
    align: egui::Align,
) -> Arc<egui::Galley> {
    let galley = ctx.fonts(|fonts| {
        let font = egui::FontId::proportional(font_size);
        let thai = text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
        let (text, wrap_width) = if thai {
            (
                wrap_thai_for_width(text, width.max(1.0), |c| fonts.glyph_width(&font, c)),
                f32::INFINITY,
            )
        } else {
            (text.to_owned(), width.max(1.0))
        };
        let mut job = egui::text::LayoutJob::simple(text, font, color, wrap_width);
        job.wrap.break_anywhere = false;
        job.halign = align;
        fonts.layout_job(job)
    });
    super::thai_overlay_layout::position_marks(ctx, galley)
}

pub(super) fn fit_text(
    ctx: &egui::Context,
    text: &str,
    area: egui::Vec2,
    max_font: f32,
    color: egui::Color32,
    align: egui::Align,
) -> Arc<egui::Galley> {
    let thai = text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
    let layout = |size, max_rows| {
        let galley = ctx.fonts(|fonts| {
            let font = egui::FontId::proportional(size);
            let (display_text, wrap_width) = if thai {
                (
                    wrap_thai_for_width(text, area.x.max(1.0), |c| fonts.glyph_width(&font, c)),
                    f32::INFINITY,
                )
            } else {
                (text.to_owned(), area.x.max(1.0))
            };
            let mut job = egui::text::LayoutJob::simple(display_text, font, color, wrap_width);
            job.wrap.break_anywhere = false;
            job.wrap.max_rows = max_rows;
            job.halign = align;
            fonts.layout_job(job)
        });
        super::thai_overlay_layout::position_marks(ctx, galley)
    };
    let mut low = 6.0_f32.min(max_font);
    let mut high = max_font.max(low);
    let mut best = layout(low, usize::MAX);
    for _ in 0..8 {
        let size = (low + high) * 0.5;
        let candidate = layout(size, usize::MAX);
        if candidate.size().x <= area.x + 0.5 && candidate.size().y <= area.y + 0.5 {
            low = size;
            best = candidate;
        } else {
            high = size;
        }
    }
    if best.size().y > area.y + 0.5 && !best.rows.is_empty() {
        let row_height = best.size().y / best.rows.len() as f32;
        let max_rows = (area.y / row_height.max(1.0)).floor().max(1.0) as usize;
        return layout(low, max_rows);
    }
    best
}

/// If centering exactly on the source would truncate text, use a minimally
/// shifted rectangle only when it can show the whole translation.
#[allow(clippy::too_many_arguments)]
fn fit_complete_near_source(
    ctx: &egui::Context,
    text: &str,
    base: egui::Rect,
    available: egui::Rect,
    size: egui::Vec2,
    overlay_padding: f32,
    max_font: f32,
    color: egui::Color32,
    align: egui::Align,
) -> Option<(egui::Rect, f32, Arc<egui::Galley>)> {
    let rect = fit_rect(base.center(), size, available);
    let padding = overlay_padding.min(rect.width().min(rect.height()).max(0.0) * 0.2);
    let content =
        (rect.size() - egui::vec2(padding * 2.0, padding * 2.0)).max(egui::vec2(1.0, 1.0));
    let galley = fit_text(ctx, text, content, max_font, color, align);
    (!galley.elided && galley.size().x <= content.x + 0.5 && galley.size().y <= content.y + 0.5)
        .then_some((rect, padding, galley))
}

/// Renders the transparent overlay window for a specific translation region.
pub fn render_overlay_viewport(
    ctx: &egui::Context,
    slot_idx: usize,
    model_arc: &Arc<Mutex<AppModel>>,
    runtime: &SlotRuntimeState,
    settings: &Settings,
    platform: &Arc<dyn PlatformServices>,
) {
    let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);

    let viewport_id = egui::ViewportId::from_hash_of(format!("frame_overlay_{}", slot_idx));
    let (rect, should_show) = {
        let m = model_arc.lock();
        if slot_idx >= m.slots.len() {
            return;
        }
        let slot = &m.slots[slot_idx];
        (slot.rect, slot.overlay_mode)
    };

    let hwnd = runtime
        .overlay_hwnd
        .load(std::sync::atomic::Ordering::Relaxed);
    if !should_show || rect.is_none() {
        #[cfg(target_os = "windows")]
        crate::user_interface::alpha_overlay_presenter::unregister(ctx, viewport_id);
        if hwnd != 0 {
            ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Close);
            runtime
                .overlay_hwnd
                .store(0, std::sync::atomic::Ordering::Relaxed);

            // Clear cached state so it can become visible again if re-opened
            ctx.data_mut(|d| {
                d.remove::<bool>(egui::Id::new(("overlay_first_frame", slot_idx)));
                d.remove::<Vec<
                    Option<(
                        Arc<crate::core::usecases::adaptive_inpaint::RepairPatch>,
                        egui::TextureHandle,
                    )>,
                >>(egui::Id::new(("adaptive_inpaint_texture", slot_idx)));
                d.remove::<CachedBlur>(egui::Id::new(("blur_background_texture", slot_idx)));
                d.remove::<CachedBackgroundColors>(egui::Id::new((
                    "sampled_background_colors",
                    slot_idx,
                )));
            });
            cancel_pending_blur(ctx, slot_idx);
        }
        return;
    }
    let visual_r = *runtime.visual_rect.lock();
    let r = visual_r.unwrap_or(rect.unwrap()).snap_to_pixels();

    let title = format!("Frame Overlay {}", slot_idx + 1);

    let model_arc_inner = model_arc.clone();
    let visual_rect_arc = runtime.visual_rect.clone();
    let hwnd_cache = runtime.overlay_hwnd.clone();
    let overlay_settings = settings.clone();
    let platform_svc = platform.clone();
    let last_frame_arc = runtime.last_frame.clone();
    let adaptive_state = runtime.adaptive_inpaint.clone();
    let diagnostics = runtime.diagnostics.clone();

    ctx.show_viewport_deferred(
        viewport_id,
        egui::ViewportBuilder::default()
            .with_title(&title)
            .with_decorations(false)
            .with_transparent(true)
            .with_visible(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(true)
            .with_active(false)
            .with_min_inner_size([snap_logical(MIN_REGION_WIDTH_PX, ppp), snap_logical(MIN_REGION_HEIGHT_PX, ppp)])
            .with_inner_size(egui::vec2(
                snap_logical(r.w, ppp),
                snap_logical(r.h, ppp),
            ))
            .with_position(egui::pos2(
                snap_logical(r.x, ppp),
                snap_logical(r.y, ppp),
            )),
        move |ctx, class| {
            crate::user_interface::font_loader_setup::setup_fonts(ctx);
            #[cfg(target_os = "windows")]
            crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
            if matches!(class, egui::ViewportClass::Embedded) {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let i18n = crate::user_interface::i18n::get_i18n(overlay_settings.ui_language);
                    ui.label(i18n.tr("Frame Viewer (Embedded)", "แสดงภาพภายในหน้าต่าง"));
                });
                return;
            }

            let first_frame = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new(("overlay_first_frame", slot_idx))))
                .is_none();

            #[cfg(target_os = "windows")]
            let legacy_color_key = {
                let Some(raw) = platform_svc.find_window_by_title(&format!("Frame Overlay {}", slot_idx + 1)) else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                };
                let fallback = crate::user_interface::alpha_overlay_presenter::register(
                    ctx, viewport_id, raw, overlay_settings.hide_from_capture,
                );
                hwnd_cache.store(raw, std::sync::atomic::Ordering::Relaxed);
                fallback
            };
            #[cfg(not(target_os = "windows"))]
            let legacy_color_key = false;
            if overlay_settings.inpaint_mode == crate::infrastructure::settings::InpaintMode::Adaptive {
                adaptive_state.lock().transparency_unavailable = legacy_color_key;
            }
            if first_frame {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(("overlay_first_frame", slot_idx)), false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }

            let current_rect = {
                let m = model_arc_inner.lock();
                m.slots.get(slot_idx).and_then(|s| s.rect)
            };
            if current_rect.is_none() {
                return;
            }
            let visual_r = *visual_rect_arc.lock();
            let dynamic_r = visual_r.unwrap_or(current_rect.unwrap()).snap_to_pixels();

            let target_pos = egui::pos2(
                snap_logical(dynamic_r.x, ppp),
                snap_logical(dynamic_r.y, ppp),
            );
            let target_size = egui::vec2(
                snap_logical(dynamic_r.w, ppp),
                snap_logical(dynamic_r.h, ppp),
            );

            let needs_set = ctx.input(|i| i.viewport().outer_rect).is_none_or(|or| {
                (or.min.x - target_pos.x).abs() > 0.6
                    || (or.min.y - target_pos.y).abs() > 0.6
                    || (or.width() - target_size.x).abs() > 0.6
                    || (or.height() - target_size.y).abs() > 0.6
            });

            if needs_set {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(target_pos));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
            }

            let painter = ctx.layer_painter(egui::LayerId::background());
            let full_rect = ctx.screen_rect();

            {
                let m = model_arc_inner.lock();
                if slot_idx < m.slots.len() {
                    let slot = &m.slots[slot_idx];
                    let show_overlay = slot.overlay_mode && !slot.last_translation.is_empty();
                    let ocr_lines    = slot.last_ocr_lines.clone();
                    let trans_lines  = slot.last_trans_lines.clone();
                    let fallback_text = slot.last_translation.clone();
                    let yolo_bubbles = slot.last_yolo_bubbles.clone();
                    let displayed_frame_hash = slot.displayed_frame_hash;
                    let language_version = slot.language_version;
                    drop(m);

                    let fallback_bg_array = overlay_settings.overlay_bg_color;
                    let sampled_bg_colors = if show_overlay && overlay_settings.inpaint_mode != crate::infrastructure::settings::InpaintMode::Manual {
                        if let Some(frame) = last_frame_arc.lock().as_ref() {
                            sampled_background_colors(ctx, slot_idx, frame, &ocr_lines, fallback_bg_array)
                        } else {
                            vec![]
                        }
                    } else { vec![] };
                    let adaptive = if show_overlay && !legacy_color_key && overlay_settings.inpaint_mode == crate::infrastructure::settings::InpaintMode::Adaptive {
                        let frame = last_frame_arc.lock().clone();
                        frame.filter(|f| super::adaptive_inpaint::frame_matches_translation_cached(&adaptive_state, f, displayed_frame_hash))
                            .and_then(|f| super::adaptive_inpaint::request(&adaptive_state, f, &ocr_lines, language_version, &overlay_settings.perf))
                    } else { None };
                    let blur_mode = overlay_settings.inpaint_mode == crate::infrastructure::settings::InpaintMode::Blur;
                    let blur_frame = if show_overlay && blur_mode {
                        // Blur the latest capture immediately; unlike an AI repair it
                        // does not need to wait for the displayed OCR frame hash.
                        last_frame_arc.lock().clone()
                    } else { None };
                    let blur_result = blur_frame.as_ref().and_then(|frame| blur_texture(ctx, slot_idx, frame, legacy_color_key));
                    let blur_revision = blur_result.as_ref().map_or(0, |(_, revision)| *revision);
                    let blur = blur_result.map(|(texture, _)| texture);
                    if !show_overlay || !blur_mode {
                        ctx.data_mut(|d| d.remove::<CachedBlur>(egui::Id::new(("blur_background_texture", slot_idx))));
                        cancel_pending_blur(ctx, slot_idx);
                    }
                    let repaired = adaptive.as_ref().map(|(_, patches)| repaired_lines(patches, &trans_lines)).unwrap_or_default();
                    #[cfg(target_os = "windows")]
                    let content_signature = overlay_signature(
                        &ocr_lines, &trans_lines, &yolo_bubbles, &fallback_text, show_overlay,
                        &overlay_settings, full_rect, ppp, &sampled_bg_colors,
                    ) ^ adaptive.as_ref().map_or(0, |(revision, _)| revision.wrapping_mul(0x9e3779b97f4a7c15))
                      ^ blur_revision.wrapping_mul(0x517cc1b727220a95);

                    if show_overlay {
                        if let Some((_, patches)) = adaptive.as_ref() {
                            let cache_id = egui::Id::new(("adaptive_inpaint_texture", slot_idx));
                            let mut cached = ctx.data(|d| d.get_temp::<Vec<Option<(Arc<crate::core::usecases::adaptive_inpaint::RepairPatch>, egui::TextureHandle)>>>(cache_id)).unwrap_or_default();
                            cached.resize_with(patches.len(), || None);
                            cached.truncate(patches.len());
                            // Cover only the missing source lines while other repairs in this
                            // translation block are available. Draw these before patches.
                            for (index, patch) in patches.iter().enumerate() {
                                if patch.is_some() || !repaired[index] { continue; }
                                let Some(line) = ocr_lines.get(index) else { continue; };
                                if ![line.x, line.y, line.w, line.h].iter().all(|v| v.is_finite()) || line.w <= 0.0 || line.h <= 0.0 { continue; }
                                let rect = egui::Rect::from_min_size(
                                    full_rect.min + egui::vec2((line.x - 2.0) / ppp, (line.y - 2.0) / ppp),
                                    egui::vec2((line.w + 4.0) / ppp, (line.h + 4.0) / ppp),
                                ).intersect(full_rect);
                                if rect.is_positive() {
                                    let bg = sampled_bg_colors.get(index).copied().unwrap_or(fallback_bg_array);
                                    painter.rect_filled(rect, 0.0, overlay_color(bg, legacy_color_key));
                                }
                            }
                            for (index, patch) in patches.iter().enumerate() {
                                let Some(patch) = patch.as_ref().filter(|_| repaired[index]) else { cached[index] = None; continue; };
                                let texture = if let Some((_, texture)) = cached[index].as_ref().filter(|(old_patch, _)| Arc::ptr_eq(old_patch, patch)) {
                                    texture.clone()
                                } else {
                                    let image = egui::ColorImage::from_rgba_unmultiplied([patch.width as usize, patch.height as usize], &patch.rgba);
                                    let texture = ctx.load_texture(format!("adaptive-inpaint-{slot_idx}-{index}"), image, egui::TextureOptions::LINEAR);
                                    cached[index] = Some((patch.clone(), texture.clone()));
                                    texture
                                };
                                let rect = egui::Rect::from_min_size(full_rect.min + egui::vec2(patch.x as f32 / ppp, patch.y as f32 / ppp), egui::vec2(patch.width as f32 / ppp, patch.height as f32 / ppp));
                                painter.image(texture.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                            }
                            ctx.data_mut(|d| d.insert_temp(cache_id, cached));
                        }
                        let overlay_bg_color = if blur_mode { egui::Color32::TRANSPARENT } else { overlay_color(overlay_settings.overlay_bg_color, legacy_color_key) };
                        let overlay_text_color = overlay_color(overlay_settings.overlay_text_color, legacy_color_key);
                        let text_outline = outline_style(&overlay_settings, legacy_color_key);
                        let overlay_padding = overlay_settings.overlay_padding;
                        let overlay_corner_radius = overlay_settings.overlay_corner_radius;

                        let has_positions = !ocr_lines.is_empty();

                        if has_positions {
                            let mut last_bottom_y = full_rect.top();

                            let mut idx = 0;
                            while idx < ocr_lines.len() {
                                let mut block_lines = vec![ocr_lines[idx].clone()];
                                let trans = trans_lines.get(idx).map(|s| s.as_str()).unwrap_or("").trim().to_string();

                                let (block_bg_color, block_text_color) = if overlay_settings.inpaint_mode != crate::infrastructure::settings::InpaintMode::Manual {
                                    let bg = sampled_bg_colors.get(idx).copied().unwrap_or(fallback_bg_array);
                                    let tc = crate::core::usecases::inpainting::contrast_text_color(bg);
                                    (
                                        if blur_mode || repaired.get(idx).copied().unwrap_or(false) { egui::Color32::TRANSPARENT } else { overlay_color(bg, legacy_color_key) },
                                        overlay_color(tc, legacy_color_key),
                                    )
                                } else {
                                    (overlay_bg_color, overlay_text_color)
                                };

                                let mut j = idx + 1;
                                while j < ocr_lines.len() {
                                    let next_trans = trans_lines.get(j).map(|s| s.as_str()).unwrap_or("").trim();
                                    if !next_trans.is_empty() {
                                        break; // next block starts
                                    }
                                    block_lines.push(ocr_lines[j].clone());
                                    j += 1;
                                }

                                if trans.is_empty() {
                                    idx = j;
                                    continue;
                                }

                                let display_text = super::thai_overlay_layout::display_text(&trans);
                                let full_text = crate::core::usecases::text_formatting_usecase::TextFormatter::wrap_thai_text(&display_text);

                                // Compute the tight bounding box of the OCR text characters
                                let mut text_union_rect: Option<egui::Rect> = None;
                                for line in &block_lines {
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(line.x / ppp, line.y / ppp),
                                        egui::vec2(line.w / ppp, line.h / ppp)
                                    );
                                    text_union_rect = Some(text_union_rect.map_or(r, |acc| acc.union(r)));
                                }

                                if let Some(base_rect) = text_union_rect {
                                    if blur.is_some() {
                                        for line in &block_lines {
                                            let source_rect = egui::Rect::from_min_size(
                                                full_rect.min + egui::vec2(line.x / ppp, line.y / ppp),
                                                egui::vec2(line.w / ppp, line.h / ppp),
                                            ).expand(8.0 / ppp);
                                            paint_background(&painter, source_rect, 0.0, block_bg_color, blur.as_ref(), full_rect);
                                        }
                                    }
                                    // 1. Try to find a matching YOLO bubble
                                    let mut matched_bubble_rect: Option<egui::Rect> = None;

                                    let separate_bubble_index = if !overlay_settings.smart_merge_enabled() && block_lines.len() == 1 {
                                        block_lines[0].bubble_idx.filter(|&index| index < yolo_bubbles.len())
                                    } else { None };

                                    // Primary: Use exact bubble index if available
                                    if overlay_settings.smart_merge_enabled() {
                                      if let Some(first_line) = block_lines.first() {
                                        if let Some(b_idx) = first_line.bubble_idx {
                                            if let Some(bubble) = yolo_bubbles.get(b_idx) {
                                                matched_bubble_rect = Some(egui::Rect::from_min_size(
                                                    egui::pos2(bubble.x / ppp, bubble.y / ppp),
                                                    egui::vec2(bubble.w / ppp, bubble.h / ppp)
                                                ));
                                            }
                                        }
                                      }
                                    }

                                    // Fallback: Use spatial intersection for raw OCR lines
                                    if overlay_settings.smart_merge_enabled() && matched_bubble_rect.is_none() {
                                        let center = base_rect.center();
                                        for bubble in &yolo_bubbles {
                                            let b_rect = egui::Rect::from_min_size(
                                                egui::pos2(bubble.x / ppp, bubble.y / ppp),
                                                egui::vec2(bubble.w / ppp, bubble.h / ppp)
                                            );
                                            // If the text center is inside the bubble, or there is significant overlap
                                            if b_rect.contains(center) || b_rect.intersects(base_rect) {
                                                matched_bubble_rect = Some(b_rect);
                                                break;
                                            }
                                        }
                                    }

                                    if overlay_settings.overlay_follow_text_geometry && matched_bubble_rect.is_none()
                                        && crate::user_interface::oriented_overlay::render(
                                            ctx, &painter, &block_lines, &full_text, &overlay_settings,
                                            ppp, if blur.is_some() { egui::Color32::TRANSPARENT } else { block_bg_color }, block_text_color, full_rect, idx, legacy_color_key,
                                        ) {
                                        last_bottom_y = last_bottom_y.max(base_rect.bottom());
                                        idx = j;
                                        continue;
                                    }

                                    // 2. Determine the final background rect
                                    let mut is_bubble_mode = false;
                                    let mut final_bg_rect = if let Some(b_rect) = matched_bubble_rect {
                                        is_bubble_mode = true;
                                        // Use the bubble exactly, but ensure it encompasses the text
                                        b_rect.union(base_rect)
                                    } else {
                                        // Fallback: OCR Full Page or no bubble detected
                                        if block_lines.len() > 1 {
                                            is_bubble_mode = true;
                                            // Add a bit more generous padding to simulate a bubble
                                            base_rect.expand(overlay_padding * 1.5)
                                        } else {
                                            // Single strip mode
                                            base_rect
                                        }
                                    };

                                    if overlay_settings.overlay_auto_font_size || separate_bubble_index.is_some() {
                                        let keep_source_position = overlay_settings.overlay_auto_font_size && overlay_settings.overlay_keep_source_position;
                                        let other_rects: Vec<egui::Rect> = ocr_lines.iter().enumerate()
                                            .filter(|(index, _)| *index < idx || *index >= j)
                                            .map(|(_, line)| egui::Rect::from_min_size(
                                                egui::pos2(line.x / ppp, line.y / ppp),
                                                egui::vec2(line.w / ppp, line.h / ppp),
                                            )).collect();
                                        let available = if let Some(bubble_idx) = separate_bubble_index {
                                            let bubble = &yolo_bubbles[bubble_idx];
                                            let bounds = egui::Rect::from_min_size(
                                                egui::pos2(bubble.x / ppp, bubble.y / ppp),
                                                egui::vec2(bubble.w / ppp, bubble.h / ppp),
                                            ).union(base_rect).intersect(full_rect);
                                            let siblings: Vec<_> = ocr_lines.iter().enumerate()
                                                .filter(|(index, line)| *index != idx && line.bubble_idx == Some(bubble_idx))
                                                .map(|(_, line)| egui::Rect::from_min_size(
                                                    egui::pos2(line.x / ppp, line.y / ppp),
                                                    egui::vec2(line.w / ppp, line.h / ppp),
                                                )).collect();
                                            separate_bubble_line_area(base_rect, bounds, &siblings)
                                        } else {
                                            let bounds = if keep_source_position {
                                                matched_bubble_rect.map_or(full_rect, |bubble| bubble.union(base_rect).intersect(full_rect))
                                            } else { full_rect };
                                            available_text_area(base_rect, bounds, &other_rects)
                                        };
                                        if !available.is_positive() {
                                            idx = j;
                                            continue;
                                        }
                                        let max_font = if overlay_settings.overlay_auto_font_size {
                                            auto_font_limit(&block_lines, ppp, overlay_settings.overlay_font_size)
                                        } else {
                                            overlay_settings.overlay_font_size.max(6.0)
                                        };
                                        let source_bg = base_rect.expand(overlay_padding * 1.5);
                                        let initial_w = if keep_source_position { source_bg.width() } else { final_bg_rect.width() };
                                        let desired_w = initial_w.max(max_font * 5.0).min(available.width());
                                        let requested_w = desired_w;
                                        let desired_w = if keep_source_position {
                                            fit_rect_at_source(base_rect, egui::vec2(desired_w, available.height()), available).width()
                                        } else { desired_w };
                                        let estimate = fit_text(ctx, &full_text, egui::vec2((desired_w - overlay_padding * 2.0).max(1.0), 100_000.0), max_font, block_text_color, egui::Align::Min);
                                        let height_limit = (base_rect.height() * 1.5).max(max_font * 6.0 + overlay_padding * 2.0);
                                        let initial_h = if keep_source_position { source_bg.height() } else { final_bg_rect.height() };
                                        let height_limit = if keep_source_position { available.height() } else { height_limit };
                                        let desired_h = initial_h.max(estimate.size().y + overlay_padding * 2.0).min(height_limit).min(available.height());
                                        final_bg_rect = if keep_source_position {
                                            fit_rect_at_source(base_rect, egui::vec2(desired_w, desired_h), available)
                                        } else {
                                            fit_rect(final_bg_rect.center(), egui::vec2(desired_w, desired_h), available)
                                        };
                                        if !final_bg_rect.is_positive() { idx = j; continue; }
                                        let mut padding = overlay_padding.min(final_bg_rect.width().min(final_bg_rect.height()).max(0.0) * 0.2);
                                        let content = (final_bg_rect.size() - egui::vec2(padding * 2.0, padding * 2.0)).max(egui::vec2(1.0, 1.0));
                                        let align = match overlay_settings.overlay_text_align {
                                            crate::infrastructure::settings::TextAlign::Left => egui::Align::Min,
                                            crate::infrastructure::settings::TextAlign::Center => egui::Align::Center,
                                            crate::infrastructure::settings::TextAlign::Right => egui::Align::Max,
                                        };
                                        let mut galley = fit_text(ctx, &full_text, content, max_font, block_text_color, align);
                                        if keep_source_position && (galley.elided || galley.size().x > content.x + 0.5 || galley.size().y > content.y + 0.5) {
                                            // Near a viewport edge, preserving the exact center can make
                                            // the symmetric area too small. Move only as much as needed
                                            // when that lets the complete translation fit.
                                            if let Some((fallback, fallback_padding, candidate)) = fit_complete_near_source(
                                                ctx, &full_text, base_rect, available, egui::vec2(requested_w, desired_h),
                                                overlay_padding, max_font, block_text_color, align,
                                            ) {
                                                final_bg_rect = fallback;
                                                padding = fallback_padding;
                                                galley = candidate;
                                            }
                                        }
                                        paint_background(&painter, final_bg_rect, overlay_corner_radius, block_bg_color, blur.as_ref(), full_rect);
                                        last_bottom_y = last_bottom_y.max(final_bg_rect.max.y);
                                        let x = match align {
                                            egui::Align::Min => final_bg_rect.left() + padding,
                                            egui::Align::Center => final_bg_rect.center().x,
                                            egui::Align::Max => final_bg_rect.right() - padding,
                                        };
                                        let y = final_bg_rect.center().y - galley.size().y / 2.0;
                                        let outline_margin = text_outline.map_or(0.0, |(width, _)| if width.is_finite() { width.clamp(0.0, 3.0) } else { 0.0 });
                                        let text_clip = final_bg_rect.expand(outline_margin).intersect(full_rect);
                                        paint_outlined_text(&painter.with_clip_rect(text_clip), egui::pos2(x, y), galley, block_text_color, text_outline);
                                    } else if is_bubble_mode {
                                        // --- Unified / Bubble Mode ---
                                        let bg_w = final_bg_rect.width().max(50.0);
                                        let font_size = overlay_settings.overlay_font_size;

                                        // Pre-layout to check height
                                        let align = match overlay_settings.overlay_text_align {
                                            crate::infrastructure::settings::TextAlign::Left => egui::Align::Min,
                                            crate::infrastructure::settings::TextAlign::Center => egui::Align::Center,
                                            crate::infrastructure::settings::TextAlign::Right => egui::Align::Max,
                                        };
                                        let galley = layout_overlay_text(ctx, &full_text, font_size, block_text_color, bg_w - overlay_padding * 2.0, align);

                                        // If text is taller than the bubble, expand the bubble downwards
                                        let required_h = galley.size().y + (overlay_padding * 2.0);
                                        if final_bg_rect.height() < required_h {
                                            final_bg_rect.set_bottom(final_bg_rect.top() + required_h);
                                        }

                                        // For generated bubbles (no YOLO), ensure minimum width based on text
                                        if matched_bubble_rect.is_none() && final_bg_rect.width() < galley.size().x + (overlay_padding * 2.0) {
                                            let diff = (galley.size().x + (overlay_padding * 2.0)) - final_bg_rect.width();
                                            final_bg_rect = final_bg_rect.expand2(egui::vec2(diff / 2.0, 0.0));
                                        }

                                        paint_background(&painter, final_bg_rect, overlay_corner_radius, block_bg_color, blur.as_ref(), full_rect);
                                        last_bottom_y = last_bottom_y.max(final_bg_rect.max.y);

                                        // PERFECT CENTERING
                                        let text_y = final_bg_rect.center().y - (galley.size().y / 2.0);
                                        let text_x = match overlay_settings.overlay_text_align {
                                            crate::infrastructure::settings::TextAlign::Left => final_bg_rect.left() + overlay_padding,
                                            crate::infrastructure::settings::TextAlign::Center => final_bg_rect.center().x,
                                            crate::infrastructure::settings::TextAlign::Right => final_bg_rect.right() - overlay_padding,
                                        };

                                        let text_pos = egui::pos2(text_x, text_y);
                                        paint_outlined_text(&painter, text_pos, galley, block_text_color, text_outline);

                                    } else {
                                        // --- Individual Strip Mode (Single Line, No Bubble) ---
                                        let line = &block_lines[0];
                                        let line_h_points = line.h / ppp;
                                        let font_size = overlay_settings.overlay_font_size.min(line_h_points * 1.2).max(8.0);
                                        let wrap_width = (line.w / ppp).max(30.0);

                                        let align = match overlay_settings.overlay_text_align {
                                            crate::infrastructure::settings::TextAlign::Left => egui::Align::Min,
                                            crate::infrastructure::settings::TextAlign::Center => egui::Align::Center,
                                            crate::infrastructure::settings::TextAlign::Right => egui::Align::Max,
                                        };
                                        let galley = layout_overlay_text(ctx, &full_text, font_size, block_text_color, wrap_width, align);

                                        let start_y = line.y / ppp;
                                        let bg_w = (line.w / ppp).max(galley.size().x + (overlay_padding * 2.0)).min(wrap_width + (overlay_padding * 2.0));
                                        let bg_h = (line.h / ppp).max(galley.size().y + overlay_padding);
                                        let bg = egui::Rect::from_min_size(
                                            egui::pos2((line.x / ppp) - overlay_padding/2.0, start_y - overlay_padding/4.0),
                                            egui::vec2(bg_w + overlay_padding, bg_h + overlay_padding/2.0),
                                        );

                                        last_bottom_y = last_bottom_y.max(bg.max.y);
                                        paint_background(&painter, bg, overlay_corner_radius, block_bg_color, blur.as_ref(), full_rect);

                                        if !galley.rows.is_empty() {
                                            // PERFECT CENTERING
                                            let text_y = bg.center().y - (galley.size().y / 2.0);
                                            let text_x = match overlay_settings.overlay_text_align {
                                                crate::infrastructure::settings::TextAlign::Left => bg.left() + overlay_padding/2.0,
                                                crate::infrastructure::settings::TextAlign::Center => bg.center().x,
                                                crate::infrastructure::settings::TextAlign::Right => bg.right() - overlay_padding/2.0,
                                            };

                                            let text_pos = egui::pos2(text_x, text_y);
                                            paint_outlined_text(&painter, text_pos, galley, block_text_color, text_outline);
                                        }
                                    }
                                }

                                idx = j;
                            }

                            // Extra lines
                            if trans_lines.len() > ocr_lines.len() {
                                let last = ocr_lines.last().unwrap();
                                let mut y = last_bottom_y + 4.0;
                                for extra in &trans_lines[ocr_lines.len()..] {
                                    if extra.trim().is_empty() { continue; }
                                    let wrap_width = (full_rect.width() - (last.x / ppp) + full_rect.left() - 8.0).max(100.0);
                                    let galley = ctx.fonts(|f| {
                                        f.layout(
                                            super::thai_overlay_layout::display_text(extra),
                                            egui::FontId::proportional(overlay_settings.overlay_font_size),
                                            overlay_text_color,
                                            wrap_width,
                                        )
                                    });
                                    let galley = super::thai_overlay_layout::position_marks(ctx, galley);
                                    let pos = egui::pos2(last.x / ppp, y);
                                    let bg = egui::Rect::from_min_size(
                                        pos - egui::vec2(overlay_padding, overlay_padding/2.0),
                                        galley.size() + egui::vec2(overlay_padding*2.0, overlay_padding),
                                    );
                                    paint_background(&painter, bg, overlay_corner_radius, overlay_bg_color, blur.as_ref(), full_rect);
                                    let line_h = galley.size().y;
                                    paint_outlined_text(&painter, pos, galley, overlay_text_color, text_outline);
                                    y += line_h + 4.0;
                                }
                            }
                        } else {
                            // Fallback
                            let font_size = overlay_settings.overlay_font_size;
                            let mut y = full_rect.top() + 8.0;
                            tracing::debug!("Rendering fallback text on full_rect: {:?}", full_rect);
                            for line in fallback_text.lines() {
                                if line.trim().is_empty() { continue; }
                                let wrap_width = full_rect.width() - 16.0;
                                let galley = ctx.fonts(|f| {
                                    let mut job = egui::text::LayoutJob::simple(
                                        super::thai_overlay_layout::display_text(line),
                                        egui::FontId::proportional(font_size),
                                        overlay_text_color,
                                        wrap_width
                                    );
                                    job.halign = match overlay_settings.overlay_text_align {
                                        crate::infrastructure::settings::TextAlign::Left => egui::Align::Min,
                                        crate::infrastructure::settings::TextAlign::Center => egui::Align::Center,
                                        crate::infrastructure::settings::TextAlign::Right => egui::Align::Max,
                                    };
                                    f.layout_job(job)
                                });
                                let galley = super::thai_overlay_layout::position_marks(ctx, galley);
                                let x = full_rect.left() + 8.0;
                                let pos = egui::pos2(x, y);
                                let bg = egui::Rect::from_min_size(
                                    pos - egui::vec2(overlay_padding, overlay_padding/2.0),
                                    galley.size() + egui::vec2(overlay_padding*2.0, overlay_padding),
                                );
                                tracing::debug!("Drawing fallback line at pos: {:?} with bg: {:?}", pos, bg);
                                paint_background(&painter, bg, overlay_corner_radius, overlay_bg_color, blur.as_ref(), full_rect);
                                let line_h = galley.size().y;
                                paint_outlined_text(&painter, pos, galley, overlay_text_color, text_outline);
                                y += line_h + 4.0;
                            }
                        }
                    }

                    if overlay_settings.show_yolo_debug_borders {
                        for bubble in &yolo_bubbles {
                            let rect = egui::Rect::from_min_size(
                                egui::pos2(bubble.x / ppp, bubble.y / ppp),
                                egui::vec2(bubble.w / ppp, bubble.h / ppp)
                            );
                            let stroke = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 0, 0));
                            painter.rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Outside);

                            let text_pos = egui::pos2(rect.min.x + 2.0, rect.min.y + 2.0);
                            let galley = ctx.fonts(|f| {
                                f.layout(
                                    "Bubble".to_string(),
                                    egui::FontId::proportional(10.0),
                                    egui::Color32::from_rgb(255, 0, 0),
                                    100.0,
                                )
                            });
                            let bg_rect = egui::Rect::from_min_size(
                                text_pos - egui::vec2(2.0, 1.0),
                                galley.size() + egui::vec2(4.0, 2.0)
                            );
                            painter.rect_filled(bg_rect, 2.0, egui::Color32::from_black_alpha(180));
                            painter.galley(text_pos, galley, egui::Color32::from_rgb(255, 255, 0));
                        }
                    }

                    // No border drawing here, it's handled by live_frame.rs

                    // Keep the overlay alive when there is active translation text.
                    // Without this, the deferred viewport only paints when explicitly
                    // woken up by the parent — causing it to freeze after the first frame.
                    if show_overlay {
                        diagnostics.lock().overlay_drawn(displayed_frame_hash);
                        ctx.request_repaint_after(std::time::Duration::from_millis(overlay_settings.realtime.overlay_refresh_ms));
                    }
                    #[cfg(target_os = "windows")]
                    crate::user_interface::alpha_overlay_presenter::request_if_changed(ctx, viewport_id, content_signature);
                }
            }
        },
    );
}

#[cfg(test)]
#[path = "overlay_layout_tests.rs"]
mod auto_layout_tests;
