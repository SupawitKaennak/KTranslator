//! Mask source text and prepare a transparent, locally repaired overlay patch.
use crate::core::ports::{FrameRgba, OcrTextLine};

pub(crate) const PADDING: i32 = 16;
pub(crate) const MAX_DIMENSION: usize = 2048;
const MAX_PIXELS: usize = 4_000_000;
const MAX_MASK_PIXELS: usize = 500_000;

#[derive(Clone, Debug)]
pub struct RepairRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub mask: Vec<u8>,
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptivePhase {
    #[default]
    Waiting,
    Queued,
    FastRepair,
    LoadingTextMask,
    Segmenting,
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
    pub no_text: usize,
    pub broad_masks: usize,
    pub invalid_regions: usize,
    pub refined_masks: usize,
    pub ai_repaired: usize,
    pub errors: usize,
    pub cpu_fallback: bool,
    pub missing_text_mask: bool,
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

/// Extract a crop before segmentation. Unlike `prepare`, this does not depend
/// on the old color-based heuristic finding text in the OCR rectangle.
pub fn crop_for_segmentation(frame: &FrameRgba, line: &OcrTextLine) -> Option<RepairRegion> {
    let fw = i32::try_from(frame.width).ok()?;
    let fh = i32::try_from(frame.height).ok()?;
    if fw <= 0
        || fh <= 0
        || frame.data.len() != (fw as usize).checked_mul(fh as usize)?.checked_mul(4)?
    {
        return None;
    }
    let (bx0, by0, bx1, by1) = box_in_frame(line, fw, fh)?;
    let x0 = bx0.saturating_sub(PADDING).max(0);
    let y0 = by0.saturating_sub(PADDING).max(0);
    let x1 = bx1.saturating_add(PADDING).min(fw);
    let y1 = by1.saturating_add(PADDING).min(fh);
    let w = (x1 - x0) as usize;
    let h = (y1 - y0) as usize;
    let len = w.checked_mul(h)?;
    if len == 0 || len > MAX_PIXELS || w > MAX_DIMENSION || h > MAX_DIMENSION {
        return None;
    }
    let mut rgb = vec![0u8; len * 3];
    for y in 0..h {
        for x in 0..w {
            let src = ((y0 as usize + y) * fw as usize + x0 as usize + x) * 4;
            let dst = (y * w + x) * 3;
            rgb[dst..dst + 3].copy_from_slice(&frame.data[src..src + 3]);
        }
    }
    Some(RepairRegion {
        x: x0 as u32,
        y: y0 as u32,
        width: w as u32,
        height: h as u32,
        rgb,
        mask: vec![0; len],
        textured: true,
    })
}

/// Require a nearly uniform ring around the OCR box before trusting the quick
/// color-based mask. Busy artwork must instead wait for segmentation and AI.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskRejection {
    InvalidRegion,
    NoText,
    TooBroad,
}

