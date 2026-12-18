use crate::core::ports::Translator;
use crate::core::types::LanguageTag;
use anyhow::Result;
use parking_lot::{Condvar, Mutex};
use reqwest::blocking::Client;
use serde_json::Value;

use super::llm_shared_utilities;

pub struct GoogleTranslator {
    client: Client,
    limiter: RequestLimiter,
    retry_delay_ms: u64,
}

const MAX_GOOGLE_REQUESTS: usize = 3;

#[derive(Default)]
struct RequestLimiter {
    active: Mutex<usize>,
    available: Condvar,
}

struct RequestPermit<'a>(&'a RequestLimiter);

impl RequestLimiter {
    fn acquire(&self) -> RequestPermit<'_> {
        let mut active = self.active.lock();
        while *active >= MAX_GOOGLE_REQUESTS {
            self.available.wait(&mut active);
        }
        *active += 1;
        RequestPermit(self)
    }
}

impl Drop for RequestPermit<'_> {
    fn drop(&mut self) {
        let mut active = self.0.active.lock();
        *active -= 1;
        self.0.available.notify_one();
    }
}

impl GoogleTranslator {
    pub fn new(retry_delay_ms: u64) -> Result<Self> {
        let client = llm_shared_utilities::build_client(15)?;
        Ok(Self {
            client,
            limiter: RequestLimiter::default(),
            retry_delay_ms,
        })
    }
}

/// Extract the translated text from Google Translate's JSON response.
///
/// The `dict-chrome-ex` client on `/translate_a/t` returns **different** JSON shapes
/// depending on whether source language is `auto` or explicit:
///
/// **Format A** – JSON object with `sentences` array (most common, returned for ANY `sl`):
/// ```json
/// {"sentences": [{"trans": "สวัสดี", "orig": "こんにちは"}], "src": "ja"}
/// ```
///
/// **Format B** – Nested array (sometimes returned for `sl=auto` on short text):
/// ```json
/// [["สวัสดี", "こんにちは", ...], ..., "ja"]
/// ```
///
/// Previously only Format B was handled, so selecting an explicit source language
/// (which always produces Format A) caused "Empty translation returned" every time.
fn extract_translation(v: &Value) -> Option<String> {
    // ── Format A: JSON object with a "sentences" key ──────────────────────────
    if let Some(sentences) = v.get("sentences").and_then(|s| s.as_array()) {
        let parts: Vec<&str> = sentences
            .iter()
            .filter_map(|s| s.get("trans").and_then(|t| t.as_str()))
            .collect();
        if !parts.is_empty() {
            return Some(parts.join(""));
        }
    }

    // ── Format B: outer array (gtx / legacy dict-chrome-ex on sl=auto) ────────
    if let Some(outer) = v.as_array() {
        if let Some(first) = outer.first() {
            // Deep form: [[["trans_seg", "orig_seg", ...], ...], ..., "src_lang"]
            if let Some(inner_arr) = first.as_array() {
                // Try collecting all translation segments (each is ["trans", "orig", ...])
                let parts: Vec<&str> = inner_arr
                    .iter()
                    .filter_map(|seg| {
                        seg.as_array()
                            .and_then(|a| a.first())
                            .and_then(|t| t.as_str())
                    })
                    .collect();
                if !parts.is_empty() {
                    return Some(parts.join(""));
                }

                // Shallow form: outer[0] is already ["trans_text", "src_lang"]
                if let Some(t) = inner_arr.first().and_then(|v| v.as_str()) {
                    return Some(t.to_string());
                }
            }

            // Flat string as first element
            if let Some(t) = first.as_str() {
                return Some(t.to_string());
            }
        }
    }

    None
}

/// The `t` endpoint returns one string per query for a specified source, or
/// [translation, detected language] per query for automatic detection.
fn extract_separate_translations(
    v: &Value,
    count: usize,
    auto_source: bool,
) -> Option<Vec<String>> {
    let entries = v.as_array()?;
    if entries.len() != count {
        return None;
    }
    entries
        .iter()
        .map(|entry| {
            let translated = if auto_source {
                let pair = entry.as_array()?;
                if pair.len() != 2 || !pair[1].is_string() {
                    return None;
                }
                pair[0].as_str()?
            } else {
                entry.as_str()?
            };
            (!translated.trim().is_empty()).then(|| translated.to_owned())
        })
        .collect()
}

impl Translator for GoogleTranslator {
    fn supports_source_auto_detection(&self) -> bool {
        true
    }

