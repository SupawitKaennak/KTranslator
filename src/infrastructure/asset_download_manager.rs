use anyhow::Result;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub struct ModelAsset<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub path: &'a str,
}

pub const MANGA_MODELS: [ModelAsset<'static>; 10] = [
    ModelAsset {
        name: "YOLO Text Detector",
        url: "https://huggingface.co/deepghs/manga109_yolo/resolve/main/v2023.12.07_s/model.onnx",
        path: "models/manga-ocr/manga109_yolo_s.onnx",
    },
    ModelAsset {
        name: "Manga-OCR Encoder",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/encoder_model.onnx",
        path: "models/manga-ocr/encoder_model.onnx",
    },
    ModelAsset {
        name: "Manga-OCR Decoder",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/decoder_model.onnx",
        path: "models/manga-ocr/decoder_model.onnx",
    },
    ModelAsset {
        name: "Manga-OCR Tokenizer",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/tokenizer.json",
        path: "models/manga-ocr/tokenizer.json",
    },
    ModelAsset {
        name: "Manga-OCR Config",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/config.json",
        path: "models/manga-ocr/config.json",
    },
    ModelAsset {
        name: "Manga-OCR Preprocessor",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/preprocessor_config.json",
        path: "models/manga-ocr/preprocessor_config.json",
    },
    ModelAsset {
        name: "Manga-OCR Generation Config",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/generation_config.json",
        path: "models/manga-ocr/generation_config.json",
    },
    ModelAsset {
        name: "Manga-OCR Special Tokens",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/special_tokens_map.json",
        path: "models/manga-ocr/special_tokens_map.json",
    },
    ModelAsset {
        name: "Manga-OCR Tokenizer Config",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/tokenizer_config.json",
        path: "models/manga-ocr/tokenizer_config.json",
    },
    ModelAsset {
        name: "Manga-OCR Vocab",
        url: "https://huggingface.co/l0wgear/manga-ocr-2025-onnx/resolve/main/vocab.txt",
        path: "models/manga-ocr/vocab.txt",
    },
];

/// PP-OCRv6 Small models for Built-in PaddleOCR (det + rec + dict).
/// Total ~30MB — latest PP-OCR models with improved accuracy.
pub const PPOCR_MOBILE_MODELS: [ModelAsset<'static>; 3] = [
    ModelAsset {
        name: "PP-OCRv6 Detection (Small)",
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_det.onnx",
        path: "models/ppocr/det.onnx",
    },
    ModelAsset {
        name: "PP-OCRv6 Recognition (Small)",
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_rec.onnx",
        path: "models/ppocr/rec.onnx",
    },
    ModelAsset {
        name: "PP-OCRv6 Dictionary",
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_dict.txt",
        path: "models/ppocr/dict.txt",
    },
];

pub const BUBBLE_YOLO_MODEL: ModelAsset<'static> = ModelAsset {
    name: "YOLO Bubble Detector (Manga-Bubble-YOLO)",
    url: "https://huggingface.co/Kiuyha/Manga-Bubble-YOLO/resolve/main/onnx/yolo26n.onnx",
    path: "models/bubble-yolo/yolo26n.onnx",
};

pub const BUBBLE_YOLO_SMALL_MODEL: ModelAsset<'static> = ModelAsset {
    name: "YOLO Bubble Detector Small (Manga-Bubble-YOLO)",
    url: "https://huggingface.co/Kiuyha/Manga-Bubble-YOLO/resolve/fb64650/onnx/yolo26s.onnx",
    path: "models/bubble-yolo/yolo26s.onnx",
};

pub const COMIC_TEXT_MODEL: ModelAsset<'static> = ModelAsset {
    name: "Comic Text and Bubble Detector",
    url: "https://huggingface.co/ogkalu/comic-text-and-bubble-detector/resolve/16e8a622f91fabc6b5b65c96d32d1183f8843546/detector-v4-s_int8.onnx",
    path: "models/comic-text-detector/detector-v4-s_int8.onnx",
};
const COMIC_TEXT_SHA256: &str = "5fe9e4f576e49d4e7e8b0e029d6d3cdc252abd4694113e1cae120e62c931ea79";

pub fn verify_comic_text_model(path: &std::path::Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|e| {
        anyhow::anyhow!(
            "Comic text detector model unavailable at {}: {e}",
            path.display()
        )
    })?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    anyhow::ensure!(
        format!("{:x}", hash.finalize()) == COMIC_TEXT_SHA256,
        "Comic text detector model checksum mismatch"
    );
    Ok(())
}

