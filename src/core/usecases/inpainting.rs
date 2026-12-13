//! Fast background color estimation for manga text removal.
//!
//! For each OCR bounding box, sample pixels along its outer border to estimate
//! a background color. This works best with white or solid-color backgrounds.

use crate::core::ports::{FrameRgba, OcrTextLine};

/// How many pixels outside the OCR box to sample (to avoid sampling text itself)
const BORDER_MARGIN: i32 = 4;
/// How many sample points along each edge
const SAMPLES_PER_EDGE: i32 = 12;

/// Samples the background color around each OCR bounding box.
///
/// Returns a `Vec<[u8; 4]>` of RGBA colors, one per `ocr_line`.
/// If a bounding box is out of bounds or the frame is unavailable, returns
/// the fallback color `[0,0,0,180]`.
pub fn sample_bg_colors(
    frame: &FrameRgba,
    ocr_lines: &[OcrTextLine],
    fallback: [u8; 4],
) -> Vec<[u8; 4]> {
    ocr_lines
        .iter()
        .map(|line| sample_single(frame, line, ocr_lines, fallback))
        .collect()
}

fn sample_single(
    frame: &FrameRgba,
    line: &OcrTextLine,
    lines: &[OcrTextLine],
    fallback: [u8; 4],
) -> [u8; 4] {
    if ![line.x, line.y, line.w, line.h]
        .iter()
        .all(|v| v.is_finite())
        || line.w <= 0.0
        || line.h <= 0.0
    {
        return fallback;
    }
    let fw = frame.width.min(i32::MAX as u32) as i32;
    let fh = frame.height.min(i32::MAX as u32) as i32;
    let bx = line.x.round() as i32;
    let by = line.y.round() as i32;
    let bw = line.w.round() as i32;
    let bh = line.h.round() as i32;
    if bw <= 0 || bh <= 0 {
        return fallback;
    }
    let mut samples = Vec::new();
    let mut unoccluded = Vec::new();
    let nearby: Vec<_> = lines
        .iter()
        .filter(|other| {
            other.x.is_finite()
                && other.y.is_finite()
                && other.w.is_finite()
                && other.h.is_finite()
                && other.w > 0.0
                && other.h > 0.0
                && other.x <= line.x + line.w + 6.0
                && other.x + other.w >= line.x - 6.0
                && other.y <= line.y + line.h + 6.0
                && other.y + other.h >= line.y - 6.0
        })
        .collect();
    let mut add = |x: i32, y: i32| {
        if let Some(px) = get_pixel(frame, x, y, fw, fh) {
            samples.push(px);
            let over_text = nearby.iter().any(|other| {
                other.w > 0.0
                    && other.h > 0.0
                    && (x as f32) >= other.x - 1.0
                    && (x as f32) < other.x + other.w + 1.0
                    && (y as f32) >= other.y - 1.0
                    && (y as f32) < other.y + other.h + 1.0
            });
            if !over_text {
                unoccluded.push(px);
            }
        }
    };
    for i in 0..SAMPLES_PER_EDGE {
        let sx = bx.saturating_add(((i as i64 * bw as i64) / SAMPLES_PER_EDGE as i64) as i32);
        let sy = by.saturating_add(((i as i64 * bh as i64) / SAMPLES_PER_EDGE as i64) as i32);
        add(sx, by.saturating_sub(BORDER_MARGIN));
        add(sx, by.saturating_add(bh).saturating_add(BORDER_MARGIN));
        add(bx.saturating_sub(BORDER_MARGIN), sy);
        add(bx.saturating_add(bw).saturating_add(BORDER_MARGIN), sy);
    }
    // Neighboring OCR lines often overlap the sampling ring. Avoid their
    // letters; if too few samples remain, use the robust median of the ring.
    let candidates = if unoccluded.len() >= 8 {
        &unoccluded
    } else {
        &samples
    };
    if candidates.is_empty() {
        return fallback;
    }
    let mut median = [0u8; 3];
    for channel in 0..3 {
        let mut values: Vec<_> = candidates.iter().map(|p| p[channel]).collect();
        values.sort_unstable();
        median[channel] = values[values.len() / 2];
    }
    // Pick an observed pixel to avoid inventing an averaged grey or color.
    let closest = candidates
        .iter()
        .min_by_key(|p| {
            (0..3)
                .map(|c| (i32::from(p[c]) - i32::from(median[c])).abs())
                .sum::<i32>()
        })
        .unwrap();
    [closest[0], closest[1], closest[2], 255]
}

/// Compute a contrasting text color (black or white) based on background luminance.
/// Uses ITU-R BT.709 luma coefficients.
pub fn contrast_text_color(bg: [u8; 4]) -> [u8; 4] {
    let luma = 0.2126 * bg[0] as f32 + 0.7152 * bg[1] as f32 + 0.0722 * bg[2] as f32;
    if luma > 140.0 {
        [10, 10, 10, 255] // dark text on light background
    } else {
        [245, 245, 245, 255] // light text on dark background
    }
}

#[inline]
fn get_pixel(frame: &FrameRgba, x: i32, y: i32, fw: i32, fh: i32) -> Option<[u8; 4]> {
    if x < 0 || y < 0 || x >= fw || y >= fh {
        return None;
    }
    let idx = ((y as usize) * (fw as usize) + (x as usize)) * 4;
    if idx + 3 >= frame.data.len() {
        return None;
    }
    Some([
        frame.data[idx],
        frame.data[idx + 1],
        frame.data[idx + 2],
        frame.data[idx + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn neighboring_text_does_not_turn_white_bubble_fallback_grey() {
        let mut pixels = vec![255u8; 100 * 70 * 4];
        for y in 23..28 {
            for x in 30..70 {
                let i = (y * 100 + x) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: 100,
            height: 70,
            data: Arc::new(pixels),
        };
        let lines = [
            OcrTextLine {
                x: 30.0,
                y: 30.0,
                w: 40.0,
                h: 12.0,
                ..Default::default()
            },
            OcrTextLine {
                x: 30.0,
                y: 23.0,
                w: 40.0,
                h: 5.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            sample_bg_colors(&frame, &lines, [20, 20, 20, 255])[0],
            [255, 255, 255, 255]
        );
    }

    #[test]
    fn fallback_color_is_an_observed_pixel_not_an_average() {
        let mut pixels = vec![255u8; 50 * 40 * 4];
        for y in 0..40 {
            for x in 0..25 {
                let i = (y * 50 + x) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: 50,
            height: 40,
            data: Arc::new(pixels),
        };
        let line = OcrTextLine {
            x: 15.0,
            y: 12.0,
            w: 20.0,
            h: 12.0,
            ..Default::default()
        };
        let color = sample_bg_colors(&frame, &[line], [127, 127, 127, 255])[0];
        assert!(color == [0, 0, 0, 255] || color == [255, 255, 255, 255]);
    }
}
