use super::*;

#[test]
fn sampled_color_cache_updates_for_pixels_geometry_and_fallback() {
    use crate::core::ports::{FrameRgba, OcrTextLine};
    let ctx = egui::Context::default();
    let frame = |value| FrameRgba {
        width: 32,
        height: 32,
        data: Arc::new(vec![value; 32 * 32 * 4]),
    };
    let white = frame(255);
    let black = frame(0);
    let mut line = OcrTextLine {
        x: 10.0,
        y: 10.0,
        w: 8.0,
        h: 8.0,
        ..Default::default()
    };
    let fallback = [7, 8, 9, 255];
    assert_eq!(
        sampled_background_colors(&ctx, 0, &white, &[line.clone()], fallback)[0],
        [255, 255, 255, 255]
    );
    assert_eq!(
        sampled_background_colors(&ctx, 0, &black, &[line.clone()], fallback)[0],
        [0, 0, 0, 255]
    );
    line.w = 0.0;
    assert_eq!(
        sampled_background_colors(&ctx, 0, &black, &[line.clone()], fallback)[0],
        fallback
    );
    let next_fallback = [3, 4, 5, 255];
    assert_eq!(
        sampled_background_colors(&ctx, 0, &black, &[line], next_fallback)[0],
        next_fallback
    );
}

#[test]
fn outline_uses_the_same_shaped_text_and_keeps_foreground_color() {
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let galley = layout_overlay_text(
            ctx,
            "ข้อความไทย",
            18.0,
            egui::Color32::WHITE,
            200.0,
            egui::Align::Min,
        );
        let pos = egui::pos2(20.0, 30.0);
        let no_outline = outlined_text_shapes(pos, galley.clone(), egui::Color32::WHITE, None);
        assert_eq!(no_outline.len(), 1);
        let outlined = outlined_text_shapes(
            pos,
            galley.clone(),
            egui::Color32::WHITE,
            Some((1.0, egui::Color32::BLACK)),
        );
        assert_eq!(outlined.len(), 13);
        for shape in &outlined[..12] {
            let egui::Shape::Text(text) = shape else {
                panic!("expected text")
            };
            assert!(Arc::ptr_eq(&text.galley, &galley));
            assert_eq!(text.override_text_color, Some(egui::Color32::BLACK));
        }
        let egui::Shape::Text(text) = outlined.last().unwrap() else {
            panic!("expected foreground text")
        };
        assert_eq!(text.override_text_color, None);
        assert_eq!(text.pos, pos);
    });
}

#[test]
fn partially_repaired_block_keeps_successful_lines_visible() {
    let patch = Arc::new(crate::core::usecases::adaptive_inpaint::RepairPatch {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    });
    let patches = vec![Some(patch.clone()), None, Some(patch.clone()), Some(patch)];
    let translations = vec!["first".into(), "".into(), "second".into(), "third".into()];
    assert_eq!(
        repaired_lines(&patches, &translations),
        vec![true, true, true, true]
    );
    let empty = vec![None, None];
    assert_eq!(
        repaired_lines(&empty, &["first".into(), "".into()]),
        vec![false, false]
    );
}

#[test]
fn alpha_overlay_preserves_black_and_does_not_reserve_a_color() {
    assert_eq!(overlay_color([0, 0, 0, 255], false), egui::Color32::BLACK);
    assert_eq!(
        overlay_color([0, 0, 0, 128], false).to_array(),
        [0, 0, 0, 128]
    );
    assert_eq!(
        overlay_color([255, 0, 255, 255], false),
        egui::Color32::from_rgb(255, 0, 255)
    );
    assert_ne!(overlay_color([0, 0, 0, 255], true), egui::Color32::BLACK);
    assert_eq!(
        overlay_color([0, 0, 0, 0], true),
        egui::Color32::TRANSPARENT
    );
}

#[cfg(target_os = "windows")]
#[test]
fn overlay_signature_tracks_sampled_colors_instead_of_frame_identity() {
    let settings = Settings::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0));
    let signature = |colors: &[[u8; 4]]| {
        overlay_signature(&[], &[], &[], "text", true, &settings, rect, 1.0, colors)
    };
    assert_eq!(
        signature(&[[30, 40, 50, 255]]),
        signature(&[[30, 40, 50, 255]])
    );
    assert_ne!(
        signature(&[[30, 40, 50, 255]]),
        signature(&[[30, 40, 51, 255]])
    );
}