/// Confine predictions to the OCR rectangle and conservatively retry a higher
/// confidence threshold for dense masks. Refuse to discard most detected text.
pub fn apply_segmentation(
    region: &mut RepairRegion,
    line: &OcrTextLine,
    prediction: &[f32],
) -> Result<bool, MaskRejection> {
    let w = region.width as usize;
    let h = region.height as usize;
    if prediction.len() != w.saturating_mul(h) {
        return Err(MaskRejection::InvalidRegion);
    }
    let x0 = (line.x.floor() as i64)
        .saturating_sub(region.x as i64)
        .saturating_sub(2)
        .clamp(0, w as i64) as usize;
    let y0 = (line.y.floor() as i64)
        .saturating_sub(region.y as i64)
        .saturating_sub(2)
        .clamp(0, h as i64) as usize;
    let x1 = ((line.x + line.w).ceil() as i64)
        .saturating_sub(region.x as i64)
        .saturating_add(2)
        .clamp(0, w as i64) as usize;
    let y1 = ((line.y + line.h).ceil() as i64)
        .saturating_sub(region.y as i64)
        .saturating_add(2)
        .clamp(0, h as i64) as usize;
    if x1 <= x0 || y1 <= y0 {
        return Err(MaskRejection::InvalidRegion);
    }
    let area = (x1 - x0) * (y1 - y0);
    let mut original_count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if prediction[y * w + x] >= 0.5 {
                original_count += 1;
            }
        }
    }
    if original_count == 0 {
        return Err(MaskRejection::NoText);
    }
    for threshold in [0.5f32, 0.7, 0.8, 0.9] {
        let mut count = 0usize;
        let mut mask = vec![0u8; w * h];
        for y in y0..y1 {
            for x in x0..x1 {
                if prediction[y * w + x] >= threshold {
                    mask[y * w + x] = 1;
                    count += 1;
                }
            }
        }
        if count * 4 < original_count * 3 {
            break;
        }
        if count > MAX_MASK_PIXELS || count * 100 > area * 60 {
            continue;
        }
        let seed = mask.clone();
        // Recover weak edge predictions only near a confident text pixel.
        // Bounding this growth prevents a weak, unrelated drawing elsewhere in
        // the OCR box from becoming part of the mask.
        for _ in 0..2 {
            let previous = mask.clone();
            for y in y0..y1 {
                for x in x0..x1 {
                    if previous[y * w + x] == 0 { continue; }
                    for yy in y.saturating_sub(1).max(y0)..=(y + 1).min(y1 - 1) {
                        for xx in x.saturating_sub(1).max(x0)..=(x + 1).min(x1 - 1) {
                            let i = yy * w + xx;
                            if prediction[i] >= 0.25 { mask[i] = 1; }
                        }
                    }
                }
            }
        }
        // If recovering edges makes the mask unsafe, retain the original
        // confident pixels rather than rejecting a previously valid result.
        for candidate in [mask, seed] {
            let mut dilated = candidate.clone();
            for y in y0..y1 {
                for x in x0..x1 {
                    if candidate[y * w + x] == 0 { continue; }
                    for yy in y.saturating_sub(1).max(y0)..=(y + 1).min(y1 - 1) {
                        for xx in x.saturating_sub(1).max(x0)..=(x + 1).min(x1 - 1) {
                            dilated[yy * w + xx] = 1;
                        }
                    }
                }
            }
            let expanded = dilated.iter().filter(|&&pixel| pixel != 0).count();
            if expanded <= MAX_MASK_PIXELS && expanded * 100 <= area * 80 {
                region.mask = dilated;
                return Ok(threshold > 0.5);
            }
        }
    }
    Err(MaskRejection::TooBroad)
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
        let mut found = 0usize;
        for y in ly0..ly1 {
            for x in lx0..lx1 {
                let p = (y * w + x) * 3;
                let distance = (0..3)
                    .map(|c| (rgb[p + c] as i32 - bg[c] as i32).abs())
                    .sum::<i32>();
                if distance >= 75 {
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
    if mask.iter().filter(|&&m| m != 0).count() > MAX_MASK_PIXELS {
        return None;
    }
    Some(RepairRegion {
        x: x0 as u32,
        y: y0 as u32,
        width: w as u32,
        height: h as u32,
        rgb,
        mask,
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
    fn segmentation_recovers_nearby_weak_edges_but_not_distant_art() {
        let mut region = RepairRegion { x: 0, y: 0, width: 48, height: 32, rgb: vec![255; 48 * 32 * 3], mask: vec![0; 48 * 32], textured: true };
        let line = OcrTextLine { x: 5.0, y: 5.0, w: 35.0, h: 20.0, ..Default::default() };
        let mut prediction = vec![0.0; 48 * 32];
        prediction[15 * 48 + 12] = 0.9;
        prediction[15 * 48 + 13] = 0.3;
        prediction[15 * 48 + 14] = 0.3;
        prediction[15 * 48 + 28] = 0.3;
        assert_eq!(apply_segmentation(&mut region, &line, &prediction), Ok(false));
        assert_eq!(region.mask[15 * 48 + 14], 1);
        assert_eq!(region.mask[15 * 48 + 15], 1);
        assert_eq!(region.mask[15 * 48 + 28], 0);
    }

    #[test]
    fn segmentation_is_clipped_and_rejects_overly_broad_masks() {
        let frame = FrameRgba {
            width: 60,
            height: 40,
            data: Arc::new(vec![255; 60 * 40 * 4]),
        };
        let line = OcrTextLine {
            x: 20.0,
            y: 10.0,
            w: 12.0,
            h: 16.0,
            ..Default::default()
        };
        let mut crop = crop_for_segmentation(&frame, &line).unwrap();
        let mut prediction = vec![0.0; crop.width as usize * crop.height as usize];
        let outside = 0usize;
        prediction[outside] = 1.0;
        let text = ((12 - crop.y) * crop.width + (22 - crop.x)) as usize;
        prediction[text] = 1.0;
        assert_eq!(apply_segmentation(&mut crop, &line, &prediction), Ok(false));
        assert_eq!(crop.mask[outside], 0);
        assert_eq!(crop.mask[text], 1);
        let old_mask = crop.mask.clone();
        assert_eq!(
            apply_segmentation(&mut crop, &line, &vec![1.0; prediction.len()]),
            Err(MaskRejection::TooBroad)
        );
        assert_eq!(crop.mask, old_mask);
        assert_eq!(
            apply_segmentation(&mut crop, &line, &vec![0.0; prediction.len()]),
            Err(MaskRejection::NoText)
        );
    }

    #[test]
    fn dense_masks_are_refined_only_if_most_predictions_remain() {
        let mut region = RepairRegion {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
            rgb: vec![255; 100 * 100 * 3],
            mask: vec![0; 100 * 100],
            textured: true,
        };
        let line = OcrTextLine {
            x: 20.0,
            y: 20.0,
            w: 60.0,
            h: 60.0,
            ..Default::default()
        };
        let mut prediction = vec![0.0; 100 * 100];
        for y in 18..62 {
            for x in 18..82 {
                prediction[y * 100 + x] = if y < 54 { 0.9 } else { 0.6 };
            }
        }
        assert_eq!(
            apply_segmentation(&mut region, &line, &prediction),
            Ok(true)
        );
        for y in 48..54 {
            for x in 18..82 {
                prediction[y * 100 + x] = 0.6;
            }
        }
        assert_eq!(
            apply_segmentation(&mut region, &line, &prediction),
            Err(MaskRejection::TooBroad)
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
