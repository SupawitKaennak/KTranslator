use crate::core::ports::{OcrTextBlock, OcrTextLine};

fn get_char_size(line: &OcrTextLine) -> f32 {
    let is_vertical = line.h > line.w * 1.2;
    if is_vertical {
        line.w.max(12.0)
    } else {
        line.h.max(12.0)
    }
}

fn is_close(
    a: &OcrTextLine,
    b: &OcrTextLine,
    jp_merge_vertical: bool,
    layout: &crate::core::settings::TextLayoutSettings,
    manga: bool,
) -> bool {
    let char_size_a = get_char_size(a);
    let char_size_b = get_char_size(b);
    let char_size = (char_size_a + char_size_b) / 2.0;

    // Check if the lines are likely part of vertical text (typical in Japanese Manga)
    let is_a_vertical = a.h > a.w * 1.2;
    let is_b_vertical = b.h > b.w * 1.2;
    let is_vertical_context = jp_merge_vertical && (is_a_vertical || is_b_vertical);

    if is_vertical_context {
        // --- CJK Vertical Text Context ---
        // 1. Horizontal Stack Case (separate vertical columns in the same bubble)
        let y_overlap_len = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        let shorter_h = a.h.min(b.h);
        let has_y_overlap = y_overlap_len > 0.0 && (y_overlap_len / shorter_h) > 0.6; // Stricter Y overlap

        let x_gap = if a.x + a.w < b.x {
            b.x - (a.x + a.w)
        } else if b.x + b.w < a.x {
            a.x - (b.x + b.w)
        } else {
            0.0
        };
        let close_horizontally = x_gap < char_size * layout.merge_x_gap;

        if has_y_overlap && close_horizontally {
            if !manga && (a.x - b.x).abs() > char_size * 1.2 {
                return false;
            }
            return true;
        }

        // 2. Same Column Segment Case (vertical splits inside a column)
        let x_overlap_len = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let narrower_w = a.w.min(b.w);
        let has_x_overlap = x_overlap_len > 0.0 && (x_overlap_len / narrower_w) > 0.6;

        let y_gap = if a.y + a.h < b.y {
            b.y - (a.y + a.h)
        } else if b.y + b.h < a.y {
            a.y - (b.y + b.h)
        } else {
            0.0
        };
        let close_vertically = y_gap < char_size * layout.merge_y_gap; // Uses configurable y gap

        if has_x_overlap && close_vertically {
            return true;
        }
    } else {
        // --- Horizontal Text Context (English, Thai, Russian, etc.) ---
        // 1. Vertical Stack Case (standard lines stacked one below the other)
        let x_overlap_len = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let narrower_w = a.w.min(b.w);
        let has_x_overlap = x_overlap_len > 0.0 && (x_overlap_len / narrower_w) > 0.4; // Stricter horizontal alignment

        let y_gap = if a.y + a.h < b.y {
            b.y - (a.y + a.h)
        } else if b.y + b.h < a.y {
            a.y - (b.y + b.h)
        } else {
            0.0
        };
        let close_vertically = y_gap < char_size * layout.merge_y_gap;

        if has_x_overlap && close_vertically {
            return true;
        }

        // 2. Same Line Segment Case (split words or horizontally adjacent inline text on the SAME line)
        let y_overlap_len = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        let shorter_h = a.h.min(b.h);
        let has_y_overlap = y_overlap_len > 0.0 && (y_overlap_len / shorter_h) > 0.7; // Higher vertical alignment (same line)

        // Calculate horizontal overlap
        let x_overlap_len = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let has_x_overlap = x_overlap_len > 0.0;

        let x_gap = if a.x + a.w < b.x {
            b.x - (a.x + a.w)
        } else if b.x + b.w < a.x {
            a.x - (b.x + b.w)
        } else {
            0.0
        };

        // Strict inline checking:
        // 1. Must NOT have any horizontal overlap (if they overlap in X, they are separate overlapping columns/bubbles).
        // 2. The horizontal gap must be less than the inline gap tolerance.
        let close_horizontally =
            !has_x_overlap && x_gap > 0.0 && x_gap < char_size * layout.inline_x_gap;

        if has_y_overlap && close_horizontally {
            return true;
        }
    }

    false
}

