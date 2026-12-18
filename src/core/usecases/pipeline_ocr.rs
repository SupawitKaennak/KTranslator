use crate::core::settings::{ImageProcessingSettings, TextDetectorMode};
use crate::core::{
    ports::{BubbleDetector, BubbleRegion, FrameRgba, OcrEngine, OcrTextLine},
    types::LanguageTag,
};
use std::sync::Arc;

type OcrOutput = (Vec<Vec<OcrTextLine>>, Vec<OcrTextLine>, Option<LanguageTag>);

pub(super) struct PreparedOcr {
    pub blocks: Vec<crate::core::ports::OcrTextBlock>,
    pub lines: Vec<OcrTextLine>,
    pub block_sizes: Vec<usize>,
    pub text: String,
}

pub(super) fn prepare_layout(
    mut groups: Vec<Vec<OcrTextLine>>,
    manga_layout: bool,
    smart_merge: bool,
    jp_merge_vertical: bool,
    settings: &crate::core::settings::TextProcessingSettings,
) -> PreparedOcr {
    use crate::core::{text_cleaning_pipeline::TextCleaner, text_layout_analyzer};
    for group in &mut groups {
        group.retain(|line| TextCleaner::is_line_valid(&line.text, settings));
    }
    groups.retain(|group| !group.is_empty());
    let mut blocks = Vec::new();
    for group in groups {
        let mut group_blocks = if manga_layout {
            text_layout_analyzer::build_manga_blocks(
                group,
                smart_merge,
                jp_merge_vertical,
                &settings.layout,
            )
        } else {
            text_layout_analyzer::build_blocks(
                group,
                smart_merge,
                jp_merge_vertical,
                &settings.layout,
            )
        };
        blocks.append(&mut group_blocks);
    }
    let block_sizes = blocks.iter().map(|block| block.lines.len()).collect();
    let lines = blocks
        .iter()
        .flat_map(|block| block.lines.iter().cloned())
        .collect();
    let raw_text = blocks
        .iter()
        .map(|block| block.source_text.replace('\n', " "))
        .collect::<Vec<_>>()
        .join("\n");
    PreparedOcr {
        blocks,
        lines,
        block_sizes,
        text: TextCleaner::clean(&raw_text, settings),
    }
}

fn sort_bubbles(bubbles: &mut [BubbleRegion], right_to_left: bool) {
    let mut heights: Vec<f32> = bubbles
        .iter()
        .map(|b| b.y2 - b.y1)
        .filter(|h| h.is_finite() && *h > 0.0)
        .collect();
    heights.sort_by(f32::total_cmp);
    let band_size = heights
        .get(heights.len() / 2)
        .copied()
        .unwrap_or(12.5)
        .mul_add(0.4, 0.0)
        .max(5.0);
    bubbles.sort_by(|a, b| {
        let a_band = (a.y1 / band_size).round() as i32;
        let b_band = (b.y1 / band_size).round() as i32;
        a_band
            .cmp(&b_band)
            .then_with(|| {
                if right_to_left {
                    b.x1.total_cmp(&a.x1)
                } else {
                    a.x1.total_cmp(&b.x1)
                }
            })
            .then_with(|| a.y1.total_cmp(&b.y1))
    });
}

