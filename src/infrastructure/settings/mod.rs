pub use crate::core::settings::*;

use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::{fs, path::PathBuf};

fn settings_path() -> Result<PathBuf> {
    let proj = ProjectDirs::from("com", "ktranslator", "ktranslator")
        .context("ProjectDirs not available")?;
    Ok(proj.config_dir().join("settings.json"))
}

pub struct SettingsRecovery {
    pub original_backup: PathBuf,
    pub used_previous_backup: bool,
}

pub struct LoadedSettings {
    pub settings: Settings,
    pub recovery: Option<SettingsRecovery>,
}

fn previous_settings_path(path: &std::path::Path) -> PathBuf {
    path.with_file_name("settings.backup.json")
}

fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .context("Settings path has no parent directory")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("create temporary settings file in {}", parent.display()))?;
    std::io::Write::write_all(&mut temp, bytes).context("write temporary settings file")?;
    temp.as_file()
        .sync_all()
        .context("flush temporary settings file")?;
    temp.persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("replace settings at {}", path.display()))?;
    Ok(())
}

fn load_settings_from_path(path: &std::path::Path) -> Result<LoadedSettings> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedSettings {
                settings: Settings::default(),
                recovery: None,
            });
        }
        Err(error) => {
            return Err(error).with_context(|| format!("read settings at {}", path.display()));
        }
    };
    if let Ok(settings) = serde_json::from_slice(&bytes) {
        return Ok(LoadedSettings {
            settings,
            recovery: None,
        });
    }

    // Preserve the exact damaged file before replacing it. If backup fails,
    // stop startup rather than risk overwriting the only copy.
    let parent = path
        .parent()
        .context("Settings path has no parent directory")?;
    let mut original = tempfile::Builder::new()
        .prefix("settings-corrupt-")
        .suffix(".json")
        .tempfile_in(parent)
        .context("Cannot preserve damaged settings")?;
    std::io::Write::write_all(&mut original, &bytes).context("Cannot copy damaged settings")?;
    original
        .as_file()
        .sync_all()
        .context("Cannot flush damaged settings backup")?;
    let (_, original_backup) = original
        .keep()
        .context("Cannot preserve damaged settings backup")?;

    let backup_path = previous_settings_path(path);
    let backup = match fs::read(&backup_path) {
        Ok(bytes) => serde_json::from_slice::<Settings>(&bytes).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error)
                .with_context(|| format!("read settings backup at {}", backup_path.display()));
        }
    };
    let used_previous_backup = backup.is_some();
    let settings = backup.unwrap_or_default();
    let recovered = serde_json::to_vec_pretty(&settings).context("serialize recovered settings")?;
    atomic_write(path, &recovered)
        .context("Cannot restore settings after preserving the damaged file")?;
    Ok(LoadedSettings {
        settings,
        recovery: Some(SettingsRecovery {
            original_backup,
            used_previous_backup,
        }),
    })
}

pub fn load_settings() -> Result<LoadedSettings> {
    let mut loaded = load_settings_from_path(&settings_path()?)?;
    loaded.settings.ppocr_model = loaded.settings.ppocr_model.canonical();
    load_or_migrate_secrets(&mut loaded.settings);
    Ok(loaded)
}

fn save_settings_to_path(path: &std::path::Path, settings: &Settings) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(settings).context("serialize settings")?;
    match fs::read(path) {
        Ok(old) => {
            // Validate before replacing the file. Keep unknown fields in the backup
            // for users who switch versions, but remove legacy plaintext secrets.
            let _: Settings = serde_json::from_slice(&old)
                .context("Existing settings are invalid; refusing to overwrite them")?;
            let mut previous: serde_json::Value = serde_json::from_slice(&old)?;
            if let Some(object) = previous.as_object_mut() {
                for key in [
                    "gemini_api_key",
                    "groq_api_key",
                    "custom_openai_api_key",
                    "claude_api_key",
                    "deepseek_api_key",
                    "deepl_api_key",
                    "azure_openai_api_key",
                ] {
                    object.remove(key);
                }
            }
            let backup =
                serde_json::to_vec_pretty(&previous).context("serialize settings backup")?;
            atomic_write(&previous_settings_path(path), &backup)
                .context("Cannot save previous settings backup")?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error)
                .with_context(|| format!("read existing settings at {}", path.display()));
        }
    }
    atomic_write(path, &bytes)
}