fn merge_text(lines: &[OcrTextLine]) -> String {
    let is_asian = lines.iter().any(|l| {
        l.text.chars().any(|c| {
            let u = c as u32;
            (0x4E00..=0x9FFF).contains(&u) || // CJK Unified Ideographs
            (0x3040..=0x309F).contains(&u) || // Hiragana
            (0x30A0..=0x30FF).contains(&u) // Katakana
        })
    });

    let default_separator = if is_asian { "" } else { " " };
    let mut result = String::new();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.text.trim();
        if trimmed.is_empty() {
            continue;
        }

        if result.is_empty() {
            result.push_str(trimmed);
        } else {
            // Check if the previous added line ended with a hyphen (Hyphenation Join Logic)
            let prev_trimmed = lines[..i]
                .iter()
                .rev()
                .map(|l| l.text.trim())
                .find(|s| !s.is_empty());

            let mut join_without_space = false;
            let mut remove_hyphen = false;
            if let Some(prev) = prev_trimmed {
                if prev.ends_with('-') {
                    join_without_space = true;
                    if !is_asian {
                        remove_hyphen = true;
                    }
                }
            }

            if join_without_space {
                if remove_hyphen && result.ends_with('-') {
                    result.pop(); // Remove the hyphen that was appended from the previous line
                }
                result.push_str(trimmed);
            } else {
                result.push_str(default_separator);
                result.push_str(trimmed);
            }
        }
    }

    result
}

/// Full-page OCR has no bubble boundary. Avoid extending a dialogue into a
/// nearby comment or a new paragraph merely because one pair of boxes is close.
fn is_standalone_comment_metadata(text: &str) -> bool {
    let text = text.trim();
    if text.starts_with('@') {
        return true;
    }
    let remainder = text.trim_start_matches(|c: char| {
        c.is_ascii_digit() || c.is_whitespace() || matches!(c, '▼' | '▲' | ',' | '.')
    });
    if remainder.len() == text.len() {
        return false;
    }
    let lower = remainder.to_ascii_lowercase();
    lower.starts_with("reply") || lower.starts_with("replies")
}

fn compatible_manga_paragraph(
    block: &OcrTextBlock,
    line: &OcrTextLine,
    jp_merge_vertical: bool,
) -> bool {
    if is_standalone_comment_metadata(&line.text)
        || block
            .lines
            .iter()
            .any(|old| is_standalone_comment_metadata(&old.text))
    {
        return false;
    }
    // Preserve the separate column/line rules for vertical Japanese text.
    if jp_merge_vertical
        && (line.h > line.w * 1.2 || block.lines.iter().any(|old| old.h > old.w * 1.2))
    {
        return true;
    }
    let mut sizes: Vec<f32> = block.lines.iter().map(get_char_size).collect();
    sizes.sort_by(f32::total_cmp);
    let typical_size = sizes[sizes.len() / 2];
    let candidate_size = get_char_size(line);
    // Rotated text can have a much taller axis-aligned box even when it is
    // part of the same dialogue. Keep overlapping text fragments together.
    let overlaps_existing_row = block.lines.iter().any(|old| {
        let overlap_y = (old.y + old.h).min(line.y + line.h) - old.y.max(line.y);
        let overlap_x = (old.x + old.w).min(line.x + line.w) - old.x.max(line.x);
        overlap_x > 0.0 && overlap_y > old.h.min(line.h) * 0.35
    });
    if typical_size.max(candidate_size) > typical_size.min(candidate_size) * 1.4
        && !overlaps_existing_row
    {
        return false;
    }

    // Compare baseline spacing with the already-established rhythm. Same-row
    // word fragments do not count as separate baselines.
    let mut rows: Vec<f32> = block
        .lines
        .iter()
        .map(|old| old.y)
        .filter(|y| y.is_finite())
        .collect();
    rows.sort_by(f32::total_cmp);
    let mut intervals: Vec<f32> = rows
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| *gap >= typical_size * 0.3)
        .collect();
    if !intervals.is_empty() {
        intervals.sort_by(f32::total_cmp);
        let typical_interval = intervals[intervals.len() / 2];
        let nearest = rows
            .iter()
            .map(|y| (line.y - y).abs())
            .fold(f32::INFINITY, f32::min);
        if nearest > (typical_interval * 1.5).max(typical_size * 0.8) {
            return false;
        }
    }
    true
}

