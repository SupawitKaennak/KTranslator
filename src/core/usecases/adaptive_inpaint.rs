//! Mask source text and prepare a transparent, locally repaired overlay patch.
use crate::core::ports::{FrameRgba, OcrTextLine};

pub(crate) const PADDING: i32 = 16;
pub(crate) const MAX_DIMENSION: usize = 2048;
const MAX_PIXELS: usize = 4_000_000;
pub(crate) const MAX_MASK_PIXELS: usize = 500_000;

#[derive(Clone, Debug)]
pub struct RepairRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub mask: Vec<u8>,
    /// Undilated detected pixels, retained so overly wide padding can be reduced.
    pub(crate) core_mask: Option<Vec<u8>>,
    pub textured: bool,
}

#[derive(Clone, Debug)]
pub struct RepairPatch {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Only repaired pixels are opaque; all other pixels show the live screen.
    pub rgba: Vec<u8>,
}

/// Bounds of a native-scale 512px context crop that contains the source crop.
pub(crate) fn hayai_context_bounds(
    frame_width: u32,
    frame_height: u32,
    region: (u32, u32, u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    let (x, y, width, height) = region;
    if width == 0
        || height == 0
        || x.checked_add(width)? > frame_width
        || y.checked_add(height)? > frame_height
    {
        return None;
    }
    let out_w = width.max(512).min(frame_width);
    let out_h = height.max(512).min(frame_height);
    let left = ((u64::from(x) * 2 + u64::from(width)).saturating_sub(u64::from(out_w)) / 2) as u32;
    let top = ((u64::from(y) * 2 + u64::from(height)).saturating_sub(u64::from(out_h)) / 2) as u32;
    Some((
        left.min(frame_width - out_w),
        top.min(frame_height - out_h),
        out_w,
        out_h,
    ))
}

/// Keep the original mask intact while providing Hayai with nearby artwork.
pub(crate) fn hayai_context(frame: &FrameRgba, region: &RepairRegion) -> Option<RepairRegion> {
    let (x, y, width, height) = hayai_context_bounds(
        frame.width,
        frame.height,
        (region.x, region.y, region.width, region.height),
    )?;
    let frame_len = (frame.width as usize)
        .checked_mul(frame.height as usize)?
        .checked_mul(4)?;
    if frame.data.len() != frame_len
        || region.mask.len() != (region.width as usize).checked_mul(region.height as usize)?
    {
        return None;
    }
    let len = (width as usize).checked_mul(height as usize)?;
    if len > MAX_PIXELS || width as usize > MAX_DIMENSION || height as usize > MAX_DIMENSION {
        return None;
    }
    let mut rgb = vec![0; len * 3];
    for row in 0..height as usize {
        for col in 0..width as usize {
            let src = (((y as usize + row) * frame.width as usize) + x as usize + col) * 4;
            let dst = (row * width as usize + col) * 3;
            rgb[dst..dst + 3].copy_from_slice(&frame.data[src..src + 3]);
        }
    }
    let mut mask = vec![0; len];
    for row in 0..region.height as usize {
        let src = row * region.width as usize;
        let dst = (region.y as usize - y as usize + row) * width as usize + region.x as usize
            - x as usize;
        mask[dst..dst + region.width as usize]
            .copy_from_slice(&region.mask[src..src + region.width as usize]);
    }
    Some(RepairRegion {
        x,
        y,
        width,
        height,
        rgb,
        mask,
        core_mask: None,
        textured: region.textured,
    })
}

/// Restrict a context-sized model result back to the original OCR crop.
pub(crate) fn crop_patch(patch: &RepairPatch, region: &RepairRegion) -> Option<RepairPatch> {
    let dx = region.x.checked_sub(patch.x)?;
    let dy = region.y.checked_sub(patch.y)?;
    if dx.checked_add(region.width)? > patch.width
        || dy.checked_add(region.height)? > patch.height
        || patch.rgba.len()
            != (patch.width as usize)
                .checked_mul(patch.height as usize)?
                .checked_mul(4)?
    {
        return None;
    }
    let mut rgba = vec![
        0;
        (region.width as usize)
            .checked_mul(region.height as usize)?
            .checked_mul(4)?
    ];
    for row in 0..region.height as usize {
        let src = ((dy as usize + row) * patch.width as usize + dx as usize) * 4;
        let dst = row * region.width as usize * 4;
        rgba[dst..dst + region.width as usize * 4]
            .copy_from_slice(&patch.rgba[src..src + region.width as usize * 4]);
    }
    Some(RepairPatch {
        x: region.x,
        y: region.y,
        width: region.width,
        height: region.height,
        rgba,
    })
}

#[derive(Default)]
pub struct AdaptiveState {
    pub(crate) key: u64,
    pub(crate) busy: bool,
    pub(crate) finished: bool,
    pub(crate) revision: u64,
    /// One independent patch per OCR line. A failed line does not discard others.
    pub(crate) patches: Vec<Option<std::sync::Arc<RepairPatch>>>,
    pub(crate) progress: AdaptiveProgress,
    pub(crate) transparency_unavailable: bool,
    pub(crate) repair_hash_memo: Option<RepairHashMemo>,
    pub(crate) frame_hash_memo: Option<FrameHashMemo>,
}

/// Weak references avoid retaining a full screenshot merely for memoization.
pub(crate) struct RepairHashMemo {
    pub(crate) frame: std::sync::Weak<Vec<u8>>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) version: u32,
    pub(crate) model_key: String,
    pub(crate) geometry: Vec<[u32; 4]>,
    pub(crate) key: u64,
}