#[test]
fn separate_yolo_lines_get_disjoint_vertical_and_horizontal_areas() {
    let bubble = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(200.0, 200.0));
    let upper = egui::Rect::from_min_max(egui::pos2(40.0, 30.0), egui::pos2(140.0, 60.0));
    let lower = egui::Rect::from_min_max(egui::pos2(40.0, 55.0), egui::pos2(140.0, 85.0));
    let upper_area = separate_bubble_line_area(upper, bubble, &[lower]);
    let lower_area = separate_bubble_line_area(lower, bubble, &[upper]);
    assert!(upper_area.bottom() <= lower_area.top());
    let left = egui::Rect::from_min_max(egui::pos2(40.0, 30.0), egui::pos2(65.0, 150.0));
    let right = egui::Rect::from_min_max(egui::pos2(60.0, 30.0), egui::pos2(85.0, 150.0));
    let left_area = separate_bubble_line_area(left, bubble, &[right]);
    let right_area = separate_bubble_line_area(right, bubble, &[left]);
    assert!(left_area.right() <= right_area.left());
}

#[test]
fn neighboring_text_limits_the_available_area() {
    let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(300.0, 200.0));
    let base = egui::Rect::from_min_max(egui::pos2(40.0, 40.0), egui::pos2(80.0, 80.0));
    let neighbor = egui::Rect::from_min_max(egui::pos2(100.0, 40.0), egui::pos2(140.0, 80.0));
    let area = available_text_area(base, viewport, &[neighbor]);
    assert_eq!(area.right(), 90.0);
    let fitted = fit_rect(base.center(), egui::vec2(120.0, 80.0), area);
    assert!(fitted.right() <= neighbor.left());
    assert!(viewport.contains_rect(fitted));

    let diagonal = egui::Rect::from_min_max(egui::pos2(105.0, 110.0), egui::pos2(145.0, 150.0));
    let a = available_text_area(base, viewport, &[diagonal]);
    let b = available_text_area(diagonal, viewport, &[base]);
    let a = fit_rect(base.center(), egui::vec2(200.0, 150.0), a);
    let b = fit_rect(diagonal.center(), egui::vec2(200.0, 150.0), b);
    assert!(!a.intersects(b) || a.intersect(b).area() == 0.0);
}

#[test]
fn overlapping_source_boxes_get_distinct_translation_areas() {
    let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(825.0, 1311.0));
    let header = egui::Rect::from_min_size(egui::pos2(623.0, 768.0), egui::vec2(176.0, 28.0));
    let comment = egui::Rect::from_min_size(egui::pos2(625.0, 790.0), egui::vec2(72.0, 18.0));
    assert!(header.intersects(comment));
    let header_area = available_text_area(header, viewport, &[comment]);
    let comment_area = available_text_area(comment, viewport, &[header]);
    assert!(header_area.bottom() <= comment_area.top());
    assert!(header_area.contains(header.center()));
    assert!(comment_area.contains(comment.center()));
    let first = fit_rect_at_source(header, egui::vec2(120.0, 80.0), header_area);
    let second = fit_rect_at_source(comment, egui::vec2(120.0, 80.0), comment_area);
    assert!(first.bottom() <= second.top());
}

#[test]
fn source_position_remains_centered_inside_bubble_and_away_from_neighbors() {
    let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 300.0));
    let bubble = egui::Rect::from_min_max(egui::pos2(40.0, 20.0), egui::pos2(280.0, 260.0));
    let source = egui::Rect::from_min_max(egui::pos2(100.0, 45.0), egui::pos2(180.0, 75.0));
    let neighbor = egui::Rect::from_min_max(egui::pos2(100.0, 125.0), egui::pos2(180.0, 155.0));
    let available = available_text_area(source, bubble.intersect(viewport), &[neighbor]);
    let placed = fit_rect_at_source(source, egui::vec2(140.0, 100.0), available);
    assert_eq!(placed.center(), source.center());
    assert!(bubble.contains_rect(placed));
    assert!(viewport.contains_rect(placed));
    assert!(placed.bottom() <= neighbor.top());
    assert_ne!(placed.center(), bubble.center());
}

#[test]
fn source_position_handles_edges_and_sources_outside_the_viewport() {
    let bounds = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(200.0, 150.0));
    let near_edge = egui::Rect::from_min_max(egui::pos2(3.0, 60.0), egui::pos2(23.0, 80.0));
    let placed = fit_rect_at_source(near_edge, egui::vec2(100.0, 80.0), bounds);
    assert_eq!(placed.center(), near_edge.center());
    assert!(bounds.contains_rect(placed));
    let outside = near_edge.translate(egui::vec2(-60.0, 0.0));
    let fallback = fit_rect_at_source(outside, egui::vec2(30.0, 30.0), bounds);
    assert!(bounds.contains_rect(fallback));
}