    fn batch_segment_separator(&self) -> Option<&'static str> {
        Some(" ||| ")
    }
    fn batch_retry_parallelism(&self) -> usize {
        MAX_GOOGLE_REQUESTS
    }
    fn supports_separate_batch(&self) -> bool {
        true
    }

    fn translate_separate_batch(
        &self,
        segments: &[&str],
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        _context_hint: Option<&str>,
        _guidance: &str,
    ) -> anyhow::Result<Option<Vec<String>>> {
        // Bound GET URL length even for CJK (percent encoding can triple bytes).
        // An oversized single block is left to the ordinary request/error path.
        let mut output = Vec::with_capacity(segments.len());
        let mut start = 0;
        while start < segments.len() {
            let mut end = start;
            let mut bytes = 0;
            while end < segments.len() && end - start < 30 {
                let next = segments[end].len() + 3;
                if end > start && bytes + next > 2000 {
                    break;
                }
                bytes += next;
                end += 1;
            }
            let batch = &segments[start..end];
            let Some(mut translated) =
                self.translate_many_inner(batch, source, target, batch.len() > 1)?
            else {
                return Ok(None);
            };
            output.append(&mut translated);
            start = end;
        }
        Ok(Some(output))
    }

    fn translate(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        _context_hint: Option<&str>,
    ) -> anyhow::Result<String> {
        self.translate_many_inner(&[text], source, target, false)?
            .and_then(|mut values| values.pop())
            .ok_or_else(|| anyhow::anyhow!("Google Translate returned an empty translation"))
    }

    fn translate_batch_with_guidance(
        &self,
        text: &str,
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        _context_hint: Option<&str>,
        _guidance: &str,
    ) -> anyhow::Result<Option<String>> {
        Ok(self
            .translate_many_inner(&[text], source, target, true)?
            .and_then(|mut values| values.pop()))
    }
}