/// Check the same search paths for both the UI and detector. Cache checksums
/// while a file's size and modification time are unchanged.
pub fn comic_text_model_path() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if !roots.iter().any(|root| root == parent) {
                roots.push(parent.to_path_buf());
            }
        }
    }
    resolve_comic_text_model(&roots)
}

fn resolve_comic_text_model(roots: &[PathBuf]) -> Option<PathBuf> {
    type Check = (u64, std::time::SystemTime, bool);
    static CACHE: std::sync::LazyLock<
        parking_lot::Mutex<std::collections::HashMap<PathBuf, Check>>,
    > = std::sync::LazyLock::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    for root in roots {
        let path = root.join(COMIC_TEXT_MODEL.path);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() <= 10 * 1024 * 1024 {
            continue;
        }
        let modified = meta.modified().ok();
        let cached = modified.and_then(|time| {
            CACHE
                .lock()
                .get(&path)
                .filter(|(size, last, _)| *size == meta.len() && *last == time)
                .map(|(_, _, valid)| *valid)
        });
        let valid = cached.unwrap_or_else(|| {
            let valid = verify_comic_text_model(&path).is_ok();
            if let Some(time) = modified {
                CACHE.lock().insert(path.clone(), (meta.len(), time, valid));
            }
            valid
        });
        if valid {
            return Some(path);
        }
    }
    None
}

pub async fn download_comic_text_model(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
) -> Result<()> {
    download_asset_list(&[COMIC_TEXT_MODEL], &progress_tx, true, None).await?;
    let _ = progress_tx.send(DownloadProgress {
        current_file: "Comic Text and Bubble Detector downloaded successfully!".into(),
        progress: 1.0,
        is_downloading: false,
        error: None,
        kind: None,
    });
    Ok(())
}

fn bubble_yolo_asset(model: crate::core::settings::BubbleYoloModel) -> ModelAsset<'static> {
    match model {
        crate::core::settings::BubbleYoloModel::Nano => BUBBLE_YOLO_MODEL,
        crate::core::settings::BubbleYoloModel::Small => BUBBLE_YOLO_SMALL_MODEL,
    }
}

pub const HAYAI_NANO_MODEL: ModelAsset<'static> = ModelAsset {
    name: "Hayai Inpaint Nano",
    url: "https://huggingface.co/JustANormalTinkerer/hayai-inpaint-nano/resolve/85164ed9a23febf7d17ac8a303b89acf78262764/hayai_inpaint_nano_512.onnx",
    path: "models/hayai/hayai-inpaint-nano.onnx",
};

pub const HAYAI_MIN_BYTES: u64 = 8 * 1024 * 1024;

pub fn check_inpaint_model_exists() -> bool {
    inpaint_model_path().is_some()
}

/// Prefer the current folder, migrating a previously installed Hayai model
/// without deleting or overwriting the original file.
pub fn inpaint_model_path() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if !roots.iter().any(|root| root == parent) {
                roots.push(parent.to_path_buf());
            }
        }
    }
    resolve_inpaint_model(&roots, HAYAI_MIN_BYTES)
}

fn resolve_inpaint_model(roots: &[PathBuf], min_bytes: u64) -> Option<PathBuf> {
    let valid = |path: &std::path::Path| {
        fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > min_bytes)
    };
    for root in roots {
        let current = root.join(HAYAI_NANO_MODEL.path);
        if valid(&current) {
            return Some(current);
        }
    }
    for root in roots {
        let previous = root.join("models/lama/hayai-inpaint-nano.onnx");
        if !valid(&previous) {
            continue;
        }
        let current = root.join(HAYAI_NANO_MODEL.path);
        // A pre-existing invalid destination is left alone; using the prior
        // model is safer than overwriting a file that may belong to the user.
        if !current.exists() {
            let copied = (|| -> std::io::Result<()> {
                let parent = current
                    .parent()
                    .ok_or_else(|| std::io::Error::other("Invalid model path"))?;
                fs::create_dir_all(parent)?;
                let mut source = fs::File::open(&previous)?;
                let expected = source.metadata()?.len();
                let mut staged = tempfile::NamedTempFile::new_in(parent)?;
                let copied = std::io::copy(&mut source, &mut staged)?;
                if copied != expected {
                    return Err(std::io::Error::other("Incomplete model copy"));
                }
                staged.flush()?;
                staged
                    .persist_noclobber(&current)
                    .map_err(|error| error.error)?;
                Ok(())
            })();
            if let Err(error) = copied {
                tracing::warn!("Could not migrate Hayai model: {error}");
            }
        }
        if valid(&current) {
            return Some(current);
        }
        return Some(previous);
    }
    None
}