pub fn save_settings(settings: &Settings) -> Result<()> {
    let path = settings_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create config dir {}", parent.display()))?;
    }

    let secrets_result = save_secrets(settings);

    save_settings_to_path(&path, settings)?;
    secrets_result?;
    Ok(())
}

fn get_keyring_entry(key_name: &str) -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new("ktranslator", key_name)
}

fn load_or_migrate_secrets(settings: &mut Settings) {
    let keys = [
        ("gemini_api_key", &mut settings.gemini_api_key),
        ("groq_api_key", &mut settings.groq_api_key),
        ("custom_openai_api_key", &mut settings.custom_openai_api_key),
        ("claude_api_key", &mut settings.claude_api_key),
        ("deepseek_api_key", &mut settings.deepseek_api_key),
        ("deepl_api_key", &mut settings.deepl_api_key),
        ("azure_openai_api_key", &mut settings.azure_openai_api_key),
    ];

    for (name, setting_val) in keys {
        if let Ok(entry) = get_keyring_entry(name) {
            match entry.get_password() {
                Ok(pwd) => {
                    *setting_val = pwd;
                }
                Err(keyring::Error::NoEntry) => {
                    if !setting_val.is_empty() {
                        let _ = entry.set_password(setting_val.as_str());
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to read {} from keyring: {}", name, e);
                }
            }
        }
    }
}

fn save_secrets(settings: &Settings) -> Result<()> {
    let keys = [
        ("gemini_api_key", &settings.gemini_api_key),
        ("groq_api_key", &settings.groq_api_key),
        ("custom_openai_api_key", &settings.custom_openai_api_key),
        ("claude_api_key", &settings.claude_api_key),
        ("deepseek_api_key", &settings.deepseek_api_key),
        ("deepl_api_key", &settings.deepl_api_key),
        ("azure_openai_api_key", &settings.azure_openai_api_key),
    ];

    let mut failures = Vec::new();
    for (name, setting_val) in keys {
        let result = get_keyring_entry(name).and_then(|entry| {
            if setting_val.is_empty() {
                match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(error) => Err(error),
                }
            } else {
                entry.set_password(setting_val.as_str())
            }
        });
        if let Err(error) = result {
            failures.push(format!("{name}: {error}"));
        }
    }
    if !failures.is_empty() {
        anyhow::bail!(
            "Could not update credentials in the system keyring: {}",
            failures.join("; ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn saving_keeps_a_previous_settings_backup_without_legacy_api_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            br#"{"overlay_font_size": 19.0, "gemini_api_key": "old-secret", "future_setting": 42}"#,
        )
        .unwrap();
        let settings = Settings {
            overlay_font_size: 25.0,
            ..Default::default()
        };
        save_settings_to_path(&path, &settings).unwrap();
        let backup = fs::read(previous_settings_path(&path)).unwrap();
        assert!(!String::from_utf8_lossy(&backup).contains("old-secret"));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&backup).unwrap()["future_setting"],
            42
        );
        assert_eq!(
            serde_json::from_slice::<Settings>(&backup)
                .unwrap()
                .overlay_font_size,
            19.0
        );
        assert_eq!(
            serde_json::from_slice::<Settings>(&fs::read(path).unwrap())
                .unwrap()
                .overlay_font_size,
            25.0
        );
    }

    #[test]
    fn corrupted_settings_are_preserved_and_restored_from_previous_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let damaged = b"{broken settings";
        fs::write(&path, damaged).unwrap();
        let backup = Settings {
            overlay_font_size: 31.0,
            ..Default::default()
        };
        fs::write(
            previous_settings_path(&path),
            serde_json::to_vec(&backup).unwrap(),
        )
        .unwrap();
        let loaded = load_settings_from_path(&path).unwrap();
        let recovery = loaded.recovery.unwrap();
        assert!(recovery.used_previous_backup);
        assert_eq!(fs::read(recovery.original_backup).unwrap(), damaged);
        assert_eq!(loaded.settings.overlay_font_size, 31.0);
        assert_eq!(
            serde_json::from_slice::<Settings>(&fs::read(path).unwrap())
                .unwrap()
                .overlay_font_size,
            31.0
        );
    }

    #[test]
    fn corrupted_settings_without_valid_backup_are_preserved_before_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let backup_path = previous_settings_path(&path);
        fs::write(&path, b"broken primary").unwrap();
        fs::write(&backup_path, b"broken previous backup").unwrap();
        let loaded = load_settings_from_path(&path).unwrap();
        let recovery = loaded.recovery.unwrap();
        assert!(!recovery.used_previous_backup);
        assert_eq!(
            fs::read(recovery.original_backup).unwrap(),
            b"broken primary"
        );
        assert_eq!(fs::read(backup_path).unwrap(), b"broken previous backup");
        assert_eq!(loaded.settings, Settings::default());
        assert!(serde_json::from_slice::<Settings>(&fs::read(path).unwrap()).is_ok());
    }

    #[test]
    fn saving_never_overwrites_invalid_existing_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"broken settings").unwrap();
        assert!(save_settings_to_path(&path, &Settings::default()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"broken settings");
    }

    #[test]
    fn source_position_setting_defaults_on_for_existing_configs_and_can_be_saved_off() {
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.overlay_keep_source_position);
        assert!(old.history_recording_enabled);
        let changed = Settings {
            overlay_keep_source_position: false,
            ..old
        };
        let saved = serde_json::to_string(&changed).unwrap();
        let reloaded: Settings = serde_json::from_str(&saved).unwrap();
        assert!(!reloaded.overlay_keep_source_position);
    }

    #[test]
    fn translator_changes_include_every_provider_input() {
        let base = Settings::default();
        let edits: &[fn(&mut Settings)] = &[
            |s| s.provider = TranslationProvider::Google,
            |s| s.trans_behavior.creativity = 0.7,
            |s| s.gemini_api_key.push('x'),
            |s| s.gemini_model.push('x'),
            |s| s.groq_api_key.push('x'),
            |s| s.groq_model.push('x'),
            |s| s.groq_base_url.push('x'),
            |s| s.ollama_url.push('x'),
            |s| s.ollama_model.push('x'),
            |s| s.custom_openai_url.push('x'),
            |s| s.custom_openai_api_key.push('x'),
            |s| s.custom_openai_model.push('x'),
            |s| s.claude_api_key.push('x'),
            |s| s.claude_model.push('x'),
            |s| s.claude_base_url.push('x'),
            |s| s.deepseek_api_key.push('x'),
            |s| s.deepseek_model.push('x'),
            |s| s.deepseek_base_url.push('x'),
            |s| s.deepl_api_key.push('x'),
            |s| s.deepl_base_url.push('x'),
            |s| s.lm_studio_url.push('x'),
            |s| s.lm_studio_model.push('x'),
            |s| s.azure_openai_url.push('x'),
            |s| s.azure_openai_api_key.push('x'),
            |s| s.azure_deployment_name.push('x'),
            |s| s.azure_api_version.push('x'),
        ];
        assert!(!base.translator_config_changed(&base));
        for (index, edit) in edits.iter().enumerate() {
            let mut changed = base.clone();
            edit(&mut changed);
            assert!(
                changed.translator_config_changed(&base),
                "translator setting {index} was ignored"
            );
        }
        let mut display_only = base.clone();
        display_only.overlay_font_size += 1.0;
        assert!(!display_only.translator_config_changed(&base));
    }

    #[test]
    fn settings_from_each_tab_survive_serialization() {
        let mut settings = Settings {
            capture_method: CaptureMethod::Dxgi,
            provider: TranslationProvider::Claude,
            claude_model: "example-model".into(),
            ocr_mode: OcrMode::Manga,
            text_detector: TextDetectorMode::YoloBubble,
            overlay_follow_text_geometry: true,
            show_yolo_debug_borders: true,
            overlay_text_outline_enabled: true,
            overlay_text_outline_color: [16, 32, 64, 255],
            overlay_text_outline_width: 2.5,
            ..Default::default()
        };
        settings.perf.worker_threads = 3;
        settings.realtime.subtitle_persistence_ms = 1000;
        settings.trans_behavior.contextual_translation = true;
        settings.img_proc.resize_scale = 2.0;
        settings.txt_proc.jp_kana_normalization = true;
        settings.regex_rules.push(RegexRule {
            enabled: true,
            pattern: "foo".into(),
            replacement: "bar".into(),
            rule_type: RegexRuleType::PreTranslation,
        });
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
    }

    #[test]
    fn legacy_inpaint_settings_preserve_other_values() {
        for old in ["BigLama", "LamaManga", "HayaiNano"] {
            let json = format!(
                r#"{{"inpaint_mode":"Adaptive","inpaint_model":"{old}","inpaint_mask_mode":"ComicTextMask","overlay_font_size":22.0}}"#
            );
            let settings: Settings = serde_json::from_str(&json).unwrap();
            assert_eq!(settings.inpaint_mode, InpaintMode::Adaptive);
            assert_eq!(settings.overlay_font_size, 22.0);
            let saved = serde_json::to_value(&settings).unwrap();
            assert!(saved.get("inpaint_model").is_none());
            assert!(saved.get("inpaint_mask_mode").is_none());
        }
    }

    #[test]
    fn legacy_manga_merge_defaults_to_previous_behavior() {
        for old_value in [false, true] {
            let json = format!(r#"{{"ocr_mode":"Manga","smart_merge":{old_value}}}"#);
            let mut settings: Settings = serde_json::from_str(&json).unwrap();
            assert!(settings.smart_merge_enabled());
            settings.ocr_mode = OcrMode::Game;
            assert_eq!(settings.smart_merge_enabled(), old_value);
            settings.ocr_mode = OcrMode::Document;
            assert_eq!(settings.smart_merge_enabled(), old_value);
        }
    }

    #[test]
    fn manga_and_other_modes_keep_separate_persisted_merge_choices() {
        let mut settings = Settings {
            ocr_mode: OcrMode::Manga,
            smart_merge: true,
            ..Default::default()
        };
        *settings.smart_merge_setting_mut() = false;
        let mut loaded: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(!loaded.smart_merge_enabled());
        loaded.ocr_mode = OcrMode::Game;
        assert!(loaded.smart_merge_enabled());
        loaded.ocr_mode = OcrMode::Document;
        assert!(loaded.smart_merge_enabled());
    }

    #[test]
    fn reset_restores_defaults_and_keeps_all_api_keys() {
        let settings = Settings {
            provider: TranslationProvider::Google,
            gemini_api_key: "gemini".into(),
            groq_api_key: "groq".into(),
            custom_openai_api_key: "custom".into(),
            claude_api_key: "claude".into(),
            deepseek_api_key: "deepseek".into(),
            deepl_api_key: "deepl".into(),
            azure_openai_api_key: "azure".into(),
            ..Settings::default()
        };
        let reset = settings.reset_preserving_secrets();
        assert_eq!(reset.provider, Settings::default().provider);
        assert_eq!(reset.gemini_api_key, settings.gemini_api_key);
        assert_eq!(reset.groq_api_key, settings.groq_api_key);
        assert_eq!(reset.custom_openai_api_key, settings.custom_openai_api_key);
        assert_eq!(reset.claude_api_key, settings.claude_api_key);
        assert_eq!(reset.deepseek_api_key, settings.deepseek_api_key);
        assert_eq!(reset.deepl_api_key, settings.deepl_api_key);
        assert_eq!(reset.azure_openai_api_key, settings.azure_openai_api_key);
    }
}
