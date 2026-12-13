use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::core::{ports::Translator, types::LanguageTag};

use super::{http_safety, llm_shared_utilities};

#[derive(Clone)]
pub struct OllamaTranslator {
    client: Client,
    url: String, // e.g. "http://localhost:11434"
    model: String,
    behavior: Option<crate::infrastructure::settings::TranslationBehaviorSettings>,
}

impl OllamaTranslator {
    pub fn new(
        url: String,
        model: String,
        behavior: Option<crate::infrastructure::settings::TranslationBehaviorSettings>,
    ) -> Result<Self> {
        // Ollama uses a longer timeout (60s) since local models can be slow on first load
        let client = llm_shared_utilities::build_client(60)?;
        Ok(Self {
            client,
            url: url.trim_end_matches('/').to_string(),
            model,
            behavior,
        })
    }

    pub fn list_models(url: &str) -> Result<Vec<String>> {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .context("build http client")?;

        let endpoint = format!("{}/api/tags", url.trim_end_matches('/'));
        let resp = client
            .get(&endpoint)
            .send()
            .map_err(reqwest::Error::without_url)
            .context("send ollama listModels request")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            bail!(
                "Ollama listModels error: {status}{}",
                http_safety::error_fields(&body, "")
            );
        }

        let data: serde_json::Value = resp
            .json()
            .map_err(|_| anyhow::anyhow!("parse ollama models response"))?;
        let mut out = Vec::new();
        if let Some(list) = data.get("models").and_then(|v| v.as_array()) {
            for item in list {
                if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                    out.push(name.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

impl Translator for OllamaTranslator {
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
        let prompt = llm_shared_utilities::build_prompt(
            text,
            source,
            target,
            self.behavior.as_ref(),
            context_hint,
            glossary_guidance,
        );
        let temp = llm_shared_utilities::get_temperature(self.behavior.as_ref(), 0.1);

        self.call_ollama(&prompt.system, &prompt.user, temp)
    }

    fn correct_text(&self, text: &str, _lang_hint: Option<&LanguageTag>) -> anyhow::Result<String> {
        let system = "You are an OCR error correction engine. Fix typos and garbled text in the following input. Return ONLY the corrected text. Do NOT translate it. Preserve the original formatting.";
        self.call_ollama(system, text, 0.1)
    }
}

impl OllamaTranslator {
    fn call_ollama(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        temp: f32,
    ) -> anyhow::Result<String> {
        let req = OllamaChatRequest {
            model: self.model.clone(),
            messages: vec![
                OllamaMessage {
                    role: "system".to_string(),
                    content: system_prompt.to_string(),
                },
                OllamaMessage {
                    role: "user".to_string(),
                    content: user_prompt.to_string(),
                },
            ],
            stream: false,
            options: Some(OllamaOptions {
                temperature: temp,
                num_predict: -1,
                repeat_penalty: 1.2,   // Penalty for repeating the same words
                presence_penalty: 0.6, // Penalty for repeating topics/lines
            }),
        };

        let endpoint = format!("{}/api/chat", self.url);
        let resp = self
            .client
            .post(&endpoint)
            .json(&req)
            .send()
            .map_err(reqwest::Error::without_url)
            .context("Failed to send request to Ollama API")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().unwrap_or_default();
            return Err(anyhow::anyhow!(format!(
                "Ollama error: {status} (Make sure Ollama is running and the selected model is pulled){}",
                http_safety::error_fields(&body, "")
            )));
        }

        let data: OllamaChatResponse = resp
            .json()
            .map_err(|_| anyhow::anyhow!("Failed to parse Ollama JSON response"))?;
        Ok(data.message.content.trim().to_string())
    }
}

#[derive(Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OllamaOptions>,
}

#[derive(Serialize, Deserialize)]
struct OllamaMessage {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct OllamaOptions {
    temperature: f32,
    num_predict: i32,
    repeat_penalty: f32,
    presence_penalty: f32,
}

#[derive(Deserialize)]
struct OllamaChatResponse {
    message: OllamaMessage,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ollama_error_handling_stack_trace() {
        // Deliberately point to a non-existent port to force a network error
        let translator = OllamaTranslator::new(
            "http://localhost:59999".to_string(),
            "llama3".to_string(),
            None,
        )
        .unwrap();

        let result = translator.translate("Hello", None, &LanguageTag("th".to_string()), None);

        match result {
            Ok(_) => panic!("Expected an error, but got Ok"),
            Err(e) => {
                // This simulates what `coordinator.rs` does when printing the error:
                let formatted_error = format!("{e:#}");
                println!("--- ERROR STACK TRACE ---");
                println!("{}", formatted_error);
                println!("-------------------------");

                // Assert that the error chain is preserved
                assert!(formatted_error.contains("Failed to send request to Ollama API"));
                assert!(formatted_error.contains("tcp connect error"));
            }
        }
    }
}