pub async fn download_inpaint_model(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
) -> Result<()> {
    download_asset_list(
        std::slice::from_ref(&HAYAI_NANO_MODEL),
        &progress_tx,
        true,
        None,
    )
    .await?;
    anyhow::ensure!(
        check_inpaint_model_exists(),
        "Downloaded inpainting model is incomplete"
    );
    let _ = progress_tx.send(DownloadProgress {
        current_file: "Hayai Inpaint Nano downloaded successfully!".into(),
        progress: 1.0,
        is_downloading: false,
        error: None,
        kind: None,
    });
    Ok(())
}

/// Generic helper to check if a model file exists and is large enough to be valid.
pub fn check_model_exists(asset: &ModelAsset<'_>, min_bytes: u64) -> bool {
    let p = PathBuf::from(asset.path);
    if fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() > min_bytes) {
        return true;
    }
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            return fs::metadata(exe_dir.join(asset.path))
                .is_ok_and(|m| m.is_file() && m.len() > min_bytes);
        }
    }
    false
}

pub fn check_bubble_yolo_exists(model: crate::core::settings::BubbleYoloModel) -> bool {
    check_model_exists(&bubble_yolo_asset(model), 5 * 1024 * 1024)
}

pub use crate::core::types::DownloadProgress;

/// Generic download helper that downloads a list of model assets with progress reporting.
async fn download_asset_list(
    assets: &[ModelAsset<'_>],
    progress_tx: &tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
    force: bool,
    destination_root: Option<&std::path::Path>,
) -> Result<()> {
    // 1. Load overrides if any
    let mut overrides = std::collections::HashMap::new();
    if destination_root.is_none() {
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                let override_path = exe_dir.join("override_models.json");
                if let Ok(content) = fs::read_to_string(override_path) {
                    if let Ok(map) =
                        serde_json::from_str::<std::collections::HashMap<String, String>>(&content)
                    {
                        overrides = map;
                    }
                }
            }
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .build()?;

    // Keep one model suite together. The OCR engines prefer a working-dir
    // installation, so complete/update that installation if any file exists.
    let use_working_dir = destination_root.is_none()
        && assets
            .iter()
            .any(|asset| std::path::Path::new(asset.path).exists());
    let mut staged = Vec::new();
    for asset in assets {
        let mut dest_path = PathBuf::from(asset.path);

        // OCR resolves an existing working-directory model before the copy
        // beside the executable. Update that same file when it exists.
        if let Some(root) = destination_root {
            dest_path = root.join(asset.path);
        } else if !use_working_dir {
            if let Ok(exe_path) = std::env::current_exe() {
                if let Some(exe_dir) = exe_path.parent() {
                    dest_path = exe_dir.join(asset.path);
                }
            }
        }

        // Skip if exists and is valid size, UNLESS force is true
        if !force && dest_path.exists() {
            if let Ok(meta) = fs::metadata(&dest_path) {
                let is_onnx = dest_path.extension().and_then(|s| s.to_str()) == Some("onnx");
                // Several official PP-OCRv5 dictionaries are smaller than 5 KB.
                let threshold = if is_onnx { 1024 * 1024 } else { 0 };

                if meta.len() > threshold {
                    continue;
                }
            }
        }

        // Create directory
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut progress = DownloadProgress {
            current_file: asset.name.to_string(),
            progress: 0.0,
            is_downloading: true,
            error: None,
            kind: None,
        };
        let _ = progress_tx.send(progress.clone());

        // Check if the URL is overridden by exact URL or by model name
        let final_url = if let Some(url) = overrides.get(asset.url) {
            url
        } else if let Some(url) = overrides.get(asset.name) {
            url
        } else {
            asset.url
        };

        let mut response = client.get(final_url).send().await?.error_for_status()?;
        let total_size = response.content_length().unwrap_or(0);

        // Stage beside the final file and keep the installed model intact if
        // downloading any file in this set fails or is interrupted.
        let mut file = tempfile::NamedTempFile::new_in(
            dest_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new(".")),
        )?;
        let mut downloaded: u64 = 0;

        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk)?;
            downloaded += chunk.len() as u64;

            if total_size > 0 {
                let new_prog = downloaded as f32 / total_size as f32;
                if (new_prog - progress.progress).abs() > 0.01 {
                    progress.progress = new_prog;
                    let _ = progress_tx.send(progress.clone());
                }
            }
        }
        let is_onnx = dest_path.extension().and_then(|s| s.to_str()) == Some("onnx");
        let min_bytes = if asset.path == HAYAI_NANO_MODEL.path {
            HAYAI_MIN_BYTES
        } else if is_onnx {
            1024 * 1024
        } else {
            0
        };
        if downloaded <= min_bytes || (total_size > 0 && downloaded != total_size) {
            anyhow::bail!(
                "Downloaded model file is incomplete or too small: {}",
                asset.name
            );
        }
        file.flush()?;
        if asset.path == COMIC_TEXT_MODEL.path {
            verify_comic_text_model(file.path())?;
        }
        staged.push((file, dest_path));
    }

    install_staged(staged)
}

