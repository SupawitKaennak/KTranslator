use crate::infrastructure::settings::{Settings, TranslationProvider};
use eframe::egui;
use parking_lot::Mutex;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub fn render_tab_ai_provider(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    settings: &mut Settings,
    i18n: &crate::user_interface::i18n::I18n,
    ctrl: &crate::core::usecases::settings_controller::SettingsController,
) {
    ui.heading(i18n.tab_ai_provider);
    ui.add_space(8.0);

    super::section_header(ui, i18n.provider);
    ui.add_space(4.0);

    let providers = [
        (TranslationProvider::Gemini, "Gemini"),
        (TranslationProvider::Groq, "Groq"),
        (
            TranslationProvider::Ollama,
            &format!("Ollama ({})", i18n.offline),
        ),
        (
            TranslationProvider::CustomOpenAI,
            &format!("{} ({})", i18n.tr("Custom", "กำหนดเอง"), i18n.compatible),
        ),
        (
            TranslationProvider::Google,
            &format!("Google Translate ({})", i18n.auto_detect),
        ),
        (TranslationProvider::Claude, i18n.prov_claude),
        (TranslationProvider::DeepSeek, i18n.prov_deepseek),
        (TranslationProvider::DeepL, i18n.prov_deepl),
        (TranslationProvider::LmStudio, i18n.prov_lmstudio),
        (TranslationProvider::AzureOpenAI, i18n.prov_azure),
    ];
    for (prov, label) in providers {
        ui.radio_value(&mut settings.provider, prov, label);
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    sync_model_list(ctx, settings, ctrl);

    // Show config section for the selected provider
    match settings.provider {
        TranslationProvider::Gemini => {
            super::section_header(ui, &format!("Gemini {}", i18n.config_for));
            render_api_key_field(
                ui,
                i18n,
                &mut settings.gemini_api_key,
                &ctrl.gemini_models,
                &ctrl.gemini_fetching,
            );
            if !settings.gemini_api_key.trim().is_empty() {
                render_model_dropdown(
                    ui,
                    i18n,
                    "gemini_mdl",
                    &mut settings.gemini_model,
                    &ctrl.gemini_models,
                    &ctrl.gemini_fetching,
                );
            }
            ui.add_space(4.0);
            ui.hyperlink_to(i18n.get_api_key, "https://aistudio.google.com/app/apikey");
        }
        TranslationProvider::Groq => {
            super::section_header(ui, &format!("Groq {}", i18n.config_for));
            render_api_key_field(
                ui,
                i18n,
                &mut settings.groq_api_key,
                &ctrl.groq_models,
                &ctrl.groq_fetching,
            );
            if !settings.groq_api_key.trim().is_empty() {
                render_model_dropdown(
                    ui,
                    i18n,
                    "groq_mdl",
                    &mut settings.groq_model,
                    &ctrl.groq_models,
                    &ctrl.groq_fetching,
                );
            }
            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                i18n.tr("Advanced (Custom Endpoint)", "ขั้นสูง (กำหนด Endpoint เอง)"),
            )
            .id_salt("provider_custom_endpoint")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n.tr("Base URL:", "Base URL:"));
                    ui.text_edit_singleline(&mut settings.groq_base_url);
                });
            });
            ui.add_space(4.0);
            ui.hyperlink_to(i18n.get_api_key, "https://console.groq.com/keys");
        }
        TranslationProvider::Ollama => {
            super::section_header(ui, &format!("Ollama {}", i18n.config_for));
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.server_url));
                let resp = ui.text_edit_singleline(&mut settings.ollama_url);
                if resp.lost_focus() && resp.changed() {
                    ctrl.ollama_models.lock().clear();
                }
            });
            if !settings.ollama_url.trim().is_empty() {
                render_model_dropdown(
                    ui,
                    i18n,
                    "ollama_mdl",
                    &mut settings.ollama_model,
                    &ctrl.ollama_models,
                    &ctrl.ollama_fetching,
                );
            }
            ui.add_space(4.0);
            ui.hyperlink_to(i18n.browse_models, "https://ollama.com/library");
        }
        TranslationProvider::CustomOpenAI => {
            super::section_header(ui, i18n.prov_custom_endpoint);
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.base_url));
                let resp = ui.text_edit_singleline(&mut settings.custom_openai_url);
                if resp.lost_focus() && resp.changed() {
                    ctrl.custom_openai_models.lock().clear();
                }
            });
            ui.horizontal(|ui| {
                ui.label(i18n.api_key);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut settings.custom_openai_api_key).password(true),
                );
                if resp.lost_focus() && resp.changed() {
                    ctrl.custom_openai_models.lock().clear();
                }
            });
            ui.add_space(4.0);
            ui.label(format!("{}:", i18n.model_selection));
            ui.horizontal(|ui| {
                if ui
                    .radio_value(
                        &mut settings.custom_openai_use_list,
                        false,
                        i18n.manual_entry,
                    )
                    .changed()
                {
                    ctrl.custom_openai_models.lock().clear();
                }
                if ui
                    .radio_value(&mut settings.custom_openai_use_list, true, i18n.fetch_list)
                    .changed()
                {
                    ctrl.custom_openai_models.lock().clear();
                }
            });
            if settings.custom_openai_use_list {
                render_model_dropdown(
                    ui,
                    i18n,
                    "custom_mdl",
                    &mut settings.custom_openai_model,
                    &ctrl.custom_openai_models,
                    &ctrl.custom_openai_fetching,
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label(format!("{}:", i18n.model_name));
                    ui.text_edit_singleline(&mut settings.custom_openai_model);
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.prov_api_verification));
                ui.hyperlink_to("OpenRouter", "https://openrouter.ai/keys");
            });
        }
        TranslationProvider::Google => {
            super::section_header(ui, &format!("Google Translate {}", i18n.config_for));
            ui.label(i18n.tr(
                "Using public Google Translate API. No API Key required.",
                "ใช้ช่องทาง Google Translate สาธารณะโดยไม่ต้องใส่ API Key",
            ));
        }
        TranslationProvider::Claude => {
            super::section_header(ui, &format!("{} {}", i18n.prov_claude, i18n.config_for));
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.api_key));
                ui.add(egui::TextEdit::singleline(&mut settings.claude_api_key).password(true));
            });
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.model_name));
                ui.text_edit_singleline(&mut settings.claude_model);
            });
            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                i18n.tr("Advanced (Custom Endpoint)", "ขั้นสูง (กำหนด Endpoint เอง)"),
            )
            .id_salt("provider_custom_endpoint")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n.tr("Base URL:", "Base URL:"));
                    ui.text_edit_singleline(&mut settings.claude_base_url);
                });
            });
            ui.add_space(4.0);
            ui.hyperlink_to(
                i18n.get_api_key,
                "https://console.anthropic.com/settings/keys",
            );
        }
        TranslationProvider::DeepSeek => {
            super::section_header(ui, &format!("{} {}", i18n.prov_deepseek, i18n.config_for));
            render_api_key_field(
                ui,
                i18n,
                &mut settings.deepseek_api_key,
                &ctrl.deepseek_models,
                &ctrl.deepseek_fetching,
            );
            if !settings.deepseek_api_key.trim().is_empty() {
                render_model_dropdown(
                    ui,
                    i18n,
                    "deepseek_mdl",
                    &mut settings.deepseek_model,
                    &ctrl.deepseek_models,
                    &ctrl.deepseek_fetching,
                );
            }
            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                i18n.tr("Advanced (Custom Endpoint)", "ขั้นสูง (กำหนด Endpoint เอง)"),
            )
            .id_salt("provider_custom_endpoint")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n.tr("Base URL:", "Base URL:"));
                    ui.text_edit_singleline(&mut settings.deepseek_base_url);
                });
            });
            ui.add_space(4.0);
            ui.hyperlink_to(i18n.get_api_key, "https://platform.deepseek.com/api_keys");
        }
        TranslationProvider::DeepL => {
            super::section_header(ui, &format!("{} {}", i18n.prov_deepl, i18n.config_for));
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.api_key));
                ui.add(egui::TextEdit::singleline(&mut settings.deepl_api_key).password(true));
            });
            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                i18n.tr("Advanced (Custom Endpoint)", "ขั้นสูง (กำหนด Endpoint เอง)"),
            )
            .id_salt("provider_custom_endpoint")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(i18n.tr("Base URL:", "Base URL:"));
                    ui.text_edit_singleline(&mut settings.deepl_base_url);
                });
            });
            ui.add_space(4.0);
            ui.label(egui::RichText::new(i18n.tr("Note: DeepL does not support custom prompts or translation styles. It is a dedicated Neural Machine Translation service.", "DeepL ไม่รองรับคำสั่งหรือรูปแบบการแปลที่กำหนดเอง")).color(ui.visuals().warn_fg_color));
            ui.add_space(4.0);
            ui.hyperlink_to(i18n.get_api_key, "https://www.deepl.com/pro-api");
        }
        TranslationProvider::LmStudio => {
            super::section_header(ui, &format!("{} {}", i18n.prov_lmstudio, i18n.config_for));
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.server_url));
                let resp = ui.text_edit_singleline(&mut settings.lm_studio_url);
                if resp.lost_focus() && resp.changed() {
                    ctrl.lm_studio_models.lock().clear();
                }
            });
            if !settings.lm_studio_url.trim().is_empty() {
                render_model_dropdown(
                    ui,
                    i18n,
                    "lm_studio_mdl",
                    &mut settings.lm_studio_model,
                    &ctrl.lm_studio_models,
                    &ctrl.lm_studio_fetching,
                );
            }
        }
        TranslationProvider::AzureOpenAI => {
            super::section_header(ui, &format!("{} {}", i18n.prov_azure, i18n.config_for));
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.base_url));
                ui.text_edit_singleline(&mut settings.azure_openai_url);
            });
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.api_key));
                ui.add(
                    egui::TextEdit::singleline(&mut settings.azure_openai_api_key).password(true),
                );
            });
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.azure_deployment_name));
                ui.text_edit_singleline(&mut settings.azure_deployment_name);
            });
            ui.horizontal(|ui| {
                ui.label(format!("{}:", i18n.azure_api_version));
                ui.text_edit_singleline(&mut settings.azure_api_version);
            });
        }
    }
    // Do not send partially edited keys or endpoints while a text field has focus.
    if !ctx.wants_keyboard_input() {
        try_fetch_models(ctx, settings, ctrl);
    }
}

