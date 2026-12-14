//! Experimental text-aligned overlay using the OCR quadrilateral.
use crate::core::ports::OcrTextLine;
use crate::infrastructure::settings::{Settings, TextAlign};
use eframe::egui::{
    self, Color32, Pos2, Rect, Vec2,
    epaint::{ClippedShape, Primitive},
};
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

// Each viewport retains at most 128 blocks, each no larger than 64 KiB.
// This bounds the cache while letting the normal frame reuse GPU-ready meshes.
const MAX_CACHED_BLOCKS: usize = 128;
const MAX_CACHED_BYTES: usize = 64 * 1024;

#[derive(Clone)]
struct CachedBlock {
    signature: u64,
    meshes: Option<Vec<Arc<egui::Mesh>>>,
}

fn cache_id(ctx: &egui::Context, block_index: usize) -> egui::Id {
    egui::Id::new(("oriented_overlay_cache", ctx.viewport_id(), block_index))
}

fn cache_signature(
    ctx: &egui::Context,
    lines: &[OcrTextLine],
    text: &str,
    settings: &Settings,
    ppp: f32,
    bg: Color32,
    fg: Color32,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines.len().hash(&mut h);
    for line in lines {
        line.quad.is_some().hash(&mut h);
        if let Some(quad) = line.quad {
            for point in quad {
                for value in point {
                    value.to_bits().hash(&mut h);
                }
            }
        }
    }
    text.hash(&mut h);
    for value in [
        ppp,
        settings.overlay_padding,
        settings.overlay_font_size,
        settings.overlay_corner_radius,
        settings.overlay_text_outline_width,
    ] {
        value.to_bits().hash(&mut h);
    }
    settings.overlay_auto_font_size.hash(&mut h);
    settings.overlay_text_outline_enabled.hash(&mut h);
    settings.overlay_text_outline_color.hash(&mut h);
    (settings.overlay_text_align as u8).hash(&mut h);
    bg.to_array().hash(&mut h);
    fg.to_array().hash(&mut h);
    // Tessellated UVs depend on the current font atlas and its dimensions.
    ctx.fonts(|fonts| {
        let atlas = fonts.texture_atlas();
        (Arc::as_ptr(&atlas) as usize).hash(&mut h);
        atlas.lock().size().hash(&mut h);
    });
    h.finish()
}

struct Warp {
    corners: [Pos2; 4],
    width: f32,
    height: f32,
    // Projective coefficients for a unit square -> OCR quadrilateral.
    g: f32,
    h: f32,
}

impl Warp {
    fn new(corners: [Pos2; 4]) -> Option<Self> {
        let [a, b, c, d] = corners;
        if corners.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
            return None;
        }
        let x = b - a;
        let y = d - a;
        let width = x.length();
        let height = y.length();
        // Restrict this feature to horizontal text, not vertical manga columns.
        if width < 12.0 || height < 3.0 || width < height * 1.4 {
            return None;
        }
        let cross = x.x * y.y - x.y * y.x;
        if cross <= width * height * 0.3 {
            return None;
        }
        let angle = x.y.atan2(x.x);
        let skew = x.dot(y) / (width * height);
        let perspective = (b.distance(c) - height).abs() / height;
        if angle.abs() < 0.035 && skew.abs() < 0.08 && perspective < 0.1 {
            return None;
        }
        // Extreme or upside-down detections are too uncertain for automatic placement.
        if angle.abs() > 0.78 {
            return None;
        }

        let dx1 = b.x - c.x;
        let dx2 = d.x - c.x;
        let dx3 = a.x - b.x + c.x - d.x;
        let dy1 = b.y - c.y;
        let dy2 = d.y - c.y;
        let dy3 = a.y - b.y + c.y - d.y;
        let det = dx1 * dy2 - dx2 * dy1;
        let (g, h) = if dx3.abs() + dy3.abs() < 0.001 {
            (0.0, 0.0)
        } else if det.abs() > 1e-4 {
            ((dx3 * dy2 - dx2 * dy3) / det, (dx1 * dy3 - dx3 * dy1) / det)
        } else {
            return None;
        };
        if !g.is_finite() || !h.is_finite() || g.abs() > 0.5 || h.abs() > 0.5 {
            return None;
        }
        Some(Self {
            corners,
            width,
            height,
            g,
            h,
        })
    }

    fn map(&self, point: Pos2) -> Option<Pos2> {
        let [a, b, _, d] = self.corners;
        let u = point.x / self.width;
        let v = point.y / self.height;
        let denom = self.g * u + self.h * v + 1.0;
        if denom < 0.25 || !denom.is_finite() {
            return None;
        }
        let out = egui::pos2(
            ((b.x - a.x + self.g * b.x) * u + (d.x - a.x + self.h * d.x) * v + a.x) / denom,
            ((b.y - a.y + self.g * b.y) * u + (d.y - a.y + self.h * d.y) * v + a.y) / denom,
        );
        (out.x.is_finite() && out.y.is_finite()).then_some(out)
    }

    // Approximate inverse is sufficient to find the bounds of nearby OCR lines.
    fn inverse_affine(&self, point: Pos2) -> Option<Pos2> {
        let x = (self.corners[1] - self.corners[0]) / self.width;
        let y = (self.corners[3] - self.corners[0]) / self.height;
        let offset = point - self.corners[0];
        let det = x.x * y.y - x.y * y.x;
        if det.abs() < 0.3 {
            return None;
        }
        Some(egui::pos2(
            (offset.x * y.y - offset.y * y.x) / det,
            (x.x * offset.y - x.y * offset.x) / det,
        ))
    }
}