fn install_staged(staged: Vec<(tempfile::NamedTempFile, PathBuf)>) -> Result<()> {
    for (file, dest_path) in staged {
        file.persist(&dest_path).map_err(|error| {
            anyhow::anyhow!(
                "Could not install model at {}: {}",
                dest_path.display(),
                error.error
            )
        })?;
    }

    Ok(())
}

/// Download Manga-OCR models.
pub async fn download_models(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
    force: bool,
) -> Result<()> {
    download_asset_list(&MANGA_MODELS, &progress_tx, force, None).await?;

    let _ = progress_tx.send(DownloadProgress {
        current_file: "All files downloaded!".to_string(),
        progress: 1.0,
        is_downloading: false,
        error: None,
        kind: None,
    });

    Ok(())
}

/// Download PP-OCR models for Built-in PaddleOCR.
/// `suite` is passed explicitly (from the current in-memory settings) rather than
/// re-loading from disk, so the correct model set is always downloaded.
pub async fn download_ppocr_models(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
    force: bool,
    suite: crate::infrastructure::settings::PpocrModelSuite,
) -> Result<()> {
    download_ppocr_models_at(progress_tx, force, suite, None).await
}

async fn download_ppocr_models_at(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
    force: bool,
    suite: crate::infrastructure::settings::PpocrModelSuite,
    destination_root: Option<&std::path::Path>,
) -> Result<()> {
    let det_url = PPOCR_MOBILE_MODELS[0].url;
    let (rec_url, dict_url) = suite.get_urls();
    let folder_name = suite.folder_name();

    // Construct persistent path names within isolated subset directories
    let base_p = format!("models/ppocr/{}", folder_name);
    let det_p_owned = format!("{}/det.onnx", base_p);
    let rec_p_owned = format!("{}/rec.onnx", base_p);
    let dict_p_owned = format!("{}/dict.txt", base_p);

    let assets = [
        ModelAsset {
            name: "PP-OCR Detection",
            url: det_url,
            path: &det_p_owned,
        },
        ModelAsset {
            name: "PP-OCR Recognition",
            url: rec_url,
            path: &rec_p_owned,
        },
        ModelAsset {
            name: "PP-OCR Dictionary",
            url: dict_url,
            path: &dict_p_owned,
        },
    ];

    download_asset_list(&assets, &progress_tx, force, destination_root).await?;

    let _ = progress_tx.send(DownloadProgress {
        current_file: format!("PP-OCR suite '{}' downloaded successfully!", folder_name),
        progress: 1.0,
        is_downloading: false,
        error: None,
        kind: None,
    });

    Ok(())
}

