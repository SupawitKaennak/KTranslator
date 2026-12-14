use super::*;

#[test]
fn memoized_hashes_invalidate_for_new_pixels_geometry_version_and_model() {
    let state = Arc::new(Mutex::new(State::default()));
    let frame = FrameRgba {
        width: 40,
        height: 40,
        data: Arc::new(vec![255; 40 * 40 * 4]),
    };
    let lines = [OcrTextLine {
        x: 8.0,
        y: 8.0,
        w: 12.0,
        h: 12.0,
        ..Default::default()
    }];
    let original = repair_key(&state, &frame, &lines, 1, "model-a");
    assert_eq!(repair_key(&state, &frame, &lines, 1, "model-a"), original);
    let displayed = crate::core::utils::smart_hash(&frame.data);
    assert!(frame_matches_translation_cached(&state, &frame, displayed));
    assert!(!frame_matches_translation_cached(
        &state,
        &frame,
        displayed.wrapping_add(1)
    ));

    let mut moved = lines.clone();
    moved[0].x += 1.0;
    assert_ne!(repair_key(&state, &frame, &moved, 1, "model-a"), original);
    assert_ne!(repair_key(&state, &frame, &lines, 2, "model-a"), original);
    assert_ne!(repair_key(&state, &frame, &lines, 1, "model-b"), original);
    let mut changed = frame.data.as_ref().clone();
    changed[0] = 0;
    let changed_frame = FrameRgba {
        data: Arc::new(changed),
        ..frame.clone()
    };
    assert_ne!(
        repair_key(&state, &changed_frame, &lines, 1, "model-a"),
        original
    );
    assert!(!frame_matches_translation_cached(
        &state,
        &changed_frame,
        displayed
    ));
    let weak = Arc::downgrade(&changed_frame.data);
    drop(changed_frame);
    assert!(
        weak.upgrade().is_none(),
        "memoization must not retain full screenshot pixels"
    );
}

