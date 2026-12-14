use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::core::{ports::Translator, types::LanguageTag};
use crate::infrastructure::settings::TranslationBehaviorSettings;

use super::{http_safety, llm_shared_utilities};

#[derive(Clone)]
pub struct GroqTranslator {
    client: Client,
    api_key: String,
    model: String,
    base_url: String,
    behavior: TranslationBehaviorSettings,
}

impl GroqTranslator {
    pub fn new(
        api_key: String,
        model: String,
        base_url: String,
        behavior: Option<TranslationBehaviorSettings>,
    ) -> Result<Self> {
        let client =
            llm_shared_utilities::build_client(llm_shared_utilities::DEFAULT_TIMEOUT_SECS)?;
        Ok(Self {
            client,
            api_key,
            model,
            base_url,
            behavior: behavior.unwrap_or_default(),
        })
    }

    pub fn list_models(api_key: &str, base_url: &str) -> Result<Vec<String>> {
        if api_key.trim().is_empty() {
            bail!("Groq API key is empty");
        }
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .context("build http client")?;

        let resp = http_safety::bearer(client.get(format!("{}/models", base_url)), api_key)?
            .send()
            .map_err(reqwest::Error::without_url)
            .context("send groq listModels request")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            bail!(
                "Groq listModels error: {status}{}",
                http_safety::error_fields(&body, api_key)
            );
        }

        let data: serde_json::Value = resp
            .json()
            .map_err(|_| anyhow::anyhow!("parse groq models response"))?;
        let mut out = Vec::new();
        if let Some(list) = data.get("data").and_then(|v| v.as_array()) {
            for item in list {
                if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                    out.push(id.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

impl Translator for GroqTranslator {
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
        if self.api_key.trim().is_empty() {
            return Err(anyhow::anyhow!(
                "Groq API key is empty (obtain it from console.groq.com)".to_string(),
            ));
        }

        let prompt = llm_shared_utilities::build_prompt(
            text,
            source,
            target,
            Some(&self.behavior),
            context_hint,
            glossary_guidance,
        );
        let temp = llm_shared_utilities::get_temperature(Some(&self.behavior), 0.2);
        let max_tokens = llm_shared_utilities::estimate_max_tokens(text);

        let req = GroqChatRequest {
            model: self.model.clone(),
            messages: vec![
                GroqMessage {
                    role: "system".to_string(),
                    content: prompt.system,
                },
                GroqMessage {
                    role: "user".to_string(),
                    content: prompt.user,
                },
            ],
            temperature: temp,
            max_tokens,
        };

        let resp = http_safety::bearer(
            self.client
                .post(format!("{}/chat/completions", self.base_url)),
            &self.api_key,
        )?
        .json(&req)
        .send()
        .map_err(|e| anyhow::anyhow!(format!("send groq request: {:?}", e.without_url())))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            return Err(anyhow::anyhow!(format!(
                "Groq error: {status}{}",
                http_safety::error_fields(&body, &self.api_key)
            )));
        }

        let data: GroqChatResponse = resp
            .json()
            .map_err(|_| anyhow::anyhow!("parse groq response"))?;
        let out = data
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();

        Ok(out.trim().to_string())
    }

    fn correct_text(&self, text: &str, _lang_hint: Option<&LanguageTag>) -> anyhow::Result<String> {
        if self.api_key.trim().is_empty() {
            return Err(anyhow::anyhow!("Groq API key is empty".to_string(),));
        }

        let system = "You are an OCR error correction engine. Fix typos and garbled text in the following input. Return ONLY the corrected text. Do NOT translate it. Preserve the original formatting.";
        let max_tokens = llm_shared_utilities::estimate_max_tokens(text);

        let req = GroqChatRequest {
            model: self.model.clone(),
            messages: vec![
                GroqMessage {
                    role: "system".to_string(),
                    content: system.to_string(),
                },
                GroqMessage {
                    role: "user".to_string(),
                    content: text.to_string(),
                },
            ],
            temperature: 0.1, // Low temperature for high deterministic accuracy
            max_tokens,
        };

        let resp = http_safety::bearer(
            self.client.post(format!(
                "{}/chat/completions",
                self.base_url.trim_end_matches('/')
            )),
            &self.api_key,
        )?
        .json(&req)
        .send()
        .map_err(|e| {
            anyhow::anyhow!(format!(
                "send groq correction request: {:?}",
                e.without_url()
            ))
        })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            return Err(anyhow::anyhow!(format!(
                "Groq error during OCR correction: {status}{}",
                http_safety::error_fields(&body, &self.api_key)
            )));
        }

        let data: GroqChatResponse = resp
            .json()
            .map_err(|_| anyhow::anyhow!("parse groq correction response"))?;
        let out = data
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();

        Ok(out.trim().to_string())
    }
}

#[derive(Serialize)]
struct GroqChatRequest {
    model: String,
    messages: Vec<GroqMessage>,
    temperature: f32,
    max_tokens: u32,
}

#[derive(Serialize, Deserialize)]
struct GroqMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct GroqChatResponse {
    choices: Vec<GroqChoice>,
}

#[derive(Deserialize)]
struct GroqChoice {
    message: GroqMessageResponse,
}

#[derive(Deserialize)]
struct GroqMessageResponse {
    content: String,
}