#[allow(clippy::too_many_arguments)]
pub fn perform_ocr(
    frame: &FrameRgba,
    ocr_engine: &Arc<dyn OcrEngine>,
    source_lang: Option<&crate::core::types::LanguageTag>,
    yolo_detector: Option<&dyn BubbleDetector>,
    text_detector_mode: TextDetectorMode,
    img_proc_cfg: &ImageProcessingSettings,
    jp_merge_vertical: bool,
) -> anyhow::Result<OcrOutput> {
    crate::core::usecases::image_processing_usecase::validate_source_size(
        frame.width,
        frame.height,
    )
    .map_err(anyhow::Error::msg)?;
    let detection_started = std::time::Instant::now();
    let mut processing_time = std::time::Duration::ZERO;
    let mut recognition_time = std::time::Duration::ZERO;
    let mut detection_boxes = Vec::new();
    let mut grouped_ocr_lines = Vec::new();
    let mut detection_successful = false;
    let mut detected_ocr_lang: Option<crate::core::types::LanguageTag> = None;

    // Run the selected text detector
    if text_detector_mode != TextDetectorMode::None {
        match text_detector_mode {
            TextDetectorMode::YoloBubble | TextDetectorMode::ComicTextBubble => {
                {
                    let detector = yolo_detector
                        .ok_or_else(|| anyhow::anyhow!("Text detector is not available"))?;
                    {
                        let mut bubbles = detector.detect(frame)?;
                        if !bubbles.is_empty() {
                            // Sort bubbles in natural reading order
                            sort_bubbles(&mut bubbles, jp_merge_vertical);

                            detection_successful = true;
                            for b in &bubbles {
                                detection_boxes.push(OcrTextLine {
                                    text: String::new(),
                                    x: b.x1,
                                    y: b.y1,
                                    w: b.x2 - b.x1,
                                    h: b.y2 - b.y1,
                                    quad: None,
                                    bubble_idx: None,
                                });
                            }
                        }
                    }
                }
            }
            TextDetectorMode::None => {}
        }
    }

    let mut yolo_bubbles = detection_boxes.clone();
    let detection_time = detection_started.elapsed();

    // Standard detection behavior (Crop & OCR)
    if detection_successful {
        for (b_idx, region) in detection_boxes.iter().enumerate() {
            let pad = 6;
            let crop_x = (region.x - pad as f32).max(0.0) as u32;
            let crop_y = (region.y - pad as f32).max(0.0) as u32;
            let crop_w = ((region.x + region.w + pad as f32).min(frame.width as f32) as u32)
                .saturating_sub(crop_x);
            let crop_h = ((region.y + region.h + pad as f32).min(frame.height as f32) as u32)
                .saturating_sub(crop_y);

            if crop_w >= 5 && crop_h >= 5 {
                crate::core::usecases::image_processing_usecase::validate_output_size(
                    crop_w,
                    crop_h,
                    img_proc_cfg,
                )
                .map_err(anyhow::Error::msg)?;
                let cropped_frame = crate::core::usecases::image_processing_usecase::crop_frame(
                    frame, crop_x, crop_y, crop_w, crop_h,
                );

                let processing_started = std::time::Instant::now();
                let (processed_crop, source_rotation) =
                    crate::core::usecases::image_processing_usecase::process_frame_for_ocr(
                        &cropped_frame,
                        img_proc_cfg,
                    );
                let (proc_w, proc_h) = (processed_crop.width, processed_crop.height);
                processing_time += processing_started.elapsed();

                let recognition_started = std::time::Instant::now();
                let recognition = ocr_engine.recognize_lines_with_scale(
                    processed_crop,
                    source_lang,
                    img_proc_cfg.resize_scale,
                );
                recognition_time += recognition_started.elapsed();
                match recognition {
                    Ok((mut lines, lang_opt)) => {
                        if !lines.is_empty() && detected_ocr_lang.is_none() {
                            detected_ocr_lang = lang_opt;
                        }
                        let mut current_group = Vec::new();
                        let scale_x = proc_w as f32 / crop_w as f32;
                        let scale_y = proc_h as f32 / crop_h as f32;
                        for line in &mut lines {
                            line.undo_deskew(source_rotation, proc_w, proc_h);
                            line.remap(scale_x, scale_y, crop_x as f32, crop_y as f32);
                            line.bubble_idx = Some(b_idx);
                            current_group.push(line.clone());
                        }
                        if !current_group.is_empty() {
                            grouped_ocr_lines.push(current_group);
                        }
                    }
                    Err(e) => {
                        return Err(e.context("OCR failed on detected speech bubble"));
                    }
                }
            }
        }
    }

    // A detector can return boxes for artwork without producing any OCR text.
    // Give full-frame OCR a chance in that case as well.
    if text_detector_mode == TextDetectorMode::ComicTextBubble
        && detection_successful
        && grouped_ocr_lines.is_empty()
    {
        detection_successful = false;
        yolo_bubbles.clear();
    }

    // Fall back to the full frame when no useful text was found in crops.
    if !detection_successful {
        crate::core::usecases::image_processing_usecase::validate_output_size(
            frame.width,
            frame.height,
            img_proc_cfg,
        )
        .map_err(anyhow::Error::msg)?;
        let processing_started = std::time::Instant::now();
        let (processed_frame, source_rotation) =
            crate::core::usecases::image_processing_usecase::process_frame_for_ocr(
                frame,
                img_proc_cfg,
            );
        let (proc_w, proc_h) = (processed_frame.width, processed_frame.height);
        processing_time += processing_started.elapsed();

        let recognition_started = std::time::Instant::now();
        let recognition = ocr_engine.recognize_lines_with_scale(
            processed_frame,
            source_lang,
            img_proc_cfg.resize_scale,
        );
        recognition_time += recognition_started.elapsed();
        match recognition {
            Ok((mut lines, lang_opt)) => {
                if !lines.is_empty() && detected_ocr_lang.is_none() {
                    detected_ocr_lang = lang_opt;
                }
                let scale_x = proc_w as f32 / frame.width as f32;
                let scale_y = proc_h as f32 / frame.height as f32;
                for line in &mut lines {
                    line.undo_deskew(source_rotation, proc_w, proc_h);
                    line.remap(scale_x, scale_y, 0.0, 0.0);
                }

                if !lines.is_empty() {
                    grouped_ocr_lines.push(lines);
                }
            }
            Err(e) => {
                return Err(e.context("OCR Engine failed to recognize text"));
            }
        }
    }

    tracing::info!(
        detection_ms = detection_time.as_millis(),
        image_processing_ms = processing_time.as_millis(),
        recognition_ms = recognition_time.as_millis(),
        bubbles = yolo_bubbles.len(),
        lines = grouped_ocr_lines.iter().map(Vec::len).sum::<usize>(),
        "OCR stage timing"
    );
    Ok((grouped_ocr_lines, yolo_bubbles, detected_ocr_lang))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::LanguageTag;

    #[test]
    fn bubble_sort_uses_one_band_size_for_all_pairs() {
        let make = |x, y, h| BubbleRegion {
            x1: x,
            y1: y,
            x2: x + 20.0,
            y2: y + h,
        };
        // These three heights formed a comparison cycle with the old pair-dependent band size.
        let original = [
            make(22.0, 33.0, 44.0),
            make(81.0, 33.0, 116.0),
            make(21.0, 43.0, 62.0),
        ];
        for offset in 0..3 {
            let mut bubbles = original.to_vec();
            bubbles.rotate_left(offset);
            sort_bubbles(&mut bubbles, false);
            assert_eq!(
                bubbles.iter().map(|b| b.x1 as i32).collect::<Vec<_>>(),
                vec![22, 81, 21]
            );
        }
    }

    struct StubOcr;
    impl OcrEngine for StubOcr {
        fn recognize_lines(
            &self,
            frame: FrameRgba,
            _: Option<&LanguageTag>,
        ) -> anyhow::Result<Vec<OcrTextLine>> {
            Ok(vec![OcrTextLine {
                text: "text".into(),
                w: frame.width as f32,
                h: frame.height as f32,
                ..Default::default()
            }])
        }
    }

    #[test]
    fn injected_detector_groups_crops_in_reading_order() {
        struct StubDetector;
        impl BubbleDetector for StubDetector {
            fn detect(&self, _: &FrameRgba) -> anyhow::Result<Vec<BubbleRegion>> {
                Ok(vec![
                    BubbleRegion {
                        x1: 65.0,
                        y1: 10.0,
                        x2: 85.0,
                        y2: 30.0,
                    },
                    BubbleRegion {
                        x1: 10.0,
                        y1: 10.0,
                        x2: 30.0,
                        y2: 30.0,
                    },
                ])
            }
        }
        let frame = FrameRgba {
            width: 100,
            height: 50,
            data: Arc::new(vec![255; 100 * 50 * 4]),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(StubOcr);
        let (groups, boxes, _) = perform_ocr(
            &frame,
            &engine,
            None,
            Some(&StubDetector),
            TextDetectorMode::YoloBubble,
            &ImageProcessingSettings::default(),
            false,
        )
        .unwrap();
        assert_eq!(
            boxes.iter().map(|b| b.x).collect::<Vec<_>>(),
            vec![10.0, 65.0]
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0][0].bubble_idx, Some(0));
        assert_eq!(groups[1][0].bubble_idx, Some(1));
        assert!(groups[0][0].x < groups[1][0].x);
    }

    #[test]
    fn full_frame_runs_selected_ocr_and_yolo_requires_a_detector() {
        let frame = FrameRgba {
            width: 20,
            height: 10,
            data: Arc::new(vec![255; 20 * 10 * 4]),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(StubOcr);
        let settings = ImageProcessingSettings::default();
        let (groups, boxes, _) = perform_ocr(
            &frame,
            &engine,
            None,
            None,
            TextDetectorMode::None,
            &settings,
            false,
        )
        .unwrap();
        assert_eq!(groups[0][0].text, "text");
        assert!(boxes.is_empty());
        assert!(
            perform_ocr(
                &frame,
                &engine,
                None,
                None,
                TextDetectorMode::YoloBubble,
                &settings,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn comic_detector_empty_crops_fall_back_to_full_frame() {
        struct OneBox;
        impl BubbleDetector for OneBox {
            fn detect(&self, _: &FrameRgba) -> anyhow::Result<Vec<BubbleRegion>> {
                Ok(vec![BubbleRegion {
                    x1: 10.0,
                    y1: 10.0,
                    x2: 30.0,
                    y2: 30.0,
                }])
            }
        }
        struct FullFrameOnly;
        impl OcrEngine for FullFrameOnly {
            fn recognize_lines(
                &self,
                frame: FrameRgba,
                _: Option<&LanguageTag>,
            ) -> anyhow::Result<Vec<OcrTextLine>> {
                Ok(if frame.width == 100 {
                    vec![OcrTextLine {
                        text: "recovered".into(),
                        w: 20.0,
                        h: 10.0,
                        ..Default::default()
                    }]
                } else {
                    vec![]
                })
            }
        }
        let frame = FrameRgba {
            width: 100,
            height: 50,
            data: Arc::new(vec![255; 100 * 50 * 4]),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(FullFrameOnly);
        let (groups, boxes, _) = perform_ocr(
            &frame,
            &engine,
            None,
            Some(&OneBox),
            TextDetectorMode::ComicTextBubble,
            &ImageProcessingSettings::default(),
            false,
        )
        .unwrap();
        assert_eq!(groups[0][0].text, "recovered");
        assert_eq!(groups[0][0].bubble_idx, None);
        assert!(boxes.is_empty());
    }

    #[test]
    fn odd_sized_scaled_frame_maps_ocr_bounds_back_to_source() {
        let frame = FrameRgba {
            width: 21,
            height: 11,
            data: Arc::new(vec![255; 21 * 11 * 4]),
        };
        let engine: Arc<dyn OcrEngine> = Arc::new(StubOcr);
        for scale in [0.5, 1.0, 2.0, 4.0] {
            let settings = ImageProcessingSettings {
                resize_scale: scale,
                ..Default::default()
            };
            let (groups, _, _) = perform_ocr(
                &frame,
                &engine,
                None,
                None,
                TextDetectorMode::None,
                &settings,
                false,
            )
            .unwrap();
            assert!((groups[0][0].w - 21.0).abs() < 0.01);
            assert!((groups[0][0].h - 11.0).abs() < 0.01);
        }
    }

    #[test]
    fn deskewed_ocr_box_maps_back_to_original_image() {
        struct FixedBox;
        impl OcrEngine for FixedBox {
            fn recognize_lines(
                &self,
                _: FrameRgba,
                _: Option<&LanguageTag>,
            ) -> anyhow::Result<Vec<OcrTextLine>> {
                Ok(vec![OcrTextLine {
                    text: "test".into(),
                    x: 20.0,
                    y: 25.0,
                    w: 16.0,
                    h: 10.0,
                    ..Default::default()
                }])
            }
        }
        let (width, height) = (100u32, 80u32);
        let mut pixels = vec![255u8; (width * height * 4) as usize];
        for x in 10..90u32 {
            for y in [15 + x / 5, 40 + x / 5] {
                let i = ((y * width + x) * 4) as usize;
                pixels[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width,
            height,
            data: Arc::new(pixels),
        };
        let settings = ImageProcessingSettings {
            deskew: true,
            ..Default::default()
        };
        let (_, _, _, angle) =
            crate::core::usecases::image_processing_usecase::process_image_for_ocr_with_transform(
                &frame.data,
                width,
                height,
                &settings,
            );
        assert!(angle.abs() > 0.001, "fixture must trigger deskew");
        let engine: Arc<dyn OcrEngine> = Arc::new(FixedBox);
        let (groups, _, _) = perform_ocr(
            &frame,
            &engine,
            None,
            None,
            TextDetectorMode::None,
            &settings,
            false,
        )
        .unwrap();
        let line = &groups[0][0];
        let (sin, cos) = angle.sin_cos();
        let expected: Vec<(f32, f32)> = [(20.0, 25.0), (36.0, 25.0), (36.0, 35.0), (20.0, 35.0)]
            .into_iter()
            .map(|(x, y)| {
                (
                    cos * (x - 50.0) + sin * (y - 40.0) + 50.0,
                    -sin * (x - 50.0) + cos * (y - 40.0) + 40.0,
                )
            })
            .collect();
        let min_x = expected
            .iter()
            .map(|point| point.0)
            .fold(f32::INFINITY, f32::min);
        let min_y = expected
            .iter()
            .map(|point| point.1)
            .fold(f32::INFINITY, f32::min);
        assert!((line.x - min_x).abs() < 0.001);
        assert!((line.y - min_y).abs() < 0.001);
    }
}