pub(crate) struct FrameHashMemo {
    pub(crate) frame: std::sync::Weak<Vec<u8>>,
    pub(crate) hash: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptivePhase {
    #[default]
    Waiting,
    Queued,
    FastRepair,
    LoadingInpaint,
    Inpainting,
    Finished,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct AdaptiveProgress {
    pub phase: AdaptivePhase,
    pub total: usize,
    pub processed: usize,
    pub rejected: usize,
    pub broad_masks: usize,
    pub tightened_masks: usize,
    pub unavailable_masks: usize,
    pub ai_repaired: usize,
    pub errors: usize,
    pub cpu_fallback: bool,
    pub missing_inpaint_model: bool,
    pub error_message: Option<String>,
}

impl AdaptiveState {
    pub fn progress(&self) -> (AdaptiveProgress, usize) {
        (
            self.progress.clone(),
            self.patches.iter().filter(|p| p.is_some()).count(),
        )
    }

    /// Invalidate old results without freeing the worker slot while it runs.
    pub fn retry(&mut self) {
        self.key = !self.key;
        self.finished = false;
        self.patches.clear();
        self.revision = self.revision.wrapping_add(1);
        self.progress = AdaptiveProgress::default();
    }
}

fn box_in_frame(line: &OcrTextLine, width: i32, height: i32) -> Option<(i32, i32, i32, i32)> {
    if ![line.x, line.y, line.w, line.h]
        .iter()
        .all(|v| v.is_finite())
        || line.w <= 0.0
        || line.h <= 0.0
    {
        return None;
    }
    let x0 = (line.x.floor() as i32).clamp(0, width);
    let y0 = (line.y.floor() as i32).clamp(0, height);
    let x1 = ((line.x + line.w).ceil() as i32).clamp(0, width);
    let y1 = ((line.y + line.h).ceil() as i32).clamp(0, height);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// Require a nearly uniform ring around the OCR box before trusting the quick
/// color-based mask. Busy artwork must instead wait for AI.
pub fn has_solid_context(
    region: &RepairRegion,
    line: &OcrTextLine,
    all_lines: &[OcrTextLine],
) -> bool {
    let w = region.width as usize;
    let h = region.height as usize;
    if region.rgb.len() != w.saturating_mul(h).saturating_mul(3) {
        return false;
    }
    let x0 = (line.x.floor() as i64)
        .saturating_sub(region.x as i64)
        .saturating_sub(3)
        .clamp(0, w as i64) as usize;
    let y0 = (line.y.floor() as i64)
        .saturating_sub(region.y as i64)
        .saturating_sub(3)
        .clamp(0, h as i64) as usize;
    let x1 = ((line.x + line.w).ceil() as i64)
        .saturating_sub(region.x as i64)
        .saturating_add(3)
        .clamp(0, w as i64) as usize;
    let y1 = ((line.y + line.h).ceil() as i64)
        .saturating_sub(region.y as i64)
        .saturating_add(3)
        .clamp(0, h as i64) as usize;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    let exclusions: Vec<_> = all_lines
        .iter()
        .filter(|other| {
            [other.x, other.y, other.w, other.h]
                .iter()
                .all(|v| v.is_finite())
                && other.w > 0.0
                && other.h > 0.0
        })
        .map(|other| {
            let left = (other.x.floor() as i64)
                .saturating_sub(region.x as i64)
                .saturating_sub(3)
                .clamp(0, w as i64) as usize;
            let top = (other.y.floor() as i64)
                .saturating_sub(region.y as i64)
                .saturating_sub(3)
                .clamp(0, h as i64) as usize;
            let right = ((other.x + other.w).ceil() as i64)
                .saturating_sub(region.x as i64)
                .saturating_add(3)
                .clamp(0, w as i64) as usize;
            let bottom = ((other.y + other.h).ceil() as i64)
                .saturating_sub(region.y as i64)
                .saturating_add(3)
                .clamp(0, h as i64) as usize;
            (left, top, right, bottom)
        })
        .filter(|&(l, t, r, b)| r > l && b > t)
        .collect();
    let mut samples = Vec::new();
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                continue;
            }
            if exclusions
                .iter()
                .any(|&(l, t, r, b)| x >= l && x < r && y >= t && y < b)
            {
                continue;
            }
            let i = (y * w + x) * 3;
            samples.push([region.rgb[i], region.rgb[i + 1], region.rgb[i + 2]]);
        }
    }
    if samples.len() < 64 {
        return false;
    }
    let mut median = [0u8; 3];
    for c in 0..3 {
        let mut values: Vec<u8> = samples.iter().map(|p| p[c]).collect();
        values.sort_unstable();
        median[c] = values[values.len() / 2];
    }
    let different = samples
        .iter()
        .filter(|p| (0..3).any(|c| (p[c] as i16 - median[c] as i16).abs() > 18))
        .count();
    different * 100 <= samples.len() * 2
}