fn render_api_key_field(
    ui: &mut egui::Ui,
    i18n: &crate::user_interface::i18n::I18n,
    key: &mut String,
    models: &Arc<Mutex<Vec<String>>>,
    _fetching: &Arc<Mutex<bool>>,
) {
    ui.horizontal(|ui| {
        ui.label(format!("{}:", i18n.api_key));
        let resp = ui.add(egui::TextEdit::singleline(key).password(true));
        if resp.lost_focus() && resp.changed() {
            models.lock().clear();
        }
    });
}

fn render_model_dropdown(
    ui: &mut egui::Ui,
    i18n: &crate::user_interface::i18n::I18n,
    id: &str,
    selected: &mut String,
    models: &Arc<Mutex<Vec<String>>>,
    fetching: &Arc<Mutex<bool>>,
) {
    ui.horizontal(|ui| {
        ui.label(format!("{}:", i18n.model));
        let m = models.lock().clone();
        if m.is_empty() {
            ui.add(
                egui::TextEdit::singleline(selected)
                    .desired_width(180.0)
                    .hint_text(i18n.tr("Model ID", "รหัสโมเดล")),
            );
            ui.label(
                egui::RichText::new(if *fetching.lock() {
                    i18n.tr("(Fetching models...)", "(กำลังดึงรายการโมเดล...)")
                } else {
                    i18n.tr(
                        "(Finish editing the key or URL to fetch models)",
                        "(แก้ไขคีย์หรือ URL ให้เสร็จเพื่อดึงรายการโมเดล)",
                    )
                })
                .italics(),
            );
        } else if m.len() == 1 && (m[0].starts_with("(Error:") || m[0] == "(No models found)") {
            ui.add(
                egui::TextEdit::singleline(selected)
                    .desired_width(180.0)
                    .hint_text(i18n.tr("Model ID", "รหัสโมเดล")),
            );
            let message = if m[0] == "(No models found)" {
                i18n.tr("(No models found)", "(ไม่พบโมเดล)").to_owned()
            } else if i18n.is_thai {
                m[0].replacen("(Error:", "(ข้อผิดพลาด:", 1)
            } else {
                m[0].clone()
            };
            ui.label(egui::RichText::new(i18n.error(&message)).color(ui.visuals().warn_fg_color));
            if ui.button(i18n.tr("Retry", "ลองอีกครั้ง")).clicked() {
                models.lock().clear();
            }
        } else {
            egui::ComboBox::from_id_salt(id)
                .width(250.0)
                .selected_text(selected.as_str())
                .show_ui(ui, |ui| {
                    for name in m.iter() {
                        ui.selectable_value(selected, name.clone(), name);
                    }
                });
        }
        if *fetching.lock() {
            super::super::progress_spinner(ui, 18.0);
        }
    });
}

