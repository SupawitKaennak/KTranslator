//! Keep credentials, configurable URLs and response payloads out of diagnostics.
use anyhow::{Context, Result};
use reqwest::{blocking::RequestBuilder, header::HeaderValue};

pub(super) fn sensitive_header(
    request: RequestBuilder,
    name: &'static str,
    value: &str,
) -> Result<RequestBuilder> {
    let mut value = HeaderValue::from_str(value).context("Invalid API authentication header")?;
    value.set_sensitive(true);
    Ok(request.header(name, value))
}

pub(super) fn bearer(request: RequestBuilder, key: &str) -> Result<RequestBuilder> {
    sensitive_header(request, "authorization", &format!("Bearer {}", key.trim()))
}

/// Retain only machine-readable error identifiers; provider messages can echo
/// credentials, prompts, OCR text, or a user-configured URL.
pub(super) fn error_fields(body: &str, key: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return String::new();
    };
    let Some(error) = value.get("error").and_then(|e| e.as_object()) else {
        return String::new();
    };
    let mut safe = serde_json::Map::new();
    for field in ["code", "type", "status"] {
        if let Some(value) = error.get(field) {
            if let Some(s) = value.as_str() {
                if !s.is_empty()
                    && s.len() <= 80
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    && (key.trim().is_empty() || !s.contains(key.trim()))
                {
                    safe.insert(field.to_owned(), value.clone());
                }
            } else if value.is_number() {
                safe.insert(field.to_owned(), value.clone());
            }
        }
    }
    if safe.is_empty() {
        String::new()
    } else {
        format!(" {}", serde_json::json!({"error": safe}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::translate::{
        azure::AzureOpenAiTranslator, claude::ClaudeTranslator, deepl::DeeplTranslator,
        groq::GroqTranslator, ollama::OllamaTranslator, openai::OpenAiTranslator,
    };
    use crate::core::provider_error::{ProviderError, ProviderErrorKind};
    use crate::core::{ports::Translator, types::LanguageTag};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn sensitive_headers_and_request_debug_hide_credentials() {
        let request = bearer(
            reqwest::blocking::Client::new().get("https://example.invalid"),
            "sample-secret",
        )
        .unwrap()
        .build()
        .unwrap();
        assert!(request.headers()["authorization"].is_sensitive());
        assert!(!format!("{request:?}").contains("sample-secret"));
        let request = sensitive_header(
            reqwest::blocking::Client::new().get("https://example.invalid"),
            "x-api-key",
            "sample-secret",
        )
        .unwrap()
        .build()
        .unwrap();
        assert!(request.headers()["x-api-key"].is_sensitive());
        assert!(!format!("{request:?}").contains("sample-secret"));
    }

    #[test]
    fn error_details_keep_quota_classification_but_drop_private_payload() {
        let body = r#"{"error":{"type":"insufficient_quota","message":"sample-secret private OCR","code":null}}"#;
        let detail = format!("HTTP 429{}", error_fields(body, "sample-secret"));
        assert!(!detail.contains("sample-secret"));
        assert!(!detail.contains("private OCR"));
        assert_eq!(ProviderError::from(detail).kind, ProviderErrorKind::Billing);
        assert!(error_fields(r#"{"error":{"code":"sample-secret"}}"#, "sample-secret").is_empty());
        assert!(error_fields("arbitrary secret response", "sample-secret").is_empty());
    }

    fn server(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let status = status.to_owned();
        let body = body.to_owned();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut received = Vec::new();
            let mut chunk = [0; 4096];
            let header_end = loop {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0, "connection closed before headers");
                received.extend_from_slice(&chunk[..count]);
                if let Some(pos) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let headers = String::from_utf8_lossy(&received[..header_end]).into_owned();
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            while received.len() < header_end + length {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0, "connection closed before body");
                received.extend_from_slice(&chunk[..count]);
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            headers
        });
        (url, worker)
    }

    #[test]
    fn providers_keep_credentials_and_ocr_out_of_http_errors() {
        let secret = "sample-secret-342";
        let source = "private-ocr-456";
        let body =
            format!(r#"{{"error":{{"type":"insufficient_quota","message":"{secret} {source}"}}}}"#);
        for provider in ["openai", "groq", "claude", "azure", "deepl", "ollama"] {
            let (url, handle) = server("429 Too Many Requests", &body);
            let translator: Box<dyn Translator> = match provider {
                "openai" => Box::new(
                    OpenAiTranslator::new(url, secret.into(), "model".into(), None).unwrap(),
                ),
                "groq" => {
                    Box::new(GroqTranslator::new(secret.into(), "model".into(), url, None).unwrap())
                }
                "claude" => Box::new(
                    ClaudeTranslator::new(secret.into(), "model".into(), url, None).unwrap(),
                ),
                "azure" => Box::new(
                    AzureOpenAiTranslator::new(
                        url,
                        secret.into(),
                        "deployment".into(),
                        "version".into(),
                        None,
                    )
                    .unwrap(),
                ),
                "deepl" => Box::new(DeeplTranslator::new(secret.into(), url).unwrap()),
                _ => Box::new(OllamaTranslator::new(url, "model".into(), None).unwrap()),
            };
            let err = translator
                .translate(source, None, &LanguageTag("th".into()), None)
                .unwrap_err();
            let detail = format!("{err:#}");
            assert!(!detail.contains(secret), "{provider}: {detail}");
            assert!(!detail.contains(source), "{provider}: {detail}");
            assert_eq!(
                ProviderError::from(detail).kind,
                ProviderErrorKind::Billing,
                "{provider}"
            );
            let headers = handle.join().unwrap().to_ascii_lowercase();
            if provider != "ollama" {
                assert!(headers.contains(secret), "{provider} did not send its key");
            }
        }
    }

    #[test]
    fn malformed_success_response_does_not_echo_private_content() {
        let secret = "sample-secret-342";
        let (url, handle) = server("200 OK", &format!(r#"{{"choices":"{secret}"}}"#));
        let translator = OpenAiTranslator::new(url, secret.into(), "model".into(), None).unwrap();
        let err = translator
            .translate("private-ocr", None, &LanguageTag("th".into()), None)
            .unwrap_err();
        assert!(!format!("{err:#}").contains(secret));
        handle.join().unwrap();
    }

    #[test]
    fn failed_connection_does_not_expose_configured_url_or_credentials() {
        let secret = "sample-private-token-345";
        let url = format!("http://127.0.0.1:0/?token={secret}");
        let error = OpenAiTranslator::list_models(&url, "another-test-key").unwrap_err();
        let detail = format!("{error:#}");
        assert!(!detail.contains(secret), "{detail}");
        assert!(!detail.contains("another-test-key"), "{detail}");
    }

    #[test]
    fn groq_correction_uses_configured_endpoint() {
        let (url, handle) = server(
            "200 OK",
            r#"{"choices":[{"message":{"content":"corrected"}}]}"#,
        );
        let translator =
            GroqTranslator::new("sample-secret".into(), "model".into(), url, None).unwrap();
        assert_eq!(
            translator.correct_text("original", None).unwrap(),
            "corrected"
        );
        assert!(
            handle
                .join()
                .unwrap()
                .starts_with("POST /chat/completions ")
        );
    }

    #[test]
    fn ocr_correction_and_model_lists_sanitize_provider_errors() {
        let secret = "sample-secret-342";
        let source = "private-ocr-456";
        let body =
            format!(r#"{{"error":{{"type":"insufficient_quota","message":"{secret} {source}"}}}}"#);
        for provider in ["openai", "groq", "claude", "azure", "ollama"] {
            let (url, handle) = server("429 Too Many Requests", &body);
            let translator: Box<dyn Translator> = match provider {
                "openai" => Box::new(
                    OpenAiTranslator::new(url, secret.into(), "model".into(), None).unwrap(),
                ),
                "groq" => {
                    Box::new(GroqTranslator::new(secret.into(), "model".into(), url, None).unwrap())
                }
                "claude" => Box::new(
                    ClaudeTranslator::new(secret.into(), "model".into(), url, None).unwrap(),
                ),
                "azure" => Box::new(
                    AzureOpenAiTranslator::new(
                        url,
                        secret.into(),
                        "deployment".into(),
                        "version".into(),
                        None,
                    )
                    .unwrap(),
                ),
                _ => Box::new(OllamaTranslator::new(url, "model".into(), None).unwrap()),
            };
            let detail = format!("{:#}", translator.correct_text(source, None).unwrap_err());
            assert!(
                !detail.contains(secret) && !detail.contains(source),
                "{provider}: {detail}"
            );
            assert_eq!(
                ProviderError::from(detail).kind,
                ProviderErrorKind::Billing,
                "{provider}"
            );
            handle.join().unwrap();
        }
        for provider in ["openai", "groq", "ollama"] {
            let (url, handle) = server("429 Too Many Requests", &body);
            let result = match provider {
                "openai" => OpenAiTranslator::list_models(&url, secret),
                "groq" => GroqTranslator::list_models(secret, &url),
                _ => OllamaTranslator::list_models(&url),
            };
            let detail = format!("{:#}", result.unwrap_err());
            assert!(
                !detail.contains(secret) && !detail.contains(source),
                "{provider}: {detail}"
            );
            handle.join().unwrap();
        }
    }

    #[test]
    fn providers_still_read_successful_translation_responses() {
        for (provider, body) in [
            (
                "openai",
                r#"{"choices":[{"message":{"role":"assistant","content":"translated"}}]}"#,
            ),
            (
                "groq",
                r#"{"choices":[{"message":{"content":"translated"}}]}"#,
            ),
            ("claude", r#"{"content":[{"text":"translated"}]}"#),
            (
                "azure",
                r#"{"choices":[{"message":{"role":"assistant","content":"translated"}}]}"#,
            ),
            ("deepl", r#"{"translations":[{"text":"translated"}]}"#),
            (
                "ollama",
                r#"{"message":{"role":"assistant","content":"translated"}}"#,
            ),
        ] {
            let (url, handle) = server("200 OK", body);
            let translator: Box<dyn Translator> = match provider {
                "openai" => Box::new(
                    OpenAiTranslator::new(url, "key".into(), "model".into(), None).unwrap(),
                ),
                "groq" => {
                    Box::new(GroqTranslator::new("key".into(), "model".into(), url, None).unwrap())
                }
                "claude" => Box::new(
                    ClaudeTranslator::new("key".into(), "model".into(), url, None).unwrap(),
                ),
                "azure" => Box::new(
                    AzureOpenAiTranslator::new(
                        url,
                        "key".into(),
                        "deployment".into(),
                        "version".into(),
                        None,
                    )
                    .unwrap(),
                ),
                "deepl" => Box::new(DeeplTranslator::new("key".into(), url).unwrap()),
                _ => Box::new(OllamaTranslator::new(url, "model".into(), None).unwrap()),
            };
            assert_eq!(
                translator
                    .translate("original", None, &LanguageTag("th".into()), None)
                    .unwrap(),
                "translated",
                "{provider}"
            );
            handle.join().unwrap();
        }
    }
}