/// Detect high-contrast strokes inside the OCR bounds. The mask is deliberately
/// restricted to those bounds; it cannot erase unrelated areas of the screen.
pub fn prepare(frame: &FrameRgba, lines: &[OcrTextLine]) -> Option<RepairRegion> {
    let fw = i32::try_from(frame.width).ok()?;
    let fh = i32::try_from(frame.height).ok()?;
    if fw <= 0
        || fh <= 0
        || frame.data.len()
            != (frame.width as usize)
                .checked_mul(frame.height as usize)?
                .checked_mul(4)?
    {
        return None;
    }
    let boxes: Vec<_> = lines
        .iter()
        .filter_map(|line| box_in_frame(line, fw, fh))
        .collect();
    if boxes.is_empty() {
        return None;
    }
    let x0 = (boxes.iter().map(|b| b.0).min()? - PADDING).max(0);
    let y0 = (boxes.iter().map(|b| b.1).min()? - PADDING).max(0);
    let x1 = (boxes.iter().map(|b| b.2).max()? + PADDING).min(fw);
    let y1 = (boxes.iter().map(|b| b.3).max()? + PADDING).min(fh);
    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;
    let len = w.checked_mul(h)?;
    if len == 0 || len > MAX_PIXELS || w > MAX_DIMENSION || h > MAX_DIMENSION {
        return None;
    }
    let mut rgb = vec![0; len * 3];
    for y in 0..h {
        for x in 0..w {
            let src = (((y0 as usize + y) * frame.width as usize) + x0 as usize + x) * 4;
            let dst = (y * w + x) * 3;
            rgb[dst..dst + 3].copy_from_slice(&frame.data[src..src + 3]);
        }
    }
    let mut mask = vec![0u8; len];
    let mut textured = false;
    for (bx0, by0, bx1, by1) in boxes {
        let (lx0, ly0, lx1, ly1) = (
            (bx0 - x0) as usize,
            (by0 - y0) as usize,
            (bx1 - x0) as usize,
            (by1 - y0) as usize,
        );
        let mut samples = Vec::<[u8; 3]>::new();
        let ring_x0 = lx0.saturating_sub(3);
        let ring_y0 = ly0.saturating_sub(3);
        let ring_x1 = (lx1 + 3).min(w - 1);
        let ring_y1 = (ly1 + 3).min(h - 1);
        let mut push = |x: usize, y: usize| {
            let p = (y * w + x) * 3;
            samples.push([rgb[p], rgb[p + 1], rgb[p + 2]]);
        };
        for x in (ring_x0..=ring_x1).step_by(2) {
            push(x, ring_y0);
            push(x, ring_y1);
        }
        for y in (ring_y0..=ring_y1).step_by(2) {
            push(ring_x0, y);
            push(ring_x1, y);
        }
        if samples.is_empty() {
            continue;
        }
        let mut bg = [0u8; 3];
        for c in 0..3 {
            let mut values: Vec<_> = samples.iter().map(|p| p[c]).collect();
            values.sort_unstable();
            bg[c] = values[values.len() / 2];
        }
        let variation = samples
            .iter()
            .map(|p| {
                (0..3)
                    .map(|c| (p[c] as f32 - bg[c] as f32).powi(2))
                    .sum::<f32>()
                    / 3.0
            })
            .sum::<f32>()
            / samples.len() as f32;
        textured |= variation.sqrt() > 18.0;
        // In a nearly solid bubble, lower the color threshold to recover
        // faint text, including differences concentrated in one RGB channel.
        // Keep the original conservative threshold on textured artwork.
        let mut distances: Vec<i32> = samples
            .iter()
            .map(|p| {
                (0..3)
                    .map(|c| (i32::from(p[c]) - i32::from(bg[c])).abs())
                    .sum()
            })
            .collect();
        distances.sort_unstable();
        let near_background = samples
            .iter()
            .filter(|p| (0..3).all(|c| (i32::from(p[c]) - i32::from(bg[c])).abs() <= 12))
            .count();
        let mut outer_samples = 0usize;
        let mut outer_near_background = 0usize;
        if near_background * 100 >= samples.len() * 98 {
            for y in (0..h).step_by(2) {
                for x in (0..w).step_by(2) {
                    if x >= ring_x0 && x <= ring_x1 && y >= ring_y0 && y <= ring_y1 {
                        continue;
                    }
                    let i = (y * w + x) * 3;
                    outer_samples += 1;
                    if (0..3).all(|c| (i32::from(rgb[i + c]) - i32::from(bg[c])).abs() <= 18) {
                        outer_near_background += 1;
                    }
                }
            }
        }
        let solid_context = near_background * 100 >= samples.len() * 98
            && outer_samples >= 64
            && outer_near_background * 100 >= outer_samples * 98;
        let threshold = if solid_context {
            (distances[distances.len() * 95 / 100] + 12).clamp(18, 75)
        } else {
            75
        };
        let mut found = 0usize;
        for y in ly0..ly1 {
            for x in lx0..lx1 {
                let p = (y * w + x) * 3;
                let distance = (0..3)
                    .map(|c| (rgb[p + c] as i32 - bg[c] as i32).abs())
                    .sum::<i32>();
                if distance >= threshold {
                    mask[y * w + x] = 1;
                    found += 1;
                }
            }
        }
        // If text cannot be isolated, prefer the existing fast overlay over an
        // incorrect mask that would leave the original lettering visible.
        if found == 0 {
            return None;
        }
    }
    let original = mask.clone();
    for y in 0..h {
        for x in 0..w {
            if original[y * w + x] != 0 {
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        mask[yy * w + xx] = 1;
                    }
                }
            }
        }
    }
    // Inspect the whole unmasked context as well as the narrow border. Artwork
    // can be just outside the border, where a ring-only test would miss it.
    if !textured {
        let mut sums = [0.0f64; 3];
        let mut squares = [0.0f64; 3];
        let mut count = 0usize;
        for i in (0..len).step_by(4) {
            if mask[i] != 0 {
                continue;
            }
            for channel in 0..3 {
                let value = rgb[i * 3 + channel] as f64;
                sums[channel] += value;
                squares[channel] += value * value;
            }
            count += 1;
        }
        if count > 1 {
            let n = count as f64;
            let variation = (0..3)
                .map(|c| (squares[c] / n - (sums[c] / n).powi(2)).max(0.0))
                .sum::<f64>()
                / 3.0;
            textured = variation.sqrt() > 18.0;
        }
    }
    if original.iter().filter(|&&m| m != 0).count() > MAX_MASK_PIXELS {
        return None;
    }
    Some(RepairRegion {
        x: x0 as u32,
        y: y0 as u32,
        width: w as u32,
        height: h as u32,
        rgb,
        mask,
        core_mask: Some(original),
        textured,
    })
}