// Hash the request inputs without retaining credentials in egui's UI state.
fn model_request_key(settings: &Settings, provider: TranslationProvider) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (provider as u8).hash(&mut hasher);
    match provider {
        TranslationProvider::Gemini => settings.gemini_api_key.hash(&mut hasher),
        TranslationProvider::Groq => {
            settings.groq_api_key.hash(&mut hasher);
            settings.groq_base_url.hash(&mut hasher);
        }
        TranslationProvider::Ollama => settings.ollama_url.hash(&mut hasher),
        TranslationProvider::CustomOpenAI => {
            settings.custom_openai_api_key.hash(&mut hasher);
            settings.custom_openai_url.hash(&mut hasher);
            settings.custom_openai_use_list.hash(&mut hasher);
        }
        TranslationProvider::DeepSeek => {
            settings.deepseek_api_key.hash(&mut hasher);
            settings.deepseek_base_url.hash(&mut hasher);
        }
        TranslationProvider::LmStudio => settings.lm_studio_url.hash(&mut hasher),
        _ => {}
    }
    hasher.finish()
}

fn model_list_for<'a>(
    ctrl: &'a crate::core::usecases::settings_controller::SettingsController,
    provider: TranslationProvider,
) -> Option<(&'a Arc<Mutex<Vec<String>>>, &'a Arc<Mutex<bool>>)> {
    match provider {
        TranslationProvider::Gemini => Some((&ctrl.gemini_models, &ctrl.gemini_fetching)),
        TranslationProvider::Groq => Some((&ctrl.groq_models, &ctrl.groq_fetching)),
        TranslationProvider::Ollama => Some((&ctrl.ollama_models, &ctrl.ollama_fetching)),
        TranslationProvider::CustomOpenAI => {
            Some((&ctrl.custom_openai_models, &ctrl.custom_openai_fetching))
        }
        TranslationProvider::DeepSeek => Some((&ctrl.deepseek_models, &ctrl.deepseek_fetching)),
        TranslationProvider::LmStudio => Some((&ctrl.lm_studio_models, &ctrl.lm_studio_fetching)),
        _ => None,
    }
}