impl GoogleTranslator {
    fn translate_many_inner(
        &self,
        texts: &[&str],
        source: Option<&LanguageTag>,
        target: &LanguageTag,
        empty_batch_is_retryable: bool,
    ) -> anyhow::Result<Option<Vec<String>>> {
        let queued_at = std::time::Instant::now();
        let _permit = self.limiter.acquire();
        let queue_ms = queued_at.elapsed().as_millis();
        let sl = source.map(|s| s.as_str()).unwrap_or("auto");
        let tl = target.as_str();

        let mut last_err = None;
        for attempt in 0..3 {
            let queries: Vec<(&str, &str)> = texts.iter().map(|text| ("q", *text)).collect();
            let req = self
                .client
                .get("https://translate.googleapis.com/translate_a/t")
                .header(
                    "User-Agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
                )
                .query(&[
                    ("client", "dict-chrome-ex"),
                    ("sl", sl),
                    ("tl", tl),
                ])
                .query(&queries);

            let request_started = std::time::Instant::now();
            tracing::info!(
                attempt = attempt + 1,
                queue_ms,
                segments = texts.len(),
                source = sl,
                target = tl,
                "Google Translate HTTP request started"
            );
            match req.send() {
                Ok(resp) => {
                    tracing::info!(
                        attempt = attempt + 1,
                        response_ms = request_started.elapsed().as_millis(),
                        status = resp.status().as_u16(),
                        "Google Translate HTTP response"
                    );
                    if resp.status().is_success() {
                        let resp_text = match resp.text() {
                            Ok(t) => t,
                            Err(e) => {
                                last_err = Some(format!("Read text error: {}", e.without_url()));
                                continue;
                            }
                        };

                        let v: Value = match serde_json::from_str(&resp_text) {
                            Ok(val) => val,
                            Err(e) => {
                                last_err = Some(format!(
                                    "JSON parse error at line {}, column {}",
                                    e.line(),
                                    e.column()
                                ));
                                continue;
                            }
                        };

                        let translated = if texts.len() > 1 {
                            extract_separate_translations(&v, texts.len(), sl == "auto")
                        } else {
                            extract_translation(&v)
                                .filter(|text| !text.trim().is_empty())
                                .map(|text| vec![text])
                        };
                        match translated {
                            Some(translated) => {
                                return Ok(Some(translated));
                            }
                            None if empty_batch_is_retryable => {
                                tracing::warn!(
                                    "Google Translate returned an unaligned batch; retrying blocks separately"
                                );
                                return Ok(None);
                            }
                            _ => {
                                tracing::warn!(
                                    sl = sl,
                                    tl = tl,
                                    "Google Translate: could not extract translation from the response"
                                );
                                last_err = Some(
                                    "Empty translation returned or unexpected response format"
                                        .to_string(),
                                );
                            }
                        }
                    } else if resp.status().as_u16() == 429 {
                        // Rate limit hit, backoff heavily
                        last_err = Some("Rate limit (429)".to_string());
                        if attempt < 2 && self.retry_delay_ms > 0 {
                            std::thread::sleep(std::time::Duration::from_millis(
                                self.retry_delay_ms,
                            ));
                        }
                        continue;
                    } else {
                        last_err = Some(format!("HTTP error: {}", resp.status()));
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        attempt = attempt + 1,
                        response_ms = request_started.elapsed().as_millis(),
                        timeout = e.is_timeout(),
                        "Google Translate HTTP request failed"
                    );
                    last_err = Some(format!("Request send error: {}", e.without_url()));
                }
            }

            // Simple backoff for general errors before retrying
            if attempt < 2 && self.retry_delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(self.retry_delay_ms));
            }
        }

        Err(anyhow::anyhow!(format!(
            "Google Translate failed after 3 attempts. Last error: {:?}",
            last_err
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn identifies_google_empty_and_nonempty_array_responses() {
        assert_eq!(
            extract_translation(&serde_json::json!([""])),
            Some(String::new())
        );
        assert_eq!(
            extract_translation(&serde_json::json!(["สวัสดี ||| ขอบคุณ"])),
            Some("สวัสดี ||| ขอบคุณ".into())
        );
        assert!(extract_translation(&serde_json::json!({"unexpected": true})).is_none());
    }

    #[test]
    fn separate_google_batch_requires_one_unambiguous_nonempty_result_per_input() {
        let explicit = serde_json::json!(["สวัสดี", "ขอบคุณ"]);
        let auto = serde_json::json!([["สวัสดี", "en"], ["ขอบคุณ", "ja"]]);
        assert_eq!(
            extract_separate_translations(&explicit, 2, false),
            Some(vec!["สวัสดี".into(), "ขอบคุณ".into()])
        );
        assert_eq!(
            extract_separate_translations(&auto, 2, true),
            Some(vec!["สวัสดี".into(), "ขอบคุณ".into()])
        );
        assert!(extract_separate_translations(&explicit, 3, false).is_none());
        assert!(extract_separate_translations(&serde_json::json!(["one", ""]), 2, false).is_none());
        assert!(extract_separate_translations(&auto, 2, false).is_none());
        assert!(
            extract_separate_translations(&serde_json::json!([["one"], ["two", "en"]]), 2, true)
                .is_none()
        );
    }

    #[test]
    fn shared_limiter_bounds_concurrent_google_requests() {
        let limiter = Arc::new(RequestLimiter::default());
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(9));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let limiter = limiter.clone();
                let active = active.clone();
                let peak = peak.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let _permit = limiter.acquire();
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(current, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    active.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        barrier.wait();
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(peak.load(Ordering::SeqCst) <= MAX_GOOGLE_REQUESTS);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }

    #[test]
    #[ignore = "requires network access to Google Translate"]
    fn live_google_manga_batch_and_retry() {
        use crate::core::usecases::translation_runner_usecase::translate_segments;
        struct ForcedRetry<'a> {
            google: &'a GoogleTranslator,
            parallelism: usize,
        }
        impl Translator for ForcedRetry<'_> {
            fn batch_retry_parallelism(&self) -> usize {
                self.parallelism
            }
            fn translate_batch_with_guidance(
                &self,
                _: &str,
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
                _: &str,
            ) -> anyhow::Result<Option<String>> {
                Ok(None)
            }
            fn translate(
                &self,
                text: &str,
                source: Option<&LanguageTag>,
                target: &LanguageTag,
                context: Option<&str>,
            ) -> anyhow::Result<String> {
                self.google.translate(text, source, target, context)
            }
        }
        let google = GoogleTranslator::new(0).unwrap();
        let source = LanguageTag("ja".into());
        let target = LanguageTag("th".into());
        let texts = ["こんにちは", "ありがとう", "おやすみ"];
        let started = std::time::Instant::now();
        let batch =
            translate_segments(&google, &texts, "", Some(&source), &target, true, None).unwrap();
        eprintln!("Real Google batch (3 segments): {:?}", started.elapsed());
        assert_eq!(batch.len(), texts.len());
        assert!(batch.iter().all(|text| !text.trim().is_empty()));

        let mut outputs = Vec::new();
        for parallelism in [1, 3] {
            let wrapper = ForcedRetry {
                google: &google,
                parallelism,
            };
            let started = std::time::Instant::now();
            let result =
                translate_segments(&wrapper, &texts, "", Some(&source), &target, true, None)
                    .unwrap();
            eprintln!(
                "Real Google forced retry (3 segments, parallelism={parallelism}): {:?}",
                started.elapsed()
            );
            outputs.push(result);
        }
        assert_eq!(
            outputs[0], outputs[1],
            "parallel retry must preserve the original block mapping"
        );
        assert_eq!(
            batch, outputs[0],
            "separate native batch should match individual translations for the same inputs"
        );
        let auto_batch =
            translate_segments(&google, &texts, "", None, &target, true, None).unwrap();
        let auto_individual: Vec<_> = texts
            .iter()
            .map(|text| google.translate(text, None, &target, None).unwrap())
            .collect();
        assert_eq!(auto_batch, auto_individual);
    }
}