/// Returns false for ambiguous geometry so the normal renderer remains in use.
pub(super) fn render(
    ctx: &egui::Context,
    painter: &egui::Painter,
    lines: &[OcrTextLine],
    text: &str,
    settings: &Settings,
    ppp: f32,
    bg: Color32,
    fg: Color32,
    clip: Rect,
    block_index: usize,
    legacy_color_key: bool,
) -> bool {
    if lines.is_empty() || ppp <= 0.0 || settings.img_proc.deskew {
        return false;
    }
    let id = cache_id(ctx, block_index);
    let mut signature = cache_signature(ctx, lines, text, settings, ppp, bg, fg);
    if legacy_color_key {
        signature ^= u64::MAX;
    }
    if block_index < MAX_CACHED_BLOCKS {
        if let Some(cached) = ctx.data(|data| data.get_temp::<CachedBlock>(id)) {
            if cached.signature == signature {
                if let Some(meshes) = cached.meshes {
                    for mesh in meshes {
                        painter.with_clip_rect(clip).add(egui::Shape::mesh(mesh));
                    }
                    return true;
                }
                return false;
            }
        }
    }
    let meshes = build_meshes(ctx, lines, text, settings, ppp, bg, fg, legacy_color_key);
    if block_index < MAX_CACHED_BLOCKS {
        let bytes = meshes.as_ref().map_or(0, |meshes| {
            meshes
                .iter()
                .map(|mesh| {
                    mesh.vertices.len() * std::mem::size_of::<egui::epaint::Vertex>()
                        + mesh.indices.len() * std::mem::size_of::<u32>()
                })
                .sum::<usize>()
        });
        if bytes <= MAX_CACHED_BYTES {
            // Laying out glyphs can grow or replace the atlas, so fingerprint it again.
            let mut signature = cache_signature(ctx, lines, text, settings, ppp, bg, fg);
            if legacy_color_key {
                signature ^= u64::MAX;
            }
            ctx.data_mut(|data| {
                data.insert_temp(
                    id,
                    CachedBlock {
                        signature,
                        meshes: meshes.clone(),
                    },
                )
            });
        } else {
            ctx.data_mut(|data| data.remove::<CachedBlock>(id));
        }
    }
    let Some(meshes) = meshes else {
        return false;
    };
    for mesh in meshes {
        painter.with_clip_rect(clip).add(egui::Shape::mesh(mesh));
    }
    true
}