fn sync_model_list(
    ctx: &egui::Context,
    settings: &Settings,
    ctrl: &crate::core::usecases::settings_controller::SettingsController,
) {
    let provider = settings.provider;
    let Some((models, _)) = model_list_for(ctrl, provider) else {
        return;
    };
    let id = egui::Id::new(("model_request_config", provider as u8));
    let key = model_request_key(settings, provider);
    ctrl.model_request_keys.lock().insert(provider as u8, key);
    let previous = ctx.data_mut(|data| {
        let old = data.get_temp::<u64>(id);
        data.insert_temp(id, key);
        old
    });
    if previous.is_some_and(|old| old != key) {
        models.lock().clear();
    }
}

fn try_fetch_models(
    ctx: &egui::Context,
    settings: &Settings,
    ctrl: &crate::core::usecases::settings_controller::SettingsController,
) {
    let provider = settings.provider;
    let ready = match provider {
        TranslationProvider::Gemini => !settings.gemini_api_key.trim().is_empty(),
        TranslationProvider::Groq => !settings.groq_api_key.trim().is_empty(),
        TranslationProvider::Ollama => !settings.ollama_url.trim().is_empty(),
        TranslationProvider::CustomOpenAI => {
            settings.custom_openai_use_list && !settings.custom_openai_url.trim().is_empty()
        }
        TranslationProvider::DeepSeek => !settings.deepseek_api_key.trim().is_empty(),
        TranslationProvider::LmStudio => !settings.lm_studio_url.trim().is_empty(),
        _ => false,
    };
    let Some((models, fetching)) = model_list_for(ctrl, provider) else {
        return;
    };
    let Some(draft) = ctrl.settings_edit.clone() else {
        return;
    };
    if !ready || !models.lock().is_empty() {
        return;
    }
    {
        let mut busy = fetching.lock();
        if *busy {
            return;
        }
        *busy = true;
    }
    let config = settings.clone();
    let key = model_request_key(&config, provider);
    let models = models.clone();
    let fetching = fetching.clone();
    let request_keys = ctrl.model_request_keys.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result: anyhow::Result<Vec<String>> = match provider {
            TranslationProvider::Gemini => {
                crate::adapters::translate::gemini::GeminiTranslator::list_models(
                    &config.gemini_api_key,
                )
                .map(|list| list.into_iter().map(|item| item.id).collect())
            }
            TranslationProvider::Groq => {
                crate::adapters::translate::groq::GroqTranslator::list_models(
                    &config.groq_api_key,
                    &config.groq_base_url,
                )
            }
            TranslationProvider::Ollama => {
                crate::adapters::translate::ollama::OllamaTranslator::list_models(
                    &config.ollama_url,
                )
            }
            TranslationProvider::CustomOpenAI => {
                crate::adapters::translate::openai::OpenAiTranslator::list_models(
                    &config.custom_openai_url,
                    &config.custom_openai_api_key,
                )
            }
            TranslationProvider::DeepSeek => {
                crate::adapters::translate::openai::OpenAiTranslator::list_models(
                    &config.deepseek_base_url,
                    &config.deepseek_api_key,
                )
            }
            TranslationProvider::LmStudio => {
                crate::adapters::translate::openai::OpenAiTranslator::list_models(
                    &config.lm_studio_url,
                    "",
                )
            }
            _ => unreachable!(),
        };
        // Keep the draft locked through publication so stale responses cannot
        // overwrite a list for a key or endpoint edited during the request.
        publish_model_list(&draft, &request_keys, &models, provider, key, result);
        *fetching.lock() = false;
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    });
}