/// Opt-in benchmark against local models. Uses synthetic project fixtures,
/// not the user's screen or network, and keeps the normal test suite fast.
#[test]
#[ignore = "requires local PaddleOCR and Hayai test models and DirectML"]
fn benchmark_translation_pipeline_components() {
    use crate::core::ports::OcrEngine;
    use crate::infrastructure::settings::{GpuBackend, PpocrModelSuite};
    use std::time::Instant;

    fn median(samples: &mut [f64]) -> f64 {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    }
    fn ms(elapsed: std::time::Duration) -> f64 {
        elapsed.as_secs_f64() * 1000.0
    }

    let input = image::open("tests/fixtures/ocr-layout-synthetic.png")
        .unwrap()
        .to_rgba8();
    let frame = FrameRgba {
        width: input.width(),
        height: input.height(),
        data: Arc::new(input.into_raw()),
    };
    let mut detected = Vec::new();
    eprintln!(
        "BENCH fixture={}x{} pid={}",
        frame.width,
        frame.height,
        std::process::id()
    );
    let mut frame_hash_samples = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        std::hint::black_box(crate::core::utils::smart_hash(&frame.data));
        frame_hash_samples.push(ms(start.elapsed()));
    }
    eprintln!(
        "BENCH full_frame_hash median_ms={:.2}",
        median(&mut frame_hash_samples)
    );
    let mut blur_samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        std::hint::black_box(
            crate::user_interface::blur_background::blurred_frame(&frame, false).unwrap(),
        );
        blur_samples.push(ms(start.elapsed()));
    }
    eprintln!(
        "BENCH blur_compute median_ms={:.2}",
        median(&mut blur_samples)
    );
    for scale in [1.0, 2.0] {
        let config = crate::infrastructure::settings::ImageProcessingSettings {
            resize_scale: scale,
            ..Default::default()
        };
        let mut samples = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let (data, width, height) =
                crate::core::usecases::image_processing_usecase::process_image_for_ocr(
                    &frame.data,
                    frame.width,
                    frame.height,
                    &config,
                );
            samples.push(ms(start.elapsed()));
            assert_eq!(data.len(), width as usize * height as usize * 4);
            std::hint::black_box(data);
        }
        eprintln!(
            "BENCH preprocess scale={scale} median_ms={:.2}",
            median(&mut samples)
        );
    }
    let config = crate::infrastructure::settings::ImageProcessingSettings::default();
    let mut shared_samples = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let (processed, _) =
            crate::core::usecases::image_processing_usecase::process_frame_for_ocr(&frame, &config);
        shared_samples.push(ms(start.elapsed()));
        assert!(Arc::ptr_eq(&processed.data, &frame.data));
    }
    eprintln!(
        "BENCH preprocess_shared scale=1 median_ms={:.4}",
        median(&mut shared_samples)
    );
    for backend in [GpuBackend::Cpu, GpuBackend::DirectMl] {
        let engine = crate::adapters::ocr::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
            "target/ocr-model-check/models".into(),
            PpocrModelSuite::CnEnMobile,
            backend,
            0,
            4,
        );
        let start = Instant::now();
        let first = engine.recognize_lines(frame.clone(), None).unwrap();
        let cold = ms(start.elapsed());
        let mut samples = Vec::new();
        for _ in 0..6 {
            let start = Instant::now();
            let lines = engine.recognize_lines(frame.clone(), None).unwrap();
            samples.push(ms(start.elapsed()));
            assert_eq!(lines.len(), first.len());
        }
        eprintln!(
            "BENCH ocr backend={backend:?} cold_ms={cold:.2} median_ms={:.2} lines={}",
            median(&mut samples),
            first.len()
        );
        detected = first;
    }
    assert!(!detected.is_empty());

    let mut hash_samples = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        hash_repair_pixels(&frame, &detected, &mut hash);
        std::hint::black_box(hash.finish());
        hash_samples.push(ms(start.elapsed()));
    }
    let mut prep_samples = Vec::new();
    let mut prepared = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let mut regions = Vec::new();
        for line in &detected {
            if let Some(mut region) = adaptive_inpaint::prepare(&frame, std::slice::from_ref(line))
            {
                if fit_repair_mask(&mut region, line, &detected) != MaskFit::TooBroad {
                    regions.push(region);
                }
            }
        }
        prep_samples.push(ms(start.elapsed()));
        prepared = regions;
    }
    assert!(
        !prepared.is_empty(),
        "fixture needs at least one suitable inpaint mask"
    );
    eprintln!(
        "BENCH inpaint lines={} suitable={} hash_median_ms={:.2} prepare_all_median_ms={:.2}",
        detected.len(),
        prepared.len(),
        median(&mut hash_samples),
        median(&mut prep_samples)
    );
    let state = Arc::new(Mutex::new(State::default()));
    repair_key(&state, &frame, &detected, 0, "benchmark");
    let mut memo_samples = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        std::hint::black_box(repair_key(&state, &frame, &detected, 0, "benchmark"));
        memo_samples.push(ms(start.elapsed()));
    }
    eprintln!(
        "BENCH inpaint_hash_cached lines={} median_ms={:.4}",
        detected.len(),
        median(&mut memo_samples)
    );
    let context_start = Instant::now();
    let contexts: Vec<_> = prepared
        .iter()
        .take(3)
        .map(|region| adaptive_inpaint::hayai_context(&frame, region).unwrap())
        .collect();
    eprintln!(
        "BENCH hayai_context count={} total_ms={:.2}",
        contexts.len(),
        ms(context_start.elapsed())
    );
    for backend in [GpuBackend::Cpu, GpuBackend::DirectMl] {
        let start = Instant::now();
        let mut model = crate::adapters::inpaint::HayaiInpainter::new(
            std::path::Path::new("target/inpaint-check/hayai-inpaint-nano.onnx"),
            backend,
            0,
            4,
        )
        .unwrap();
        let load = ms(start.elapsed());
        let start = Instant::now();
        model.repair(&contexts[0]).unwrap();
        let cold = ms(start.elapsed());
        let mut samples = Vec::new();
        for context in &contexts {
            let start = Instant::now();
            let patch = model.repair(context).unwrap();
            assert!(patch.rgba.chunks_exact(4).any(|pixel| pixel[3] > 0));
            samples.push(ms(start.elapsed()));
        }
        eprintln!(
            "BENCH hayai backend={backend:?} cpu_fallback={} load_ms={load:.2} cold_ms={cold:.2} median_ms={:.2} samples={}",
            model.used_cpu_fallback(),
            median(&mut samples),
            samples.len()
        );
    }
}

