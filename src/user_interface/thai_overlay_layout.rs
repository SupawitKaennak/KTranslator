//! Shape Thai clusters using the same OpenType font used by egui.
//!
//! egui lays out individual characters, so it cannot select contextual Thai
//! glyph variants. Rustybuzz provides the substitutions and positioning; the
//! resulting glyphs are rasterized into egui's existing font atlas.
use ab_glyph::{Font, FontRef, GlyphId};
use eframe::egui::{self, text::Galley};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, Weak},
};

const THAI_FONT: &[u8] = include_bytes!("../../assets/fonts/NotoSansThai.ttf");
type Atlas = egui::epaint::mutex::Mutex<egui::epaint::TextureAtlas>;

#[derive(Clone, Copy)]
struct RasterGlyph {
    offset: egui::Vec2,
    size: egui::Vec2,
    min: [u16; 2],
    max: [u16; 2],
}

#[derive(Default)]
struct GlyphCache {
    atlas: Weak<Atlas>,
    entries: HashMap<(u16, u32, u32), RasterGlyph>,
}
static GLYPHS: LazyLock<Mutex<GlyphCache>> = LazyLock::new(|| Mutex::new(GlyphCache::default()));

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0e31 | 0x0e34..=0x0e3a | 0x0e47..=0x0e4e)
}

/// Normalize SARA AM for egui's one-character-per-glyph layout. This is used
/// only for display; the stored translation is not modified.
pub(super) fn display_text(text: &str) -> String {
    let mut out = Vec::with_capacity(text.chars().count());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let decomposed = ch == '\u{0e4d}' && chars.peek() == Some(&'\u{0e32}');
        if ch == '\u{0e33}' || decomposed {
            if decomposed {
                chars.next();
            }
            let mut insert = out.len();
            while insert > 0 && matches!(out[insert - 1] as u32, 0x0e48..=0x0e4c) {
                insert -= 1;
            }
            out.insert(insert, '\u{0e4d}');
            while chars
                .peek()
                .is_some_and(|ch| matches!(*ch as u32, 0x0e48..=0x0e4c))
            {
                out.push(chars.next().unwrap());
            }
            out.push('\u{0e32}');
        } else {
            out.push(ch);
        }
    }
    out.into_iter().collect()
}