pub async fn download_bubble_yolo_model(
    progress_tx: tokio::sync::mpsc::UnboundedSender<DownloadProgress>,
    force: bool,
    model: crate::core::settings::BubbleYoloModel,
) -> Result<()> {
    download_asset_list(&[bubble_yolo_asset(model)], &progress_tx, force, None).await?;

    let _ = progress_tx.send(DownloadProgress {
        current_file: "Bubble YOLO model downloaded successfully!".to_string(),
        progress: 1.0,
        is_downloading: false,
        error: None,
        kind: None,
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_model_status_rejects_missing_and_corrupt_large_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        assert!(resolve_comic_text_model(std::slice::from_ref(&root)).is_none());
        let path = root.join(COMIC_TEXT_MODEL.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = fs::File::create(&path).unwrap();
        file.set_len(11 * 1024 * 1024).unwrap();
        assert!(resolve_comic_text_model(&[root]).is_none());
    }

    #[test]
    fn bubble_models_download_to_distinct_matching_paths() {
        for model in [
            crate::core::settings::BubbleYoloModel::Nano,
            crate::core::settings::BubbleYoloModel::Small,
        ] {
            let asset = bubble_yolo_asset(model);
            assert!(asset.path.ends_with(model.file_name()));
            assert!(asset.url.ends_with(model.file_name()));
        }
        assert_ne!(BUBBLE_YOLO_MODEL.path, BUBBLE_YOLO_SMALL_MODEL.path);
    }

    #[test]
    fn migrates_hayai_to_new_folder_without_removing_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let previous = root.join("models/lama/hayai-inpaint-nano.onnx");
        let current = root.join(HAYAI_NANO_MODEL.path);
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::write(&previous, b"original-model").unwrap();
        assert_eq!(
            resolve_inpaint_model(std::slice::from_ref(&root), 4),
            Some(current.clone())
        );
        assert_eq!(fs::read(&current).unwrap(), b"original-model");
        assert_eq!(fs::read(&previous).unwrap(), b"original-model");
        fs::write(&previous, b"changed-old-model").unwrap();
        assert_eq!(resolve_inpaint_model(&[root], 4), Some(current.clone()));
        assert_eq!(fs::read(current).unwrap(), b"original-model");
    }

    #[test]
    fn migration_never_overwrites_an_existing_invalid_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let previous = root.join("models/lama/hayai-inpaint-nano.onnx");
        let current = root.join(HAYAI_NANO_MODEL.path);
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::create_dir_all(current.parent().unwrap()).unwrap();
        fs::write(&previous, b"original-model").unwrap();
        fs::write(&current, b"bad").unwrap();
        assert_eq!(resolve_inpaint_model(&[root], 4), Some(previous.clone()));
        assert_eq!(fs::read(current).unwrap(), b"bad");
        assert_eq!(fs::read(previous).unwrap(), b"original-model");
    }

    #[test]
    fn installed_current_model_takes_precedence_across_roots() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let previous = first.path().join("models/lama/hayai-inpaint-nano.onnx");
        let current = second.path().join(HAYAI_NANO_MODEL.path);
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::create_dir_all(current.parent().unwrap()).unwrap();
        fs::write(&previous, b"old-model").unwrap();
        fs::write(&current, b"new-model").unwrap();
        assert_eq!(
            resolve_inpaint_model(
                &[first.path().to_path_buf(), second.path().to_path_buf()],
                4
            ),
            Some(current)
        );
        assert!(!first.path().join(HAYAI_NANO_MODEL.path).exists());
    }

    #[test]
    fn staged_reinstall_preserves_old_file_on_failure_and_replaces_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("model.txt");
        fs::write(&target, "old-model").unwrap();
        {
            let mut partial = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            partial.write_all(b"partial").unwrap();
            // An error before installation drops all staged files.
            let _staged = vec![(partial, target.clone())];
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "old-model");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let mut complete = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        complete.write_all(b"new-model").unwrap();
        install_staged(vec![(complete, target.clone())]).unwrap();
        assert_eq!(fs::read_to_string(target).unwrap(), "new-model");
    }

    #[test]
    #[ignore = "downloads PP-OCR models into a temporary test directory"]
    fn download_thai_suite_from_published_release() {
        fs::create_dir_all("target").unwrap();
        let temp = tempfile::tempdir_in("target").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        runtime
            .block_on(download_ppocr_models_at(
                tx,
                false,
                crate::infrastructure::settings::PpocrModelSuite::ThaiMobile,
                Some(temp.path()),
            ))
            .unwrap();
        let dir = temp.path().join("models/ppocr/mobile_thai");
        assert!(fs::metadata(dir.join("det.onnx")).unwrap().len() > 1_000_000);
        assert!(fs::metadata(dir.join("rec.onnx")).unwrap().len() > 1_000_000);
        let dict = fs::read_to_string(dir.join("dict.txt")).unwrap();
        assert!(dict.contains('ก'));
    }
}
