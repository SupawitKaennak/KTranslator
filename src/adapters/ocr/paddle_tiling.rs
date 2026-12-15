use crate::core::ports::OcrTextLine;

const DETECTOR_LIMIT: u32 = 1600;
const MAX_TILES: u32 = 6;
const OVERLAP: f64 = 0.2;

#[derive(Clone, Copy, Debug)]
pub(super) struct Tile {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

fn tile_length(length: u32, count: u32) -> u32 {
    (length as f64 / (1.0 + (count - 1) as f64 * (1.0 - OVERLAP))).ceil() as u32
}

/// Split an upscaled page into at most six overlapping tiles. The limit bounds
/// work on very large captures; tiles larger than 1600px will still be reduced
/// by Paddle's detector, but retain more detail than the entire page would.
pub(super) fn plan(width: u32, height: u32, scale: f32) -> Vec<Tile> {
    let whole = || {
        vec![Tile {
            x: 0,
            y: 0,
            width,
            height,
        }]
    };
    if width == 0
        || height == 0
        || !scale.is_finite()
        || scale <= 1.0
        || width.max(height) <= DETECTOR_LIMIT
        || (width as f64 / scale as f64) * (height as f64 / scale as f64) < 350_000.0
    {
        return whole();
    }

    let mut best = (1, 1);
    let mut best_side = width.max(height);
    for nx in 1..=MAX_TILES {
        for ny in 1..=MAX_TILES / nx {
            let side = tile_length(width, nx).max(tile_length(height, ny));
            let meets = side <= DETECTOR_LIMIT;
            let best_meets = best_side <= DETECTOR_LIMIT;
            if (meets && !best_meets)
                || (meets && best_meets && nx * ny < best.0 * best.1)
                || (!meets && !best_meets && side < best_side)
            {
                best = (nx, ny);
                best_side = side;
            }
        }
    }
    if best == (1, 1) {
        return whole();
    }
    let tw = tile_length(width, best.0);
    let th = tile_length(height, best.1);
    let mut tiles = Vec::with_capacity((best.0 * best.1) as usize);
    for iy in 0..best.1 {
        for ix in 0..best.0 {
            let x = if best.0 == 1 {
                0
            } else {
                ((width - tw) as u64 * ix as u64 / (best.0 - 1) as u64) as u32
            };
            let y = if best.1 == 1 {
                0
            } else {
                ((height - th) as u64 * iy as u64 / (best.1 - 1) as u64) as u32
            };
            tiles.push(Tile {
                x,
                y,
                width: tw,
                height: th,
            });
        }
    }
    tiles
}

pub(super) struct Candidate {
    pub line: OcrTextLine,
    pub tile: usize,
    pub edge_margin: f32,
    pub confidence: f32,
}

/// Distance from crop edges that are not also page edges. Lines cut by a tile
/// boundary are less reliable than a duplicate detected inside another tile.
pub(super) fn edge_margin(line: &OcrTextLine, tile: Tile, width: u32, height: u32) -> f32 {
    let mut margin = f32::INFINITY;
    if tile.x > 0 {
        margin = margin.min(line.x);
    }
    if tile.y > 0 {
        margin = margin.min(line.y);
    }
    if tile.x + tile.width < width {
        margin = margin.min(tile.width as f32 - line.x - line.w);
    }
    if tile.y + tile.height < height {
        margin = margin.min(tile.height as f32 - line.y - line.h);
    }
    margin
}

fn duplicate(a: &OcrTextLine, b: &OcrTextLine) -> bool {
    let iw = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0.0);
    let ih = ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0.0);
    let smaller = (a.w * a.h).min(b.w * b.h);
    if smaller <= 0.0 {
        return false;
    }
    let coverage = iw * ih / smaller;
    let vertical_coverage = ih / a.h.min(b.h).max(1.0);
    if coverage >= 0.75 && vertical_coverage >= 0.75 {
        return true;
    }
    if coverage < 0.4 || vertical_coverage < 0.5 {
        return false;
    }
    let text_key = |text: &str| {
        text.chars()
            .filter(|ch| ch.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let left = text_key(&a.text);
    let right = text_key(&b.text);
    left.chars().count() >= 2
        && right.chars().count() >= 2
        && (left.contains(&right) || right.contains(&left))
}

/// Recover a horizontal line cut by both overlapping tile boundaries, but only
/// when the recognized suffix/prefix agree substantially and exactly.
fn stitch(left: &OcrTextLine, right: &OcrTextLine) -> Option<OcrTextLine> {
    if left.x >= right.x
        || left.x + left.w >= right.x + right.w
        || left.w < left.h * 1.5
        || right.w < right.h * 1.5
    {
        return None;
    }
    let a: Vec<char> = left.text.chars().collect();
    let b: Vec<char> = right.text.chars().collect();
    let overlap = (3..=a.len().min(b.len())).rev().find(|&n| {
        n * 2 >= a.len().min(b.len())
            && a[a.len() - n..]
                .iter()
                .zip(&b[..n])
                .all(|(x, y)| x == y || x.eq_ignore_ascii_case(y))
    })?;
    let text: String = a.iter().chain(b[overlap..].iter()).collect();
    let x = left.x.min(right.x);
    let y = left.y.min(right.y);
    let x2 = (left.x + left.w).max(right.x + right.w);
    let y2 = (left.y + left.h).max(right.y + right.h);
    Some(OcrTextLine {
        text,
        x,
        y,
        w: x2 - x,
        h: y2 - y,
        quad: None,
        bubble_idx: left.bubble_idx,
    })
}

pub(super) fn merge(candidates: Vec<Candidate>) -> Vec<OcrTextLine> {
    let mut kept: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        if let Some(existing) = kept
            .iter_mut()
            .find(|item| item.tile != candidate.tile && duplicate(&item.line, &candidate.line))
        {
            let existing_cut = existing.edge_margin < 4.0;
            let candidate_cut = candidate.edge_margin < 4.0;
            if existing_cut && candidate_cut {
                let (left, right) = if existing.line.x <= candidate.line.x {
                    (&existing.line, &candidate.line)
                } else {
                    (&candidate.line, &existing.line)
                };
                if let Some(joined) = stitch(left, right) {
                    existing.line = joined;
                    existing.confidence = existing.confidence.max(candidate.confidence);
                    continue;
                }
            }
            let replace = (existing_cut && !candidate_cut)
                || (existing_cut == candidate_cut
                    && candidate.line.text.chars().count() > existing.line.text.chars().count())
                || (existing_cut == candidate_cut
                    && candidate.line.text.chars().count() == existing.line.text.chars().count()
                    && candidate.confidence > existing.confidence);
            if replace {
                *existing = candidate;
            }
        } else {
            kept.push(candidate);
        }
    }
    kept.into_iter().map(|item| item.line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_page_and_bound_work() {
        let tiles = plan(4004, 4836, 4.0);
        assert_eq!(tiles.len(), 6);
        assert!(
            tiles
                .iter()
                .all(|t| t.x + t.width <= 4004 && t.y + t.height <= 4836)
        );
        for y in (0..4836).step_by(75) {
            for x in (0..4004).step_by(75) {
                assert!(
                    tiles
                        .iter()
                        .any(|t| x >= t.x && x < t.x + t.width && y >= t.y && y < t.y + t.height)
                );
            }
        }
        assert_eq!(plan(1001, 1209, 1.0).len(), 1);
        assert_eq!(plan(800, 400, 2.0).len(), 1);
    }

    #[test]
    fn deduplicates_overlapping_tiles_without_dropping_neighboring_lines() {
        let line = |text: &str, y| OcrTextLine {
            text: text.into(),
            x: 100.0,
            y,
            w: 100.0,
            h: 20.0,
            ..Default::default()
        };
        let result = merge(vec![
            Candidate {
                line: line("PART", 100.0),
                tile: 0,
                edge_margin: 0.0,
                confidence: 0.9,
            },
            Candidate {
                line: line("PART COMPLETE", 101.0),
                tile: 1,
                edge_margin: 20.0,
                confidence: 0.8,
            },
            Candidate {
                line: line("NEXT", 119.0),
                tile: 1,
                edge_margin: 20.0,
                confidence: 0.8,
            },
        ]);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].text, "PART COMPLETE");
        assert_eq!(result[1].text, "NEXT");
    }

    #[test]
    fn removes_clipped_fragment_with_matching_text() {
        let full = OcrTextLine {
            text: "MT WAT".into(),
            x: 480.0,
            y: 0.0,
            w: 70.0,
            h: 12.0,
            ..Default::default()
        };
        let partial = OcrTextLine {
            text: "WAT.".into(),
            x: 515.0,
            y: 4.0,
            w: 40.0,
            h: 12.0,
            ..Default::default()
        };
        let result = merge(vec![
            Candidate {
                line: partial,
                tile: 0,
                edge_margin: 0.0,
                confidence: 0.8,
            },
            Candidate {
                line: full,
                tile: 1,
                edge_margin: 20.0,
                confidence: 0.8,
            },
        ]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "MT WAT");
    }

    #[test]
    fn reconstructs_line_cut_across_two_overlapping_tiles() {
        let left = OcrTextLine {
            text: "OUR CHANNE".into(),
            x: 411.0,
            y: 766.0,
            w: 123.0,
            h: 20.0,
            ..Default::default()
        };
        let right = OcrTextLine {
            text: "UR CHANNEL".into(),
            x: 426.0,
            y: 766.0,
            w: 121.0,
            h: 20.0,
            ..Default::default()
        };
        let result = merge(vec![
            Candidate {
                line: left,
                tile: 0,
                edge_margin: 0.0,
                confidence: 0.99,
            },
            Candidate {
                line: right,
                tile: 1,
                edge_margin: 0.0,
                confidence: 0.99,
            },
        ]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "OUR CHANNEL");
        assert_eq!((result[0].x, result[0].w), (411.0, 136.0));
        assert!(
            stitch(
                &OcrTextLine {
                    text: "DIFFERENT".into(),
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 20.0,
                    ..Default::default()
                },
                &OcrTextLine {
                    text: "NO MATCH".into(),
                    x: 10.0,
                    y: 0.0,
                    w: 100.0,
                    h: 20.0,
                    ..Default::default()
                }
            )
            .is_none()
        );
    }
}