fn rasterize(
    atlas: &Arc<Atlas>,
    cache: &mut GlyphCache,
    font: &FontRef<'_>,
    id: u16,
    pixel_size: u32,
    ppp: f32,
) -> Option<RasterGlyph> {
    let key = (id, pixel_size, ppp.to_bits());
    if let Some(glyph) = cache.entries.get(&key) {
        return Some(*glyph);
    }
    let glyph = font.outline_glyph(
        GlyphId(id).with_scale_and_position(pixel_size as f32, ab_glyph::point(0.0, 0.0)),
    )?;
    let bb = glyph.px_bounds();
    let (width, height) = (bb.width() as usize, bb.height() as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let mut atlas = atlas.lock();
    if width > atlas.size()[0] {
        return None;
    }
    let ((x, y), image) = atlas.allocate((width, height));
    glyph.draw(|gx, gy, coverage| image[(x + gx as usize, y + gy as usize)] = coverage);
    let raster = RasterGlyph {
        offset: egui::vec2(bb.min.x, bb.min.y) / ppp,
        size: egui::vec2(width as f32, height as f32) / ppp,
        min: [x as u16, y as u16],
        max: [(x + width) as u16, (y + height) as u16],
    };
    cache.entries.insert(key, raster);
    Some(raster)
}

/// Apply shaping to each consonant and its marks without changing row wrapping.
pub(super) fn position_marks(ctx: &egui::Context, mut galley: Arc<Galley>) -> Arc<Galley> {
    if !galley.job.text.chars().any(is_mark) {
        return galley;
    }
    let Some(face) = rustybuzz::Face::from_slice(THAI_FONT, 0) else {
        return galley;
    };
    let Ok(font) = FontRef::try_from_slice(THAI_FONT) else {
        return galley;
    };
    let atlas = ctx.fonts(|fonts| fonts.texture_atlas());
    let mut cache = GLYPHS.lock().unwrap_or_else(|error| error.into_inner());
    if !cache
        .atlas
        .upgrade()
        .is_some_and(|old| Arc::ptr_eq(&old, &atlas))
    {
        cache.entries.clear();
        cache.atlas = Arc::downgrade(&atlas);
    }
    let result = Arc::make_mut(&mut galley);
    let ppp = result.pixels_per_point;
    let mut added_height = 0.0;
    let mut bounds = egui::Rect::NOTHING;
    for row in &mut result.rows {
        let mut vertices = Vec::with_capacity(row.glyphs.len());
        let mut vertex = row.visuals.glyph_vertex_range.start;
        for glyph in &row.glyphs {
            vertices.push(vertex);
            if !glyph.uv_rect.is_nothing() {
                vertex += 4;
            }
        }
        let mut i = 0;
        while i < row.glyphs.len() {
            if !matches!(row.glyphs[i].chr as u32, 0x0e01..=0x0e2e) {
                i += 1;
                continue;
            }
            let mut indices = vec![i];
            let mut next = i + 1;
            while next < row.glyphs.len() {
                let ch = row.glyphs[next].chr;
                if ch == '\u{2060}' {
                    next += 1;
                    continue;
                }
                if !is_mark(ch) {
                    break;
                }
                indices.push(next);
                next += 1;
            }
            if indices.len() > 1 {
                let text: String = indices.iter().map(|&idx| row.glyphs[idx].chr).collect();
                let mut buffer = rustybuzz::UnicodeBuffer::new();
                buffer.push_str(&text);
                buffer.guess_segment_properties();
                let shaped = rustybuzz::shape(&face, &[], buffer);
                // Thai marks are zero-advance and normally map one-to-one. If a
                // malformed cluster produces a different count, keep egui's layout.
                if shaped.glyph_infos().len() == indices.len() {
                    for (n, &index) in indices.iter().enumerate() {
                        let glyph = &mut row.glyphs[index];
                        let shaped_id = shaped.glyph_infos()[n].glyph_id as u16;
                        let position = shaped.glyph_positions()[n];
                        let size = result.job.sections[glyph.section_index as usize]
                            .format
                            .font_id
                            .size;
                        // egui first scales the requested em size by the font's
                        // ascent/descent height before handing it to ab_glyph.
                        // Use that same physical size for substituted glyphs.
                        let font_height = face.ascender() as f32 - face.descender() as f32;
                        let pixel_size = (size * ppp * font_height / face.units_per_em() as f32)
                            .round()
                            .max(1.0) as u32;
                        let factor = pixel_size as f32 / ppp / font_height;
                        let delta = egui::vec2(
                            (position.x_offset as f32 * factor * ppp).round() / ppp,
                            -(position.y_offset as f32 * factor * ppp).round() / ppp,
                        );
                        let original_id = face.glyph_index(glyph.chr).map(|id| id.0);
                        let replacement = if original_id != Some(shaped_id) {
                            rasterize(&atlas, &mut cache, &font, shaped_id, pixel_size, ppp)
                        } else {
                            None
                        };
                        if !glyph.uv_rect.is_nothing() {
                            let quad = &mut row.visuals.mesh.vertices
                                [vertices[index]..vertices[index] + 4];
                            if let Some(raster) = replacement {
                                glyph.uv_rect.offset = raster.offset;
                                glyph.uv_rect.size = raster.size;
                                glyph.uv_rect.min = raster.min;
                                glyph.uv_rect.max = raster.max;
                                let start = glyph.pos + delta + raster.offset;
                                let min = egui::pos2(
                                    (start.x * ppp).round() / ppp,
                                    (start.y * ppp).round() / ppp,
                                );
                                let max = min + raster.size;
                                let uv_min = egui::pos2(raster.min[0] as f32, raster.min[1] as f32);
                                let uv_max = egui::pos2(raster.max[0] as f32, raster.max[1] as f32);
                                for (v, (pos, uv)) in quad.iter_mut().zip([
                                    (min, uv_min),
                                    (egui::pos2(max.x, min.y), egui::pos2(uv_max.x, uv_min.y)),
                                    (egui::pos2(min.x, max.y), egui::pos2(uv_min.x, uv_max.y)),
                                    (max, uv_max),
                                ]) {
                                    v.pos = pos;
                                    v.uv = uv;
                                }
                            } else {
                                for v in quad {
                                    v.pos += delta;
                                }
                            }
                        }
                        glyph.pos += delta;
                    }
                }
            }
            i = next;
        }
        row.visuals.mesh_bounds = row.visuals.mesh.calc_bounds();
        let top = ((row.rect.top() - row.visuals.mesh_bounds.top()).max(0.0) * ppp).ceil() / ppp;
        let bottom =
            ((row.visuals.mesh_bounds.bottom() - row.rect.bottom()).max(0.0) * ppp).ceil() / ppp;
        let shift = added_height + top;
        for glyph in &mut row.glyphs {
            glyph.pos.y += shift;
        }
        for vertex in &mut row.visuals.mesh.vertices {
            vertex.pos.y += shift;
        }
        row.visuals.mesh_bounds = row.visuals.mesh.calc_bounds();
        row.rect.min.y += added_height;
        row.rect.max.y += added_height + top + bottom;
        added_height += top + bottom;
        bounds = bounds.union(row.visuals.mesh_bounds);
    }
    result.rect.max.y += added_height;
    result.mesh_bounds = bounds;
    galley
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sara_am_reorders_only_the_display_copy() {
        assert_eq!(display_text("น้ำ กำ"), "น\u{0e4d}้\u{0e32} ก\u{0e4d}\u{0e32}");
    }

    #[test]
    fn sara_am_encodings_and_misordered_tone_render_identically() {
        let expected = display_text("น้ำมัน");
        for input in [
            "น\u{0e49}\u{0e4d}\u{0e32}มัน",
            "นำ\u{0e49}มัน",
            "น\u{0e4d}\u{0e32}\u{0e49}มัน",
        ] {
            assert_eq!(display_text(input), expected, "input: {input:?}");
        }
        assert_eq!(display_text("น\u{0e49}\u{0e4d}"), "น\u{0e49}\u{0e4d}");
    }

    #[test]
    fn thai_shaping_selects_the_contextual_font_glyphs() {
        let ctx = egui::Context::default();
        crate::user_interface::font_loader_setup::setup_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let text = display_text("ปี่ น้ำ ผู้ชาย อยู่ที่นี่");
            let raw = ctx.fonts(|f| {
                f.layout_no_wrap(text, egui::FontId::proportional(24.0), egui::Color32::WHITE)
            });
            let shaped = position_marks(ctx, raw.clone());
            let first_vowel = raw.rows[0].glyphs.iter().position(|g| g.chr == 'ี').unwrap();
            // This cluster requires a substituted vowel; moving the unshaped
            // glyph alone does not implement the font's Thai shaping rules.
            assert_ne!(
                raw.rows[0].glyphs[first_vowel].uv_rect.min,
                shaped.rows[0].glyphs[first_vowel].uv_rect.min
            );
            assert!(shaped.mesh_bounds.top() >= shaped.rect.top() - 0.01);
            assert!(shaped.mesh_bounds.bottom() <= shaped.rect.bottom() + 0.01);
        });
    }

    #[test]
    fn substituted_marks_match_egui_font_scale_and_do_not_overlap() {
        let font = FontRef::try_from_slice(THAI_FONT).unwrap();
        let face = rustybuzz::Face::from_slice(THAI_FONT, 0).unwrap();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            crate::user_interface::font_loader_setup::setup_fonts(&ctx);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                for text in ["ปี่", "น้ำ", "ที่"] {
                    let raw = ctx.fonts(|f| {
                        f.layout_no_wrap(
                            display_text(text),
                            egui::FontId::proportional(24.0),
                            egui::Color32::WHITE,
                        )
                    });
                    let shaped = position_marks(ctx, raw);
                    let row = &shaped.rows[0];
                    let ppp = shaped.pixels_per_point;
                    let size = (24.0 * ppp * (face.ascender() as f32 - face.descender() as f32)
                        / face.units_per_em() as f32)
                        .round();
                    let mut buffer = rustybuzz::UnicodeBuffer::new();
                    buffer.push_str(
                        &row.glyphs
                            .iter()
                            .filter(|g| is_mark(g.chr) || matches!(g.chr as u32, 0x0e01..=0x0e2e))
                            .map(|g| g.chr)
                            .collect::<String>(),
                    );
                    buffer.guess_segment_properties();
                    let expected = rustybuzz::shape(&face, &[], buffer);
                    let tone = row
                        .glyphs
                        .iter()
                        .position(|g| matches!(g.chr as u32, 0x0e48..=0x0e4b))
                        .unwrap();
                    let glyph_id = expected.glyph_infos()[tone].glyph_id as u16;
                    let outline = font
                        .outline_glyph(GlyphId(glyph_id).with_scale(size))
                        .unwrap()
                        .px_bounds();
                    assert_eq!(
                        (row.glyphs[tone].uv_rect.size.x * ppp).round(),
                        outline.width()
                    );
                    assert_eq!(
                        (row.glyphs[tone].uv_rect.size.y * ppp).round(),
                        outline.height()
                    );
                    let rect = |idx: usize| {
                        let start = row.visuals.glyph_vertex_range.start
                            + row.glyphs[..idx]
                                .iter()
                                .filter(|g| !g.uv_rect.is_nothing())
                                .count()
                                * 4;
                        egui::Rect::from_min_max(
                            row.visuals.mesh.vertices[start].pos,
                            row.visuals.mesh.vertices[start + 3].pos,
                        )
                    };
                    let vowel = row
                        .glyphs
                        .iter()
                        .position(|g| matches!(g.chr as u32, 0x0e34..=0x0e37 | 0x0e4d))
                        .unwrap();
                    assert!(
                        rect(tone).bottom() <= rect(vowel).top() + 1.0 / ppp,
                        "{text} at {scale}"
                    );
                }
            });
        }
    }
}