fn publish_model_list(
    draft: &Mutex<Settings>,
    request_keys: &Mutex<std::collections::HashMap<u8, u64>>,
    models: &Mutex<Vec<String>>,
    provider: TranslationProvider,
    key: u64,
    result: anyhow::Result<Vec<String>>,
) {
    let current = draft.lock();
    let keys = request_keys.lock();
    if model_request_key(&current, provider) == key && keys.get(&(provider as u8)) == Some(&key) {
        *models.lock() = match result {
            Ok(list) if list.is_empty() => vec!["(No models found)".into()],
            Ok(list) => list,
            Err(error) => vec![format!(
                "(Error: {})",
                error.to_string().lines().next().unwrap_or("Failed")
            )],
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_list_rejects_stale_credentials_and_old_edit_sessions() {
        let provider = TranslationProvider::DeepSeek;
        let old = Settings {
            provider,
            deepseek_api_key: "old".into(),
            ..Default::default()
        };
        let mut new = old.clone();
        new.deepseek_base_url.push_str("/v1");
        let old_key = model_request_key(&old, provider);
        let new_key = model_request_key(&new, provider);
        assert_ne!(old_key, new_key);
        let keys = Mutex::new(std::collections::HashMap::from([(provider as u8, new_key)]));
        let models = Mutex::new(Vec::new());
        publish_model_list(
            &Mutex::new(old),
            &keys,
            &models,
            provider,
            old_key,
            Ok(vec!["stale".into()]),
        );
        assert!(models.lock().is_empty());
        publish_model_list(
            &Mutex::new(new),
            &keys,
            &models,
            provider,
            new_key,
            Ok(vec!["current".into()]),
        );
        assert_eq!(&*models.lock(), &["current"]);
    }
}