pub fn build_blocks(
    lines: Vec<OcrTextLine>,
    smart_merge: bool,
    jp_merge_vertical: bool,
    layout: &crate::core::settings::TextLayoutSettings,
) -> Vec<OcrTextBlock> {
    build_blocks_inner(lines, smart_merge, jp_merge_vertical, layout, false)
}

pub fn build_manga_blocks(
    lines: Vec<OcrTextLine>,
    smart_merge: bool,
    jp_merge_vertical: bool,
    layout: &crate::core::settings::TextLayoutSettings,
) -> Vec<OcrTextBlock> {
    let has_japanese = lines.iter().any(|line| {
        line.text
            .chars()
            .any(|c| matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x9fff))
    });
    build_blocks_inner(
        lines,
        smart_merge,
        jp_merge_vertical || has_japanese,
        layout,
        true,
    )
}

fn build_blocks_inner(
    lines: Vec<OcrTextLine>,
    smart_merge: bool,
    jp_merge_vertical: bool,
    layout: &crate::core::settings::TextLayoutSettings,
    manga: bool,
) -> Vec<OcrTextBlock> {
    if lines.is_empty() {
        return vec![];
    }

    if !smart_merge {
        return lines
            .into_iter()
            .map(|l| OcrTextBlock {
                source_text: l.text.clone(),
                lines: vec![l],
            })
            .collect();
    }

    let mut blocks: Vec<OcrTextBlock> = Vec::new();

    for line in lines {
        let mut matched_idx = None;
        for (i, block) in blocks.iter().enumerate() {
            let bubble = block.lines.first().and_then(|l| l.bubble_idx);
            if manga && bubble != line.bubble_idx {
                continue;
            }
            if manga && bubble.is_some() {
                matched_idx = Some(i);
                break;
            }
            let char_size = get_char_size(&line);
            let compatible_scale = block.lines.iter().any(|existing| {
                let other = get_char_size(existing);
                char_size.max(other) <= char_size.min(other) * 2.0
            });
            let min_x = block.lines.iter().map(|l| l.x).fold(line.x, f32::min);
            let min_y = block.lines.iter().map(|l| l.y).fold(line.y, f32::min);
            let max_x = block
                .lines
                .iter()
                .map(|l| l.x + l.w)
                .fold(line.x + line.w, f32::max);
            let max_y = block
                .lines
                .iter()
                .map(|l| l.y + l.h)
                .fold(line.y + line.h, f32::max);
            let compact = max_x - min_x <= char_size * 12.0 && max_y - min_y <= char_size * 24.0;
            let compatible_paragraph =
                !manga || compatible_manga_paragraph(block, &line, jp_merge_vertical);
            if (!manga || (compatible_scale && compact && compatible_paragraph))
                && block.lines.iter().any(|existing_line| {
                    is_close(&line, existing_line, jp_merge_vertical, layout, manga)
                })
            {
                matched_idx = Some(i);
                break;
            }
        }

        if let Some(idx) = matched_idx {
            blocks[idx].lines.push(line);
        } else {
            blocks.push(OcrTextBlock {
                lines: vec![line],
                source_text: String::new(),
            });
        }
    }

    // Build the merged text for each block with smart natural reading order sorting
    for block in &mut blocks {
        let avg_char_size = if block.lines.is_empty() {
            12.0
        } else {
            let sum: f32 = block.lines.iter().map(get_char_size).sum();
            sum / block.lines.len() as f32
        };
        let band_size = (avg_char_size * 0.5).max(1.0);
        let is_vertical = block
            .lines
            .iter()
            .filter(|line| line.h > line.w * 1.2)
            .count()
            * 2
            > block.lines.len();

        block.lines.sort_by(|a, b| {
            if is_vertical {
                // Vertical CJK reading order: Right-to-Left (x descending) primarily, then top-to-bottom
                // Group X coordinates into vertical bands
                let a_band = (a.x / band_size).round() as i32;
                let b_band = (b.x / band_size).round() as i32;
                if a_band != b_band {
                    b_band.cmp(&a_band) // Descending
                } else {
                    a.y.total_cmp(&b.y)
                }
            } else {
                // Horizontal reading order: Top-to-Bottom (y ascending) primarily, then left-to-right
                // Group Y coordinates into horizontal bands
                let a_band = (a.y / band_size).round() as i32;
                let b_band = (b.y / band_size).round() as i32;
                if a_band != b_band {
                    a_band.cmp(&b_band)
                } else {
                    a.x.total_cmp(&b.x)
                }
            }
        });

        block.source_text = merge_text(&block.lines);
    }

    // Sort blocks by reading order to preserve dialogue flow
    let mut block_heights: Vec<f32> = blocks
        .iter()
        .filter_map(|block| {
            let top = block
                .lines
                .iter()
                .map(|l| l.y)
                .fold(f32::INFINITY, f32::min);
            let bottom = block
                .lines
                .iter()
                .map(|l| l.y + l.h)
                .fold(f32::NEG_INFINITY, f32::max);
            let height = bottom - top;
            (height.is_finite() && height > 0.0).then_some(height)
        })
        .collect();
    block_heights.sort_by(f32::total_cmp);
    let band_size = (block_heights
        .get(block_heights.len() / 2)
        .copied()
        .unwrap_or(12.5)
        * 0.4)
        .max(5.0);
    blocks.sort_by(|a, b| {
        let (a_x1, a_y1, _a_x2, _a_y2) = a.lines.iter().fold(
            (
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ),
            |(min_x, min_y, max_x, max_y), l| {
                (
                    min_x.min(l.x),
                    min_y.min(l.y),
                    max_x.max(l.x + l.w),
                    max_y.max(l.y + l.h),
                )
            },
        );
        let (b_x1, b_y1, _b_x2, _b_y2) = b.lines.iter().fold(
            (
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ),
            |(min_x, min_y, max_x, max_y), l| {
                (
                    min_x.min(l.x),
                    min_y.min(l.y),
                    max_x.max(l.x + l.w),
                    max_y.max(l.y + l.h),
                )
            },
        );

        let a_band = (a_y1 / band_size).round() as i32;
        let b_band = (b_y1 / band_size).round() as i32;

        if a_band != b_band {
            a_band.cmp(&b_band)
        } else {
            if jp_merge_vertical {
                b_x1.total_cmp(&a_x1)
            } else {
                a_x1.total_cmp(&b_x1)
            }
        }
    });

    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrTextLine {
        OcrTextLine {
            text: text.to_string(),
            x,
            y,
            w,
            h,
            quad: None,
            bubble_idx: None,
        }
    }

    #[test]
    fn test_get_char_size() {
        let line = create_line("Test", 10.0, 10.0, 100.0, 20.0);
        assert_eq!(get_char_size(&line), 20.0); // min of w and h, maxed with 12.0
    }

    #[test]
    fn test_is_close_horizontal_stack() {
        let a = create_line("Hello", 10.0, 10.0, 80.0, 15.0);
        let b = create_line("World", 12.0, 28.0, 80.0, 15.0); // Stacked vertically below 'a'
        let layout = crate::core::settings::TextLayoutSettings::default();

        // Should be close because they overlap horizontally and have small vertical gap
        assert!(is_close(&a, &b, false, &layout, false));
    }

    #[test]
    fn test_is_close_vertical_cjk() {
        let a = create_line("こ", 100.0, 10.0, 20.0, 80.0); // Vertical column 1
        let b = create_line("れ", 82.0, 12.0, 20.0, 80.0); // Vertical column 2 (adjacent column to the left)
        let layout = crate::core::settings::TextLayoutSettings::default();

        // Should be close in vertical context
        assert!(is_close(&a, &b, true, &layout, false));
    }

    #[test]
    fn test_merge_text_english() {
        let lines = vec![
            create_line("Hello", 0.0, 0.0, 50.0, 15.0),
            create_line("World", 0.0, 20.0, 50.0, 15.0),
        ];
        assert_eq!(merge_text(&lines), "Hello World");
    }

    #[test]
    fn test_merge_text_japanese() {
        let lines = vec![
            create_line("これは", 0.0, 0.0, 15.0, 50.0),
            create_line("テスト", 0.0, 60.0, 15.0, 50.0),
        ];
        assert_eq!(merge_text(&lines), "これはテスト"); // No spaces for Asian text
    }

    #[test]
    fn test_merge_text_hyphenation() {
        let lines = vec![
            create_line("DISAP-", 0.0, 0.0, 50.0, 15.0),
            create_line("PEAR!", 0.0, 20.0, 50.0, 15.0),
        ];
        assert_eq!(merge_text(&lines), "DISAPPEAR!"); // Joined and hyphen removed
    }

    #[test]
    fn test_build_blocks_no_merge() {
        let lines = vec![
            create_line("Line 1", 10.0, 10.0, 100.0, 15.0),
            create_line("Line 2", 10.0, 50.0, 100.0, 15.0),
        ];
        let layout = crate::core::settings::TextLayoutSettings::default();
        let blocks = build_blocks(lines, false, false, &layout);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].source_text, "Line 1");
        assert_eq!(blocks[1].source_text, "Line 2");
    }

    #[test]
    fn test_build_blocks_smart_merge() {
        let lines = vec![
            create_line("Line 1", 10.0, 10.0, 100.0, 15.0),
            create_line("Line 2", 12.0, 22.0, 100.0, 15.0), // Close to Line 1
        ];
        let layout = crate::core::settings::TextLayoutSettings::default();
        let blocks = build_blocks(lines, true, false, &layout);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].source_text, "Line 1 Line 2");
    }

    #[test]
    fn manga_combines_lines_within_each_detected_region_but_not_across_regions() {
        let mut a = create_line("こんにちは", 100.0, 10.0, 15.0, 50.0);
        let mut b = create_line("世界", 80.0, 15.0, 15.0, 30.0);
        let mut c = create_line("別", 60.0, 15.0, 15.0, 30.0);
        a.bubble_idx = Some(0);
        b.bubble_idx = Some(0);
        c.bubble_idx = Some(1);
        let layout = crate::core::settings::TextLayoutSettings::default();
        let blocks = build_manga_blocks(vec![c, b, a], true, false, &layout);
        assert_eq!(blocks.len(), 2);
        let joined = blocks.iter().find(|block| block.lines.len() == 2).unwrap();
        assert_eq!(joined.source_text, "こんにちは世界");
        assert!(joined.lines.iter().all(|line| line.bubble_idx == Some(0)));
    }

    #[test]
    fn manga_groups_nearby_japanese_columns_without_absorbing_distant_dialogue() {
        let lines = vec![
            create_line("これ", 100.0, 10.0, 20.0, 80.0),
            create_line("です", 76.0, 12.0, 20.0, 78.0),
            create_line("別です", 300.0, 10.0, 20.0, 90.0),
        ];
        let blocks = build_manga_blocks(
            lines,
            true,
            false,
            &crate::core::settings::TextLayoutSettings::default(),
        );
        assert_eq!(blocks.len(), 2);
        assert!(blocks.iter().any(|b| b.source_text == "これです"));
        assert!(blocks.iter().any(|b| b.source_text == "別です"));
    }

    #[test]
    fn full_frame_manga_keeps_caption_separate_from_nearby_different_sized_comments() {
        let lines = vec![
            create_line("The", 570.0, 422.0, 74.0, 16.0),
            create_line("story", 550.0, 435.0, 113.0, 17.0),
            create_line("continues.", 568.0, 449.0, 90.0, 18.0),
            create_line("first comment", 600.0, 478.0, 140.0, 26.0),
            create_line("second line", 602.0, 491.0, 126.0, 28.0),
        ];
        let blocks = build_manga_blocks(lines, true, false, &Default::default());
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].source_text, "The story continues.");
        assert_eq!(blocks[1].source_text, "first comment second line");
    }

    #[test]
    fn full_frame_manga_splits_new_paragraphs_and_comment_headers() {
        let lines = vec![
            create_line("first line", 600.0, 478.0, 140.0, 26.0),
            create_line("second line", 602.0, 491.0, 126.0, 28.0),
            create_line("68 Reply", 600.0, 523.0, 122.0, 28.0),
            create_line("@next_user", 605.0, 552.0, 173.0, 28.0),
            create_line("next comment", 607.0, 570.0, 111.0, 27.0),
            create_line("1456 Reply", 606.0, 599.0, 123.0, 28.0),
        ];
        let blocks = build_manga_blocks(lines, true, false, &Default::default());
        assert_eq!(blocks.len(), 5);
        assert_eq!(blocks[0].source_text, "first line second line");
        assert_eq!(blocks[1].source_text, "68 Reply");
        assert_eq!(blocks[2].source_text, "@next_user");
        assert_eq!(blocks[3].source_text, "next comment");
        assert_eq!(blocks[4].source_text, "1456 Reply");
        assert!(is_standalone_comment_metadata("▼22 replies"));
        assert!(!is_standalone_comment_metadata("1.38 MILLION"));
        assert!(!is_standalone_comment_metadata("Please reply"));
    }

    #[test]
    fn manga_keeps_overlapping_angled_dialogue_with_different_box_heights() {
        let lines = vec![
            create_line("Wow...", 136.0, 644.0, 39.0, 14.0),
            create_line("Amazing.", 109.0, 652.0, 98.0, 27.0),
        ];
        let blocks = build_manga_blocks(lines, true, false, &Default::default());
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].source_text, "Wow... Amazing.");
    }

    #[test]
    fn manga_merge_toggle_controls_full_frame_and_yolo_bubbles() {
        let lines = vec![
            create_line("first", 10.0, 10.0, 100.0, 15.0),
            create_line("second", 10.0, 26.0, 100.0, 15.0),
        ];
        let mut layout = crate::core::settings::TextLayoutSettings::default();
        for gap in [0.0, 5.0] {
            layout.merge_y_gap = gap;
            let blocks = build_manga_blocks(lines.clone(), false, false, &layout);
            assert_eq!(
                blocks.len(),
                2,
                "disabled merge must ignore distance settings"
            );
        }
        layout.merge_y_gap = 0.6;
        assert_eq!(
            build_manga_blocks(lines.clone(), true, false, &layout).len(),
            1
        );
        let in_bubble: Vec<_> = lines
            .into_iter()
            .map(|mut line| {
                line.bubble_idx = Some(0);
                line
            })
            .collect();
        layout.merge_y_gap = 0.0;
        assert_eq!(
            build_manga_blocks(in_bubble.clone(), false, false, &layout).len(),
            2
        );
        assert_eq!(build_manga_blocks(in_bubble, true, false, &layout).len(), 1);
    }
}