fn closely_spaced_strokes_on_textured_context() -> (FrameRgba, [OcrTextLine; 1]) {
    let mut data = vec![255u8; 100 * 60 * 4];
    for y in 9..42 {
        for x in 7..12 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    for y in 22..30 {
        for x in (21..55).step_by(3) {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 20.0,
        y: 20.0,
        w: 36.0,
        h: 12.0,
        ..Default::default()
    }];
    (frame, lines)
}

#[test]
fn broad_padding_is_tightened_without_losing_detected_strokes() {
    let (frame, lines) = closely_spaced_strokes_on_textured_context();
    let mut region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
    assert!(region.textured);
    let limit = ((lines[0].w as f64 + 4.0) * (lines[0].h as f64 + 4.0) * 0.55) as usize;
    let before = region.mask.iter().filter(|&&p| p != 0).count();
    assert!(before > limit, "fixture must trigger the broad-mask guard");
    let original = region.mask.clone();
    let core = region.core_mask.clone().unwrap();
    assert_eq!(
        fit_repair_mask(&mut region, &lines[0], &lines),
        MaskFit::Tightened
    );
    let after = region.mask.iter().filter(|&&p| p != 0).count();
    assert!(after <= limit && after < before);
    assert!(
        core.iter()
            .zip(&region.mask)
            .all(|(&c, &m)| c == 0 || m != 0)
    );
    assert!(
        region
            .mask
            .iter()
            .zip(original)
            .all(|(&new, old)| new == 0 || old != 0)
    );
}

#[test]
fn broad_detected_pixels_are_not_discarded_to_force_a_repair() {
    let (frame, lines) = closely_spaced_strokes_on_textured_context();
    let mut region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
    region.core_mask = Some(region.mask.clone());
    let original = region.mask.clone();
    assert_eq!(
        fit_repair_mask(&mut region, &lines[0], &lines),
        MaskFit::TooBroad
    );
    assert_eq!(region.mask, original);
}

#[test]
#[ignore = "requires the local Hayai ONNX model"]
fn real_hayai_repairs_previously_rejected_broad_padding() {
    let (frame, lines) = closely_spaced_strokes_on_textured_context();
    let core = adaptive_inpaint::prepare(&frame, &lines)
        .unwrap()
        .core_mask
        .unwrap();
    let state = Arc::new(Mutex::new(State::default()));
    let perf = PerformanceSettings {
        gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu,
        worker_threads: 2,
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        let _ = request_with_paths(
            &state,
            frame.clone(),
            &lines,
            0,
            &perf,
            Some("target/inpaint-check/hayai-inpaint-nano.onnx".into()),
        );
        if state.lock().finished {
            let state = state.lock();
            assert_eq!(state.progress.ai_repaired, 1, "{:?}", state.progress);
            assert_eq!(state.progress.tightened_masks, 1);
            assert_eq!(state.progress.broad_masks, 0);
            let patch = state.patches[0].as_ref().unwrap();
            assert!(
                core.iter()
                    .zip(patch.rgba.chunks_exact(4))
                    .all(|(&c, rgba)| c == 0 || rgba[3] == 255)
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Hayai worker timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn dense_mask_is_allowed_on_solid_background_but_not_on_artwork() {
    let mut data = vec![255u8; 100 * 60 * 4];
    for y in 22..35 {
        for x in 23..57 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 20.0,
        y: 20.0,
        w: 40.0,
        h: 16.0,
        ..Default::default()
    }];
    let region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
    let ratio = region.mask.iter().filter(|&&p| p != 0).count() as f64
        / ((lines[0].w as f64 + 4.0) * (lines[0].h as f64 + 4.0));
    assert!(
        ratio > 0.55 && ratio < 0.85,
        "unexpected mask coverage: {ratio}"
    );
    assert_eq!(mask_coverage_limit(&region, &lines[0], &lines), 0.85);
    assert!(safe_fast_preview(&region, &lines[0], &lines).is_some());
    let mut textured = region.clone();
    textured.textured = true;
    assert_eq!(mask_coverage_limit(&textured, &lines[0], &lines), 0.55);
    assert!(safe_fast_preview(&textured, &lines[0], &lines).is_none());
}

#[test]
fn unavailable_mask_is_reported_separately_from_missing_model() {
    let frame = FrameRgba {
        width: 80,
        height: 50,
        data: Arc::new(vec![255; 80 * 50 * 4]),
    };
    let lines = [OcrTextLine {
        x: 20.0,
        y: 15.0,
        w: 20.0,
        h: 10.0,
        ..Default::default()
    }];
    let state = Arc::new(Mutex::new(State::default()));
    let perf = PerformanceSettings::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let _ = request_with_paths(
            &state,
            frame.clone(),
            &lines,
            0,
            &perf,
            Some("unused-model.onnx".into()),
        );
        if state.lock().finished {
            let progress = state.lock().progress().0;
            assert_eq!(progress.unavailable_masks, 1);
            assert_eq!(progress.rejected, 1);
            assert!(!progress.missing_inpaint_model);
            assert_eq!(progress.errors, 0);
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires the local Hayai ONNX model"]
fn dense_solid_mask_is_sent_to_real_hayai() {
    let mut data = vec![255u8; 100 * 60 * 4];
    for y in 22..35 {
        for x in 23..57 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 20.0,
        y: 20.0,
        w: 40.0,
        h: 16.0,
        ..Default::default()
    }];
    let state = Arc::new(Mutex::new(State::default()));
    let perf = PerformanceSettings {
        gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu,
        worker_threads: 2,
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        let _ = request_with_paths(
            &state,
            frame.clone(),
            &lines,
            0,
            &perf,
            Some("target/inpaint-check/hayai-inpaint-nano.onnx".into()),
        );
        if state.lock().finished {
            let state = state.lock();
            assert_eq!(state.progress.ai_repaired, 1, "{:?}", state.progress);
            assert_eq!(state.progress.rejected, 0);
            assert!(state.patches[0].is_some());
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
#[ignore = "requires the local Hayai ONNX model"]
fn real_hayai_inpaints_colored_background() {
    let background = [130u8, 180, 210];
    let ink = [20u8, 20, 20];
    let mut data = vec![0u8; 100 * 60 * 4];
    for pixel in data.chunks_exact_mut(4) {
        pixel[..3].copy_from_slice(&background);
        pixel[3] = 255;
    }
    for y in 25..34 {
        for x in [40, 41, 50, 51, 60, 61] {
            data[(y * 100 + x) * 4..(y * 100 + x) * 4 + 3].copy_from_slice(&ink);
        }
    }
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 38.0,
        y: 23.0,
        w: 28.0,
        h: 13.0,
        ..Default::default()
    }];
    let state = Arc::new(Mutex::new(State::default()));
    let perf = PerformanceSettings {
        gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu,
        worker_threads: 2,
        ..Default::default()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        let _ = request_with_paths(
            &state,
            frame.clone(),
            &lines,
            0,
            &perf,
            Some("target/inpaint-check/hayai-inpaint-nano.onnx".into()),
        );
        if state.lock().finished {
            let state = state.lock();
            assert_eq!(state.progress.ai_repaired, 1, "{:?}", state.progress);
            let patch = state.patches[0].as_ref().unwrap();
            let i = (((29 - patch.y) * patch.width + (40 - patch.x)) * 4) as usize;
            let after = (0..3)
                .map(|c| (i32::from(patch.rgba[i + c]) - i32::from(background[c])).abs())
                .sum::<i32>();
            let before = (0..3)
                .map(|c| (i32::from(ink[c]) - i32::from(background[c])).abs())
                .sum::<i32>();
            assert_eq!(patch.rgba[i + 3], 255);
            assert!(
                after < before,
                "repaired pixel is farther from the background: before={before}, after={after}"
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Hayai worker timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn flat_bubble_ignores_nearby_ocr_lines_but_rejects_artwork() {
    let mut data = vec![255u8; 100 * 60 * 4];
    for y in 15..22 {
        for x in 28..31 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    for y in 31..38 {
        for x in 28..31 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let lines = [
        OcrTextLine {
            x: 26.0,
            y: 13.0,
            w: 7.0,
            h: 11.0,
            ..Default::default()
        },
        OcrTextLine {
            x: 26.0,
            y: 29.0,
            w: 7.0,
            h: 11.0,
            ..Default::default()
        },
    ];
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data.clone()),
    };
    let region = adaptive_inpaint::prepare(&frame, &lines[..1]).unwrap();
    assert!(safe_fast_preview(&region, &lines[0], &lines).is_some());
    for y in 2..29 {
        for x in 13..20 {
            let i = (y * 100 + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let busy = FrameRgba {
        data: Arc::new(data),
        ..frame
    };
    let region = adaptive_inpaint::prepare(&busy, &lines[..1]).unwrap();
    assert!(safe_fast_preview(&region, &lines[0], &lines).is_none());
}

#[test]
#[ignore = "requires the installed Cyrillic PaddleOCR models"]
fn real_cyrillic_ocr_at_four_times_scale_repairs_a_white_bubble() {
    use crate::core::ports::OcrEngine;
    use crate::infrastructure::settings::{
        GpuBackend, ImageProcessingSettings, PpocrModelSuite, TextDetectorMode,
    };
    let image = image::open("tests/fixtures/ocr-cyrillic.png")
        .unwrap()
        .to_rgba8();
    let frame = FrameRgba {
        width: image.width(),
        height: image.height(),
        data: Arc::new(image.into_raw()),
    };
    let engine: Arc<dyn OcrEngine> = Arc::new(
        crate::adapters::ocr::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
            "target/release/models/ppocr".into(),
            PpocrModelSuite::CyrillicMobile,
            GpuBackend::Cpu,
            0,
            2,
        ),
    );
    let image_settings = ImageProcessingSettings {
        grayscale: true,
        resize_scale: 4.0,
        ..Default::default()
    };
    let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
        &frame,
        &engine,
        None,
        None,
        TextDetectorMode::None,
        &image_settings,
        false,
    )
    .unwrap();
    let lines: Vec<_> = groups.into_iter().flatten().collect();
    assert!(
        !lines.is_empty(),
        "PaddleOCR did not find the Cyrillic fixture"
    );
    let mut repaired = 0;
    for line in &lines {
        if let Some(region) = adaptive_inpaint::prepare(&frame, std::slice::from_ref(line)) {
            if safe_fast_preview(&region, line, &lines).is_some() {
                repaired += 1;
            }
        }
    }
    assert!(
        repaired > 0,
        "no Cyrillic OCR line qualified for solid-background repair"
    );
}

#[test]
#[ignore = "requires the installed Cyrillic PaddleOCR models"]
fn real_cyrillic_page_repairs_multiple_nearby_lines() {
    use crate::core::ports::OcrEngine;
    use crate::infrastructure::settings::{
        GpuBackend, ImageProcessingSettings, PpocrModelSuite, TextDetectorMode,
    };
    let source = image::open("tests/fixtures/ocr-cyrillic.png")
        .unwrap()
        .to_rgba8();
    let crop = image::imageops::crop_imm(&source, 20, 45, 330, 70).to_image();
    let line_image = image::imageops::resize(&crop, 150, 32, image::imageops::FilterType::Triangle);
    let mut page = image::RgbaImage::from_pixel(640, 360, image::Rgba([255, 255, 255, 255]));
    for row in 0..8 {
        for col in 0..3 {
            image::imageops::overlay(&mut page, &line_image, 15 + col * 200, 15 + row * 42);
        }
    }
    let frame = FrameRgba {
        width: page.width(),
        height: page.height(),
        data: Arc::new(page.into_raw()),
    };
    let engine: Arc<dyn OcrEngine> = Arc::new(
        crate::adapters::ocr::builtin_paddle_ocr_adapter::BuiltinPaddleOcr::new(
            "target/release/models/ppocr".into(),
            PpocrModelSuite::CyrillicMobile,
            GpuBackend::Cpu,
            0,
            2,
        ),
    );
    let image_settings = ImageProcessingSettings {
        grayscale: true,
        resize_scale: 4.0,
        ..Default::default()
    };
    let (groups, _, _) = crate::core::usecases::pipeline_ocr::perform_ocr(
        &frame,
        &engine,
        None,
        None,
        TextDetectorMode::None,
        &image_settings,
        false,
    )
    .unwrap();
    let lines: Vec<_> = groups.into_iter().flatten().collect();
    let repaired = lines
        .iter()
        .filter(|line| {
            adaptive_inpaint::prepare(&frame, std::slice::from_ref(line))
                .and_then(|region| safe_fast_preview(&region, line, &lines))
                .is_some()
        })
        .count();
    eprintln!("Cyrillic page: {repaired}/{} lines repaired", lines.len());
    assert!(
        lines.len() >= 8,
        "fixture should contain many detected lines"
    );
    assert!(
        repaired * 100 >= lines.len() * 75,
        "too many clean speech-bubble lines were skipped"
    );
}

#[test]
fn capture_match_requires_the_displayed_translation_frame() {
    let frame = FrameRgba {
        width: 8,
        height: 8,
        data: Arc::new(vec![0; 8 * 8 * 4]),
    };
    let hash = crate::core::utils::smart_hash(&frame.data);
    assert!(!frame_matches_translation(&frame, 0));
    assert!(frame_matches_translation(&frame, hash));
    let changed = FrameRgba {
        data: Arc::new(vec![255; 8 * 8 * 4]),
        ..frame
    };
    assert!(!frame_matches_translation(&changed, hash));
}

#[test]
#[ignore = "requires the local inpaint model files"]
fn hayai_worker_repairs_classic_mask_on_cpu_and_directml() {
    let (width, height) = (100usize, 60usize);
    let mut data = vec![255u8; width * height * 4];
    // Artwork outside the text makes this a textured crop.
    for y in 4..55 {
        for x in [26, 27, 28] {
            data[(y * width + x) * 4..(y * width + x) * 4 + 3].fill(0);
        }
    }
    for y in 25..34 {
        for x in [40, 41, 50, 51, 60, 61] {
            data[(y * width + x) * 4..(y * width + x) * 4 + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: width as u32,
        height: height as u32,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 38.0,
        y: 23.0,
        w: 28.0,
        h: 13.0,
        ..Default::default()
    }];
    let region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
    assert!(safe_fast_preview(&region, &lines[0], &lines).is_none());
    for backend in [
        crate::infrastructure::settings::GpuBackend::Cpu,
        crate::infrastructure::settings::GpuBackend::DirectMl,
    ] {
        let settings = PerformanceSettings {
            gpu_backend: backend,
            worker_threads: 2,
            ..Default::default()
        };
        let state = Arc::new(Mutex::new(State::default()));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
        loop {
            let _ = request_with_paths(
                &state,
                frame.clone(),
                &lines,
                0,
                &settings,
                Some("target/inpaint-check/hayai-inpaint-nano.onnx".into()),
            );
            if state.lock().finished {
                let (progress, repaired) = state.lock().progress();
                assert_eq!(progress.ai_repaired, 1, "Hayai did not run: {progress:?}");
                assert_eq!(progress.errors, 0);
                assert_eq!(repaired, 1);
                assert!(state.lock().patches[0].is_some());
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Hayai worker timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[test]
#[ignore = "requires the local Hayai ONNX model"]
fn hayai_worker_refines_a_flat_classic_preview() {
    let mut data = vec![255u8; 100 * 60 * 4];
    for y in 25..34 {
        for x in [40, 41, 50, 51, 60, 61] {
            data[(y * 100 + x) * 4..(y * 100 + x) * 4 + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: 100,
        height: 60,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 38.0,
        y: 23.0,
        w: 28.0,
        h: 13.0,
        ..Default::default()
    }];
    let region = adaptive_inpaint::prepare(&frame, &lines).unwrap();
    assert!(safe_fast_preview(&region, &lines[0], &lines).is_some());
    let settings = PerformanceSettings {
        gpu_backend: crate::infrastructure::settings::GpuBackend::Cpu,
        worker_threads: 2,
        ..Default::default()
    };
    let state = Arc::new(Mutex::new(State::default()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    loop {
        let _ = request_with_paths(
            &state,
            frame.clone(),
            &lines,
            0,
            &settings,
            Some("target/inpaint-check/hayai-inpaint-nano.onnx".into()),
        );
        if state.lock().finished {
            let state = state.lock();
            assert_eq!(state.progress.ai_repaired, 1, "{:?}", state.progress);
            assert_eq!(state.progress.errors, 0);
            assert!(
                state.revision >= 3,
                "the Hayai result must replace the fast preview"
            );
            assert!(state.patches[0].is_some());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Hayai worker timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn fast_preview_refuses_unverifiable_context() {
    let region = adaptive_inpaint::RepairRegion {
        x: 0,
        y: 0,
        width: 2,
        height: 2,
        rgb: vec![100; 12],
        mask: vec![1, 0, 0, 0],
        core_mask: None,
        textured: true,
    };
    let line = OcrTextLine {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
        ..Default::default()
    };
    assert!(safe_fast_preview(&region, &line, std::slice::from_ref(&line)).is_none());
}

#[test]
fn changing_pixels_outside_repair_context_does_not_restart_work() {
    let frame = FrameRgba {
        width: 1000,
        height: 600,
        data: Arc::new(vec![255; 1000 * 600 * 4]),
    };
    let lines = [OcrTextLine {
        x: 300.0,
        y: 300.0,
        w: 8.0,
        h: 12.0,
        ..Default::default()
    }];
    let fingerprint = |frame: &FrameRgba| {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        hash_repair_pixels(frame, &lines, &mut hash);
        hash.finish()
    };
    let mut data = frame.data.as_ref().clone();
    data[(500 * 1000 + 900) * 4] = 0;
    let outside = FrameRgba {
        data: Arc::new(data.clone()),
        ..frame.clone()
    };
    assert_eq!(fingerprint(&frame), fingerprint(&outside));
    data[(305 * 1000 + 302) * 4] = 0;
    let inside = FrameRgba {
        data: Arc::new(data),
        ..frame.clone()
    };
    assert_ne!(fingerprint(&frame), fingerprint(&inside));
}

#[test]
fn hayai_fingerprint_includes_the_larger_native_context() {
    let frame = FrameRgba {
        width: 800,
        height: 800,
        data: Arc::new(vec![255; 800 * 800 * 4]),
    };
    let lines = [OcrTextLine {
        x: 390.0,
        y: 390.0,
        w: 20.0,
        h: 20.0,
        ..Default::default()
    }];
    let fingerprint = |frame: &FrameRgba| {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        hash_repair_pixels(frame, &lines, &mut hash);
        hash.finish()
    };
    let mut data = frame.data.as_ref().clone();
    data[(300 * 800 + 300) * 4] = 0;
    let changed = FrameRgba {
        data: Arc::new(data),
        ..frame.clone()
    };
    assert_ne!(fingerprint(&frame), fingerprint(&changed));
}

#[test]
fn old_workers_cannot_publish_over_new_requests() {
    let mut state = State {
        key: 2,
        patches: vec![None],
        ..State::default()
    };
    let patch = RepairPatch {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        rgba: vec![1, 2, 3, 255],
    };
    assert!(!publish(&mut state, 1, 0, patch.clone()));
    assert!(state.patches[0].is_none());
    assert!(publish(&mut state, 2, 0, patch));
    assert_eq!(state.revision, 1);
}

#[test]
fn outdated_worker_cannot_change_new_progress() {
    let state = Arc::new(Mutex::new(State {
        key: 2,
        ..Default::default()
    }));
    assert!(!progress(&state, 1, |p| p.phase = AdaptivePhase::Failed));
    assert_eq!(state.lock().progress().0.phase, AdaptivePhase::Waiting);
    assert!(progress(&state, 2, |p| p.phase = AdaptivePhase::Inpainting));
    assert_eq!(state.lock().progress().0.phase, AdaptivePhase::Inpainting);
}

#[test]
fn retry_discards_old_results_without_starting_a_second_worker() {
    let mut state = State {
        key: 42,
        busy: true,
        finished: true,
        patches: vec![None],
        ..Default::default()
    };
    state.retry();
    assert_ne!(state.key, 42);
    assert!(state.busy);
    assert!(!state.finished);
    assert!(state.patches.is_empty());
    let patch = RepairPatch {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        rgba: vec![0; 4],
    };
    assert!(!publish(&mut state, 42, 0, patch));
}

#[test]
fn worker_produces_fast_patch_for_plain_background() {
    let mut data = vec![255u8; 64 * 32 * 4];
    for y in 10..20 {
        for x in 24..28 {
            let index = (y * 64 + x) * 4;
            data[index..index + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: 64,
        height: 32,
        data: Arc::new(data),
    };
    let lines = [OcrTextLine {
        x: 22.0,
        y: 8.0,
        w: 8.0,
        h: 14.0,
        ..Default::default()
    }];
    let state = Arc::new(Mutex::new(State::default()));
    let settings = PerformanceSettings::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some((_, patches)) =
            request_with_paths(&state, frame.clone(), &lines, 0, &settings, None)
        {
            let patch = patches[0].as_ref().unwrap();
            let i = (((12 - patch.y) * patch.width + (25 - patch.x)) * 4) as usize;
            assert_eq!(&patch.rgba[i..i + 4], &[255, 255, 255, 255]);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "worker did not publish a patch"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn one_unusable_line_does_not_prevent_distant_lines_from_being_repaired() {
    let width = 3000usize;
    let height = 40usize;
    let mut data = vec![255u8; width * height * 4];
    for y in 12..20 {
        for x in [24, 25, 26, 2850, 2851, 2852] {
            let i = (y * width + x) * 4;
            data[i..i + 3].fill(0);
        }
    }
    let frame = FrameRgba {
        width: width as u32,
        height: height as u32,
        data: Arc::new(data),
    };
    let line = |x| OcrTextLine {
        x,
        y: 10.0,
        w: 8.0,
        h: 12.0,
        ..Default::default()
    };
    let lines = [line(22.0), line(1500.0), line(2848.0)];
    let state = Arc::new(Mutex::new(State::default()));
    let settings = PerformanceSettings::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let result = request_with_paths(&state, frame.clone(), &lines, 0, &settings, None);
        if let Some((_, patches)) = result {
            if patches[0].is_some() && patches[2].is_some() && state.lock().finished {
                assert!(patches[1].is_none());
                let (progress, repaired) = state.lock().progress();
                assert_eq!(progress.phase, AdaptivePhase::Finished);
                assert_eq!(
                    (
                        progress.processed,
                        progress.total,
                        progress.rejected,
                        repaired
                    ),
                    (3, 3, 1, 2)
                );
                assert!(progress.missing_inpaint_model);
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "valid lines were not repaired"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