#[test]
fn source_position_can_shift_near_edge_to_fit_complete_translation() {
    let ctx = egui::Context::default();
    let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(200.0, 160.0));
    let source = egui::Rect::from_min_max(egui::pos2(2.0, 60.0), egui::pos2(12.0, 75.0));
    let text = "This translation should remain complete";
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let strict = fit_rect_at_source(source, egui::vec2(120.0, 25.0), viewport);
        let original = fit_text(
            ctx,
            text,
            strict.size(),
            12.0,
            egui::Color32::WHITE,
            egui::Align::Min,
        );
        assert!(original.elided || original.size().x > strict.width());
        let (fallback, _, full) = fit_complete_near_source(
            ctx,
            text,
            source,
            viewport,
            egui::vec2(120.0, 25.0),
            0.0,
            12.0,
            egui::Color32::WHITE,
            egui::Align::Min,
        )
        .unwrap();
        assert!(!full.elided);
        assert!(viewport.contains_rect(fallback));
        assert!(fallback.center().x > source.center().x);
    });
}

#[cfg(target_os = "windows")]
#[test]
fn source_position_toggle_invalidates_overlay_signature() {
    let mut settings = Settings::default();
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0));
    let before = overlay_signature(&[], &[], &[], "", true, &settings, viewport, 1.0, &[]);
    settings.overlay_keep_source_position = !settings.overlay_keep_source_position;
    let after = overlay_signature(&[], &[], &[], "", true, &settings, viewport, 1.0, &[]);
    assert_ne!(before, after);
}

#[test]
fn font_size_respects_source_and_available_area() {
    let line = crate::core::ports::OcrTextLine {
        w: 12.0,
        h: 80.0,
        ..Default::default()
    };
    assert!((auto_font_limit(&[line], 1.0, 40.0) - 13.2).abs() < 0.01);
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let galley = fit_text(
            ctx,
            "A compact text block",
            egui::vec2(90.0, 35.0),
            20.0,
            egui::Color32::WHITE,
            egui::Align::Center,
        );
        assert!(galley.size().x <= 90.5);
        assert!(galley.size().y <= 35.5);
        assert!(galley.rect.center().x.abs() < 0.1);
        let overflow = fit_text(
            ctx,
            &"long translation ".repeat(40),
            egui::vec2(40.0, 20.0),
            12.0,
            egui::Color32::WHITE,
            egui::Align::Min,
        );
        assert!(overflow.elided);
        assert!(overflow.size().y <= 20.5);
    });
}

#[test]
fn thai_line_breaks_do_not_split_combining_clusters() {
    let text = crate::core::usecases::text_formatting_usecase::TextFormatter::wrap_thai_text(
        "แม่น้ำ เด็กเล่นแล้ว",
    );
    let wrapped = wrap_thai_for_width(&text, 3.0, |ch| if ch == '\u{2060}' { 0.0 } else { 1.0 });
    assert!(wrapped.contains('\n'));
    assert!(!wrapped.contains("\n\u{2060}"));
    assert!(!wrapped.contains("\u{2060}\n"));
    for line in wrapped.lines() {
        let first = line.chars().next().unwrap();
        let last = line.chars().last().unwrap();
        assert!(!matches!(first as u32, 0x0e31 | 0x0e34..=0x0e3a | 0x0e47..=0x0e4e));
        assert!(!matches!(last as u32, 0x0e40..=0x0e44));
    }
}

#[test]
fn thai_galley_wraps_with_real_fonts_and_preserves_clusters() {
    let ctx = egui::Context::default();
    crate::user_interface::font_loader_setup::setup_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let text = crate::core::usecases::text_formatting_usecase::TextFormatter::wrap_thai_text(
            "แม่น้ำ เด็กเล่นแล้ว ภาษาไทย",
        );
        let galley = fit_text(
            ctx,
            &text,
            egui::vec2(38.0, 180.0),
            12.0,
            egui::Color32::WHITE,
            egui::Align::Center,
        );
        assert!(galley.rows.len() > 1);
        for row in &galley.rows {
            let line = row.text();
            if let Some(first) = line.chars().next() {
                assert!(!matches!(first as u32, 0x0e31 | 0x0e34..=0x0e3a | 0x0e47..=0x0e4e));
            }
        }
        assert!(galley.size().x <= 38.5);
    });
}

#[test]
fn fixed_size_overlay_wraps_thai_without_splitting_marks() {
    let ctx = egui::Context::default();
    crate::user_interface::font_loader_setup::setup_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let display = super::super::thai_overlay_layout::display_text("เบริลเซนเซก็อยู่ที่นี่แล้ว");
        let text =
            crate::core::usecases::text_formatting_usecase::TextFormatter::wrap_thai_text(&display);
        let galley = layout_overlay_text(
            ctx,
            &text,
            16.0,
            egui::Color32::WHITE,
            60.0,
            egui::Align::Center,
        );
        assert!(galley.rows.len() > 1);
        for row in &galley.rows {
            let visible: Vec<char> = row.text().chars().filter(|c| *c != '\u{2060}').collect();
            if let Some(first) = visible.first() {
                assert!(!matches!(*first as u32, 0x0e31 | 0x0e34..=0x0e3a | 0x0e47..=0x0e4e));
            }
        }
        assert!(!galley.job.text.contains(' '));
    });
}
