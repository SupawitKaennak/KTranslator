use anyhow::{Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::core::{ports::Translator, types::LanguageTag};

use super::{http_safety, llm_shared_utilities};

#[derive(Clone)]
pub struct OpenAiTranslator {
    client: Client,
    base_url: String,
    api_key: String,
    model: String,
    behavior: Option<crate::infrastructure::settings::TranslationBehaviorSettings>,
}

impl OpenAiTranslator {
    pub fn new(
        base_url: String,
        api_key: String,
        model: String,
        behavior: Option<crate::infrastructure::settings::TranslationBehaviorSettings>,
    ) -> Result<Self> {
        let client =
            llm_shared_utilities::build_client(llm_shared_utilities::DEFAULT_TIMEOUT_SECS)?;
        let base_url = base_url.trim_end_matches('/').to_string();

        Ok(Self {
            client,
            base_url,
            api_key,
            model,
            behavior,
        })
    }

    pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()?;
        let endpoint = format!("{}/models", base_url.trim_end_matches('/'));
        let mut req = client.get(&endpoint);
        if !api_key.trim().is_empty() {
            req = http_safety::bearer(req, api_key)?;
        }
        let resp = req.send().map_err(reqwest::Error::without_url)?;
        if resp.status().is_success() {
            #[derive(serde::Deserialize)]
            struct ModelsResp {
                data: Vec<ModelItem>,
            }
            #[derive(serde::Deserialize)]
            struct ModelItem {
                id: String,
            }

            let parsed: ModelsResp = serde_json::from_str(&resp.text().unwrap_or_default())
                .map_err(|_| anyhow::anyhow!("Failed to parse OpenAI models response"))?;
            let mut m_list: Vec<String> = parsed.data.into_iter().map(|i| i.id).collect();
            m_list.sort();
            Ok(m_list)
        } else {
            bail!("Failed to list models: {}", resp.status());
        }
    }
}

impl Translator for OpenAiTranslator {
    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
    ) -> anyhow::Result<String> {
        self.translate_with_guidance(text, source, target, context_hint, "")
    }

    fn supports_glossary_guidance(&self) -> bool {
        true
    }

    fn translate_with_guidance(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        context_hint: Option<&str>,
        glossary_guidance: &str,
    ) -> anyhow::Result<String> {
        if self.base_url.is_empty() {
            return Err(anyhow::anyhow!(
                "Custom OpenAI Base URL is empty".to_string(),
            ));
        }

        let prompt = llm_shared_utilities::build_prompt(
            text,
            source,
            target,
            self.behavior.as_ref(),
            context_hint,
            glossary_guidance,
        );
        let temp = llm_shared_utilities::get_temperature(self.behavior.as_ref(), 0.3);
        let max_tokens = llm_shared_utilities::estimate_max_tokens(text);

        let req_body = OpenAiRequest {
            model: self.model.clone(),
            messages: vec![
                OpenAiMessage {
                    role: "system".to_string(),
                    content: prompt.system,
                },
                OpenAiMessage {
                    role: "user".to_string(),
                    content: prompt.user,
                },
            ],
            temperature: temp,
            max_tokens,
        };

        let endpoint = format!("{}/chat/completions", self.base_url);

        let mut req = self.client.post(&endpoint);
        if !self.api_key.trim().is_empty() {
            req = http_safety::bearer(req, &self.api_key)?;
        }

        let res = req.json(&req_body).send().map_err(|e| {
            anyhow::anyhow!(format!(
                "OpenAI compatible request failed: {:?}",
                e.without_url()
            ))
        })?;

        let status = res.status();
        let body_text = res.text().unwrap_or_default();

        if !status.is_success() {
            return Err(anyhow::anyhow!(format!(
                "OpenAI API error {}:{}",
                status,
                http_safety::error_fields(&body_text, &self.api_key)
            )));
        }

        let resp: OpenAiResponse = serde_json::from_str(&body_text).map_err(|e| {
            anyhow::anyhow!(format!(
                "Failed to parse OpenAI API response at line {}, column {}",
                e.line(),
                e.column()
            ))
        })?;

        let translated = resp
            .choices
            .first()
            .and_then(|c| c.message.as_ref())
            .map(|m| m.content.trim().to_string())
            .unwrap_or_default();

        Ok(translated)
    }

    fn correct_text(&self, text: &str, _lang_hint: Option<&LanguageTag>) -> anyhow::Result<String> {
        if self.base_url.is_empty() {
            return Err(anyhow::anyhow!(
                "Custom OpenAI Base URL is empty".to_string(),
            ));
        }

        let system = "You are an OCR error correction engine. Fix typos and garbled text in the following input. Return ONLY the corrected text. Do NOT translate it. Preserve the original formatting.";
        let max_tokens = llm_shared_utilities::estimate_max_tokens(text);

        let req_body = OpenAiRequest {
            model: self.model.clone(),
            messages: vec![
                OpenAiMessage {
                    role: "system".to_string(),
                    content: system.to_string(),
                },
                OpenAiMessage {
                    role: "user".to_string(),
                    content: text.to_string(),
                },
            ],
            temperature: 0.1, // Low temperature for high deterministic accuracy
            max_tokens,
        };

        let endpoint = format!("{}/chat/completions", self.base_url);

        let mut req = self.client.post(&endpoint);
        if !self.api_key.trim().is_empty() {
            req = http_safety::bearer(req, &self.api_key)?;
        }

        let res = req.json(&req_body).send().map_err(|e| {
            anyhow::anyhow!(format!(
                "OpenAI compatible request failed during OCR correction: {:?}",
                e.without_url()
            ))
        })?;

        let status = res.status();
        let body_text = res.text().unwrap_or_default();

        if !status.is_success() {
            return Err(anyhow::anyhow!(format!(
                "OpenAI API error during OCR correction {}:{}",
                status,
                http_safety::error_fields(&body_text, &self.api_key)
            )));
        }

        let resp: OpenAiResponse = serde_json::from_str(&body_text).map_err(|e| {
            anyhow::anyhow!(format!(
                "Failed to parse OpenAI API response at line {}, column {}",
                e.line(),
                e.column()
            ))
        })?;

        let corrected = resp
            .choices
            .first()
            .and_then(|c| c.message.as_ref())
            .map(|m| m.content.trim().to_string())
            .unwrap_or_default();

        Ok(corrected)
    }
}

#[derive(Debug, Serialize)]
struct OpenAiRequest {
    model: String,
    messages: Vec<OpenAiMessage>,
    temperature: f32,
    max_tokens: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct OpenAiMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiResponse {
    choices: Vec<OpenAiChoice>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiMessage>,
}