fn build_meshes(
    ctx: &egui::Context,
    lines: &[OcrTextLine],
    text: &str,
    settings: &Settings,
    ppp: f32,
    bg: Color32,
    fg: Color32,
    legacy_color_key: bool,
) -> Option<Vec<Arc<egui::Mesh>>> {
    let Some(reference) = lines.iter().filter_map(|line| line.quad).max_by(|a, b| {
        let length = |q: &[[f32; 2]; 4]| (q[1][0] - q[0][0]).hypot(q[1][1] - q[0][1]);
        length(a).total_cmp(&length(b))
    }) else {
        return None;
    };
    let corners = reference.map(|p| egui::pos2(p[0] / ppp, p[1] / ppp));
    let warp = Warp::new(corners)?;
    let mut bounds = Rect::NOTHING;
    let reference_angle = (corners[1] - corners[0]).angle();
    for line in lines {
        let quad = line.quad?;
        let points = quad.map(|p| egui::pos2(p[0] / ppp, p[1] / ppp));
        let angle = (points[1] - points[0]).angle();
        if (angle - reference_angle).abs() > 0.26 {
            return None;
        }
        for point in points {
            let local = warp.inverse_affine(point)?;
            bounds.extend_with(local);
        }
    }
    if !bounds.is_positive() {
        return None;
    }
    let pad = settings.overlay_padding.min(warp.height * 0.3).max(0.0);
    bounds = bounds.expand(pad);
    let font = if settings.overlay_auto_font_size {
        (warp.height * 0.95).clamp(6.0, settings.overlay_font_size.max(6.0))
    } else {
        settings.overlay_font_size.max(6.0)
    };
    let align = match settings.overlay_text_align {
        TextAlign::Left => egui::Align::Min,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::Max,
    };
    let content = (bounds.size() - Vec2::splat(pad * 2.0)).max(Vec2::splat(1.0));
    let galley = super::transparent_overlay_renderer::fit_text(ctx, text, content, font, fg, align);
    // Do not hide part of the translation just to force it into a narrow
    // detected line; the ordinary layout can provide more room.
    if galley.elided {
        return None;
    }
    let x = match align {
        egui::Align::Min => bounds.left() + pad,
        egui::Align::Center => bounds.center().x,
        egui::Align::Max => bounds.right() - pad,
    };
    let y = bounds.center().y - galley.size().y / 2.0;
    let mut shapes = vec![ClippedShape {
        clip_rect: Rect::EVERYTHING,
        shape: egui::Shape::rect_filled(bounds, settings.overlay_corner_radius, bg),
    }];
    let outline = super::transparent_overlay_renderer::outline_style(settings, legacy_color_key);
    shapes.extend(
        super::transparent_overlay_renderer::outlined_text_shapes(
            egui::pos2(x, y),
            galley,
            fg,
            outline,
        )
        .into_iter()
        .map(|shape| ClippedShape {
            clip_rect: Rect::EVERYTHING,
            shape,
        }),
    );
    let mut meshes = Vec::new();
    for primitive in ctx.tessellate(shapes, ppp) {
        let Primitive::Mesh(mut mesh) = primitive.primitive else {
            return None;
        };
        for vertex in &mut mesh.vertices {
            let mapped = warp.map(vertex.pos)?;
            vertex.pos = mapped;
        }
        meshes.push(Arc::new(mesh));
    }
    Some(meshes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projective_mapping_reproduces_all_four_corners() {
        let corners = [
            egui::pos2(10.0, 10.0),
            egui::pos2(110.0, 30.0),
            egui::pos2(108.0, 55.0),
            egui::pos2(8.0, 30.0),
        ];
        let warp = Warp::new(corners).unwrap();
        for (source, expected) in [
            (egui::pos2(0.0, 0.0), corners[0]),
            (egui::pos2(warp.width, 0.0), corners[1]),
            (egui::pos2(warp.width, warp.height), corners[2]),
            (egui::pos2(0.0, warp.height), corners[3]),
        ] {
            assert!(warp.map(source).unwrap().distance(expected) < 0.001);
        }
    }

    #[test]
    fn ignores_flat_vertical_and_invalid_geometry() {
        assert!(
            Warp::new([
                egui::pos2(0.0, 0.0),
                egui::pos2(100.0, 0.0),
                egui::pos2(100.0, 20.0),
                egui::pos2(0.0, 20.0)
            ])
            .is_none()
        );
        assert!(
            Warp::new([
                egui::pos2(0.0, 0.0),
                egui::pos2(10.0, 1.0),
                egui::pos2(10.0, 80.0),
                egui::pos2(0.0, 79.0)
            ])
            .is_none()
        );
        assert!(Warp::new([Pos2::ZERO; 4]).is_none());
    }

    #[test]
    fn angled_text_and_background_are_emitted_as_warped_meshes() {
        let ctx = egui::Context::default();
        crate::user_interface::font_loader_setup::setup_fonts(&ctx);
        let line = OcrTextLine {
            text: "Example".into(),
            x: 20.0,
            y: 20.0,
            w: 202.0,
            h: 60.0,
            quad: Some([[20.0, 20.0], [220.0, 60.0], [218.0, 80.0], [18.0, 40.0]]),
            ..Default::default()
        };
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            assert!(render(
                ctx,
                &painter,
                std::slice::from_ref(&line),
                "ข้อความภาษาไทย",
                &Settings::default(),
                1.0,
                Color32::BLACK,
                Color32::WHITE,
                Rect::EVERYTHING,
                0,
                false
            ));
            assert!(!render(
                ctx,
                &painter,
                std::slice::from_ref(&line),
                &"very long translation ".repeat(100),
                &Settings::default(),
                1.0,
                Color32::BLACK,
                Color32::WHITE,
                Rect::EVERYTHING,
                1,
                false
            ));
        });
        assert!(!out.shapes.is_empty());
        assert!(
            out.shapes
                .iter()
                .all(|s| matches!(s.shape, egui::Shape::Mesh(_)))
        );
    }

    #[test]
    fn outlined_angled_text_updates_warped_mesh_and_cache_signature() {
        let ctx = egui::Context::default();
        crate::user_interface::font_loader_setup::setup_fonts(&ctx);
        let line = OcrTextLine {
            quad: Some([[20.0, 20.0], [220.0, 60.0], [218.0, 80.0], [18.0, 40.0]]),
            ..Default::default()
        };
        let base = Settings::default();
        let mut outlined = base.clone();
        outlined.overlay_text_outline_enabled = true;
        outlined.overlay_text_outline_width = 1.5;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let lines = std::slice::from_ref(&line);
            assert_ne!(
                cache_signature(
                    ctx,
                    lines,
                    "text",
                    &base,
                    1.0,
                    Color32::TRANSPARENT,
                    Color32::WHITE
                ),
                cache_signature(
                    ctx,
                    lines,
                    "text",
                    &outlined,
                    1.0,
                    Color32::TRANSPARENT,
                    Color32::WHITE
                )
            );
            let plain = build_meshes(
                ctx,
                lines,
                "ข้อความไทย",
                &base,
                1.0,
                Color32::TRANSPARENT,
                Color32::WHITE,
                false,
            )
            .unwrap();
            let bordered = build_meshes(
                ctx,
                lines,
                "ข้อความไทย",
                &outlined,
                1.0,
                Color32::TRANSPARENT,
                Color32::WHITE,
                false,
            )
            .unwrap();
            assert!(
                bordered
                    .iter()
                    .map(|mesh| mesh.vertices.len())
                    .sum::<usize>()
                    > plain.iter().map(|mesh| mesh.vertices.len()).sum::<usize>()
            );
        });
    }

    #[test]
    fn reuses_meshes_until_geometry_or_color_changes() {
        let ctx = egui::Context::default();
        let line = OcrTextLine {
            quad: Some([[20.0, 20.0], [220.0, 60.0], [218.0, 80.0], [18.0, 40.0]]),
            ..Default::default()
        };
        let draw = |ctx: &egui::Context, bg| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            assert!(render(
                ctx,
                &painter,
                std::slice::from_ref(&line),
                "Short text",
                &Settings::default(),
                1.0,
                bg,
                Color32::WHITE,
                Rect::EVERYTHING,
                0,
                false
            ));
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| draw(ctx, Color32::BLACK));
        let cached = ctx
            .data(|data| data.get_temp::<CachedBlock>(cache_id(&ctx, 0)))
            .unwrap();
        let mesh = cached.meshes.unwrap()[0].clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| draw(ctx, Color32::BLACK));
        let same = ctx
            .data(|data| data.get_temp::<CachedBlock>(cache_id(&ctx, 0)))
            .unwrap();
        assert!(Arc::ptr_eq(&mesh, &same.meshes.unwrap()[0]));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            draw(ctx, Color32::DARK_GRAY)
        });
        let changed = ctx
            .data(|data| data.get_temp::<CachedBlock>(cache_id(&ctx, 0)))
            .unwrap();
        assert!(!Arc::ptr_eq(&mesh, &changed.meshes.unwrap()[0]));
    }

    #[test]
    #[ignore = "manual rendering performance comparison"]
    fn benchmark_cached_and_uncached_oriented_blocks() {
        let ctx = egui::Context::default();
        crate::user_interface::font_loader_setup::setup_fonts(&ctx);
        let line = OcrTextLine {
            quad: Some([[20.0, 20.0], [220.0, 60.0], [218.0, 80.0], [18.0, 40.0]]),
            ..Default::default()
        };
        let draw = |cached: bool| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for index in 0..30 {
                    assert!(render(
                        ctx,
                        &painter,
                        std::slice::from_ref(&line),
                        "ข้อความภาษาไทย",
                        &Settings::default(),
                        1.0,
                        Color32::BLACK,
                        Color32::WHITE,
                        Rect::EVERYTHING,
                        index + if cached { 0 } else { MAX_CACHED_BLOCKS },
                        false
                    ));
                }
            });
        };
        draw(true);
        let started = std::time::Instant::now();
        for _ in 0..15 {
            draw(false);
        }
        let uncached = started.elapsed();
        let started = std::time::Instant::now();
        for _ in 0..15 {
            draw(true);
        }
        let cached = started.elapsed();
        eprintln!("450 blocks: uncached={uncached:?}, cached={cached:?}");
    }
}