/// Interpolate from the nearest unmasked pixels in four directions.
pub fn fast_repair(region: &RepairRegion) -> RepairPatch {
    let w = region.width as usize;
    let h = region.height as usize;
    let mut rgba = vec![0; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if region.mask[i] == 0 {
                continue;
            }
            let mut sum = [0.0f32; 3];
            let mut total = 0.0;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                for d in 1..=64i32 {
                    let xx = x as i32 + dx * d;
                    let yy = y as i32 + dy * d;
                    if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                        break;
                    }
                    let p = yy as usize * w + xx as usize;
                    if region.mask[p] == 0 {
                        let weight = 1.0 / d as f32;
                        for c in 0..3 {
                            sum[c] += region.rgb[p * 3 + c] as f32 * weight;
                        }
                        total += weight;
                        break;
                    }
                }
            }
            if total > 0.0 {
                for c in 0..3 {
                    rgba[i * 4 + c] = (sum[c] / total).round().clamp(0.0, 255.0) as u8;
                }
                rgba[i * 4 + 3] = 255;
            }
        }
    }
    RepairPatch {
        x: region.x,
        y: region.y,
        width: region.width,
        height: region.height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn faint_colored_strokes_are_detected_on_solid_backgrounds() {
        for (background, ink) in [
            ([180, 220, 80], [160, 220, 80]),
            ([20, 40, 100], [20, 62, 100]),
        ] {
            let mut data = vec![0u8; 80 * 50 * 4];
            for pixel in data.chunks_exact_mut(4) {
                pixel[..3].copy_from_slice(&background);
                pixel[3] = 255;
            }
            for y in 21..28 {
                for x in 30..33 {
                    let i = (y * 80 + x) * 4;
                    data[i..i + 3].copy_from_slice(&ink);
                }
            }
            let frame = FrameRgba {
                width: 80,
                height: 50,
                data: Arc::new(data),
            };
            let lines = [OcrTextLine {
                x: 28.0,
                y: 19.0,
                w: 8.0,
                h: 11.0,
                ..Default::default()
            }];
            let region = prepare(&frame, &lines)
                .expect("faint text on a solid background should be detected");
            let at = |x: u32, y: u32| ((y - region.y) * region.width + x - region.x) as usize;
            assert_eq!(region.mask[at(31, 24)], 1);
            assert_eq!(
                region.mask[at(40, 24)],
                0,
                "background far from text must not be masked"
            );
        }
    }

    #[test]
    fn faint_color_does_not_expand_mask_on_a_noisy_background() {
        let mut data = vec![255u8; 80 * 50 * 4];
        for x in 17..43 {
            let i = (12 * 80 + x) * 4;
            data[i..i + 3].fill(0);
        }
        for y in 17..23 {
            for x in 27..30 {
                let i = (y * 80 + x) * 4;
                data[i..i + 3].fill(235);
            }
        }
        let frame = FrameRgba {
            width: 80,
            height: 50,
            data: Arc::new(data),
        };
        let line = OcrTextLine {
            x: 20.0,
            y: 15.0,
            w: 20.0,
            h: 10.0,
            ..Default::default()
        };
        assert!(
            prepare(&frame, &[line]).is_none(),
            "noisy artwork should retain the conservative threshold"
        );
    }

    #[test]
    fn faint_color_stays_conservative_when_artwork_is_outside_the_ring() {
        let mut data = vec![255u8; 80 * 50 * 4];
        for y in 2..10 {
            for x in 5..15 {
                let i = (y * 80 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        for y in 17..23 {
            for x in 27..30 {
                let i = (y * 80 + x) * 4;
                data[i..i + 3].fill(235);
            }
        }
        let frame = FrameRgba {
            width: 80,
            height: 50,
            data: Arc::new(data),
        };
        let line = OcrTextLine {
            x: 20.0,
            y: 15.0,
            w: 20.0,
            h: 10.0,
            ..Default::default()
        };
        assert!(
            prepare(&frame, &[line]).is_none(),
            "nearby artwork must prevent lowering the color threshold"
        );
    }

    #[test]
    fn hayai_context_preserves_mask_and_crops_back_to_original_region() {
        assert_eq!(
            hayai_context_bounds(800, 700, (0, 0, 10, 10)),
            Some((0, 0, 512, 512))
        );
        assert_eq!(
            hayai_context_bounds(800, 700, (790, 690, 10, 10)),
            Some((288, 188, 512, 512))
        );
        assert_eq!(
            hayai_context_bounds(100, 50, (30, 10, 20, 10)),
            Some((0, 0, 100, 50))
        );
        assert!(hayai_context_bounds(100, 50, (95, 10, 20, 10)).is_none());
        let (width, height) = (800u32, 700u32);
        let mut data = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[(x % 251) as u8, (y % 251) as u8, 42, 255]);
            }
        }
        let frame = FrameRgba {
            width,
            height,
            data: Arc::new(data),
        };
        let mut region = RepairRegion {
            x: 310,
            y: 250,
            width: 30,
            height: 20,
            rgb: vec![0; 30 * 20 * 3],
            mask: vec![0; 30 * 20],
            core_mask: None,
            textured: true,
        };
        region.mask[7 * 30 + 9] = 1;
        let context = hayai_context(&frame, &region).unwrap();
        assert_eq!((context.width, context.height), (512, 512));
        assert_eq!(context.mask.iter().filter(|&&p| p != 0).count(), 1);
        let position =
            ((region.y - context.y + 7) * context.width + region.x - context.x + 9) as usize;
        assert_eq!(context.mask[position], 1);
        assert_eq!(&context.rgb[position * 3..position * 3 + 3], &[68, 6, 42]);
        let mut rgba = vec![0; 512 * 512 * 4];
        rgba[position * 4..position * 4 + 4].copy_from_slice(&[1, 2, 3, 255]);
        let patch = RepairPatch {
            x: context.x,
            y: context.y,
            width: 512,
            height: 512,
            rgba,
        };
        let cropped = crop_patch(&patch, &region).unwrap();
        assert_eq!(
            (cropped.x, cropped.y, cropped.width, cropped.height),
            (region.x, region.y, region.width, region.height)
        );
        assert_eq!(
            &cropped.rgba[(7 * 30 + 9) * 4..(7 * 30 + 9) * 4 + 4],
            &[1, 2, 3, 255]
        );
    }

    #[test]
    fn repairs_only_detected_strokes_and_keeps_transparent_background() {
        let mut data = vec![255u8; 64 * 32 * 4];
        for y in 10..20 {
            for x in 24..28 {
                let i = (y * 64 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: 64,
            height: 32,
            data: Arc::new(data),
        };
        let region = prepare(
            &frame,
            &[OcrTextLine {
                x: 22.0,
                y: 8.0,
                w: 8.0,
                h: 14.0,
                ..Default::default()
            }],
        )
        .unwrap();
        let patch = fast_repair(&region);
        let i = (((12 - region.y) * patch.width + (25 - region.x)) * 4) as usize;
        assert_eq!(&patch.rgba[i..i + 4], &[255, 255, 255, 255]);
        assert_eq!(patch.rgba[3], 0);
        assert!(!region.textured);
    }

    #[test]
    fn invalid_or_empty_regions_are_rejected() {
        let frame = FrameRgba {
            width: 2,
            height: 2,
            data: Arc::new(vec![0; 16]),
        };
        assert!(prepare(&frame, &[]).is_none());
        assert!(
            prepare(
                &frame,
                &[OcrTextLine {
                    x: f32::NAN,
                    w: 1.0,
                    h: 1.0,
                    ..Default::default()
                }]
            )
            .is_none()
        );
    }

    #[test]
    fn texture_outside_the_immediate_border_is_sent_to_ai() {
        let mut data = vec![255u8; 64 * 32 * 4];
        for y in 10..20 {
            for x in 24..28 {
                let i = (y * 64 + x) * 4;
                data[i..i + 3].fill(0);
            }
        }
        for y in 0..8 {
            for x in 8..20 {
                let i = (y * 64 + x) * 4;
                data[i..i + 3].fill(30);
            }
        }
        let frame = FrameRgba {
            width: 64,
            height: 32,
            data: Arc::new(data),
        };
        let region = prepare(
            &frame,
            &[OcrTextLine {
                x: 22.0,
                y: 8.0,
                w: 8.0,
                h: 14.0,
                ..Default::default()
            }],
        )
        .unwrap();
        assert!(region.textured);
    }
}
