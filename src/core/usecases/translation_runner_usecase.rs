use crate::core::ports::Translator;
use crate::core::types::LanguageTag;

/// Translate individual blocks, retrying separately if a batch cannot be
/// mapped back to every source block without guessing.
#[allow(clippy::too_many_arguments)]
pub fn translate_segments(
    translator: &dyn Translator,
    segments: &[&str],
    guidance: &str,
    source: Option<&LanguageTag>,
    target: &LanguageTag,
    enable_batching: bool,
    context_hint: Option<&str>,
) -> anyhow::Result<Vec<String>> {
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    let started = std::time::Instant::now();
    let mut calls = 0usize;
    let mut batch_retry = false;
    if enable_batching && segments.len() > 1 {
        calls += 1;
        let batch_result = if translator.supports_separate_batch() {
            translator.translate_separate_batch(segments, source, target, context_hint, guidance)
        } else {
            let separator = translator.batch_segment_separator().unwrap_or("\n");
            translator
                .translate_batch_with_guidance(
                    &segments.join(separator),
                    source,
                    target,
                    context_hint,
                    guidance,
                )
                .map(|raw| {
                    raw.as_deref().and_then(|raw| {
                        crate::core::llm_prompt_builder::parse_aligned_translation(
                            raw,
                            segments.len(),
                        )
                    })
                })
        };
        let aligned = match batch_result {
            Ok(result) => result,
            Err(error) => {
                tracing::info!(
                    elapsed_ms = started.elapsed().as_millis(),
                    segments = segments.len(),
                    provider_operations = calls,
                    source = source.map(LanguageTag::as_str).unwrap_or("auto"),
                    target = target.as_str(),
                    success = false,
                    "Translation timing"
                );
                return Err(error);
            }
        };
        if let Some(aligned) = aligned.filter(|items| {
            items.len() == segments.len() && items.iter().all(|item| !item.trim().is_empty())
        }) {
            tracing::info!(
                elapsed_ms = started.elapsed().as_millis(),
                segments = segments.len(),
                provider_operations = calls,
                batch_retry,
                source = source.map(LanguageTag::as_str).unwrap_or("auto"),
                target = target.as_str(),
                success = true,
                "Translation timing"
            );
            return Ok(aligned);
        }
        batch_retry = true;
        tracing::warn!(
            segments = segments.len(),
            "Translation batch could not be aligned; retrying each block separately"
        );
    }
    let parallelism = translator
        .batch_retry_parallelism()
        .clamp(1, 3)
        .min(segments.len());
    let result = if parallelism > 1 && segments.len() > 1 {
        let (result, retry_calls) = translate_blocks_in_parallel(
            translator,
            segments,
            guidance,
            source,
            target,
            context_hint,
            parallelism,
        );
        calls += retry_calls;
        result
    } else {
        segments
            .iter()
            .map(|segment| {
                calls += 1;
                translate_one(translator, segment, guidance, source, target, context_hint)
            })
            .collect::<anyhow::Result<Vec<_>>>()
    };
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis(),
        segments = segments.len(),
        provider_operations = calls,
        batch_retry,
        source = source.map(LanguageTag::as_str).unwrap_or("auto"),
        target = target.as_str(),
        success = result.is_ok(),
        "Translation timing"
    );
    result
}

fn translate_one(
    translator: &dyn Translator,
    segment: &str,
    guidance: &str,
    source: Option<&LanguageTag>,
    target: &LanguageTag,
    context_hint: Option<&str>,
) -> anyhow::Result<String> {
    let raw =
        translator.translate_with_guidance(segment, source, target, context_hint, guidance)?;
    if raw.trim().is_empty() {
        anyhow::bail!("Translation provider returned an empty block");
    }
    Ok(raw)
}

/// Only used for providers that explicitly opt in to bounded parallel requests.
/// Results retain their original indices; on error, unscheduled work is stopped.
fn translate_blocks_in_parallel(
    translator: &dyn Translator,
    segments: &[&str],
    guidance: &str,
    source: Option<&LanguageTag>,
    target: &LanguageTag,
    context_hint: Option<&str>,
    parallelism: usize,
) -> (anyhow::Result<Vec<String>>, usize) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let calls = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let results: Vec<parking_lot::Mutex<Option<anyhow::Result<String>>>> = (0..segments.len())
        .map(|_| parking_lot::Mutex::new(None))
        .collect();
    let workers_ok = std::thread::scope(|scope| {
        let mut workers = Vec::with_capacity(parallelism);
        for _ in 0..parallelism {
            workers.push(scope.spawn(|| {
                while !stopped.load(Ordering::Acquire) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= segments.len() || stopped.load(Ordering::Acquire) {
                        break;
                    }
                    calls.fetch_add(1, Ordering::Relaxed);
                    let result = translate_one(
                        translator,
                        segments[index],
                        guidance,
                        source,
                        target,
                        context_hint,
                    );
                    if result.is_err() {
                        stopped.store(true, Ordering::Release);
                    }
                    *results[index].lock() = Some(result);
                }
            }));
        }
        workers
            .into_iter()
            .fold(true, |ok, worker| worker.join().is_ok() && ok)
    });
    let calls = calls.load(Ordering::Relaxed);
    if !workers_ok {
        return (
            Err(anyhow::anyhow!("Translation retry worker failed")),
            calls,
        );
    }
    let mut output = Vec::with_capacity(segments.len());
    let mut first_error = None;
    for slot in results {
        match slot.into_inner() {
            Some(Ok(text)) => output.push(text),
            Some(Err(error)) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
            None => {}
        }
    }
    if let Some(error) = first_error {
        return (Err(error), calls);
    }
    if output.len() != segments.len() {
        return (
            Err(anyhow::anyhow!(
                "Translation retry did not finish every block"
            )),
            calls,
        );
    }
    (Ok(output), calls)
}

/// Compact prior segments for contextual translation (minimal token use).
pub fn build_context_hint(segments: &[String], window: u32) -> Option<String> {
    if window == 0 || segments.is_empty() {
        return None;
    }
    let n = (window as usize).min(segments.len());
    let hint: String = segments
        .iter()
        .rev()
        .take(n)
        .rev()
        .map(|s| {
            let one_line = s.replace('\n', " ");
            if one_line.chars().count() > 72 {
                format!("{}…", one_line.chars().take(72).collect::<String>())
            } else {
                one_line
            }
        })
        .collect::<Vec<_>>()
        .join(" | ");
    Some(hint)
}

/// Runs translation with optional per-line mode when batching is disabled.
pub fn translate_text(
    translator: &dyn Translator,
    text: &str,
    source: Option<&LanguageTag>,
    target: &LanguageTag,
    enable_batching: bool,
    context_hint: Option<&str>,
    guidance: &str,
) -> anyhow::Result<String> {
    let started = std::time::Instant::now();
    let non_empty: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if enable_batching || non_empty.len() <= 1 {
        let result =
            translator.translate_with_guidance(text, source, target, context_hint, guidance);
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            provider_calls = 1,
            segments = non_empty.len(),
            source = source.map(LanguageTag::as_str).unwrap_or("auto"),
            target = target.as_str(),
            success = result.is_ok(),
            "Translation timing"
        );
        return result;
    }

    let segments = non_empty.len();
    let mut calls = 0usize;
    let result = non_empty
        .into_iter()
        .map(|line| {
            calls += 1;
            translator.translate_with_guidance(line.trim(), source, target, None, guidance)
        })
        .collect::<anyhow::Result<Vec<_>>>();
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis(),
        provider_calls = calls,
        segments,
        source = source.map(LanguageTag::as_str).unwrap_or("auto"),
        target = target.as_str(),
        success = result.is_ok(),
        "Translation timing"
    );
    result.map(|out| out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MergingTranslator(Mutex<Vec<String>>);
    impl Translator for MergingTranslator {
        fn translate(
            &self,
            text: &str,
            _: Option<&LanguageTag>,
            _: &LanguageTag,
            _: Option<&str>,
        ) -> anyhow::Result<String> {
            self.0.lock().unwrap().push(text.to_owned());
            Ok(match text {
                "first\nsecond\nthird" => "merged translation".into(),
                "first" => "one".into(),
                "second" => "two".into(),
                "third" => "three".into(),
                _ => unreachable!(),
            })
        }
    }

    #[test]
    fn retries_each_block_if_batch_loses_alignment() {
        let translator = MergingTranslator(Mutex::new(Vec::new()));
        let result = translate_segments(
            &translator,
            &["first", "second", "third"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["one", "two", "three"]);
        assert_eq!(translator.0.lock().unwrap().len(), 4);
    }

    struct DelimitedTranslator;
    impl Translator for DelimitedTranslator {
        fn batch_segment_separator(&self) -> Option<&'static str> {
            Some(" ||| ")
        }
        fn translate(
            &self,
            text: &str,
            _: Option<&LanguageTag>,
            _: &LanguageTag,
            _: Option<&str>,
        ) -> anyhow::Result<String> {
            assert_eq!(text, "first ||| second");
            Ok("one ||| two".into())
        }
    }

    #[test]
    fn raw_translation_provider_keeps_explicit_block_boundaries() {
        let result = translate_segments(
            &DelimitedTranslator,
            &["first", "second"],
            "- Hana -> ฮานะ",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["one", "two"]);
    }

    #[test]
    fn failed_batch_retry_never_sends_guidance_as_raw_source() {
        let translator = MergingTranslator(Mutex::new(Vec::new()));
        let result = translate_segments(
            &translator,
            &["first", "second", "third"],
            "- Hana -> ฮานะ",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["one", "two", "three"]);
        assert!(
            translator
                .0
                .lock()
                .unwrap()
                .iter()
                .all(|text| !text.contains("Hana") && !text.contains("GLOSSARY"))
        );
    }

    struct ParallelRetryTranslator {
        active: AtomicUsize,
        max_active: AtomicUsize,
        calls: Mutex<Vec<String>>,
    }
    impl Translator for ParallelRetryTranslator {
        fn batch_retry_parallelism(&self) -> usize {
            3
        }
        fn translate(
            &self,
            text: &str,
            _: Option<&LanguageTag>,
            _: &LanguageTag,
            _: Option<&str>,
        ) -> anyhow::Result<String> {
            self.calls.lock().unwrap().push(text.to_owned());
            if text.contains('\n') {
                return Ok("merged response".into());
            }
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_active.fetch_max(active, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(match text {
                "first" => 90,
                "second" => 45,
                _ => 20,
            }));
            self.active.fetch_sub(1, Ordering::SeqCst);
            match text {
                "first" => Ok("หนึ่ง".into()),
                "second" => Ok("สอง".into()),
                "third" => Ok("สาม".into()),
                "failure" => anyhow::bail!("simulated failure"),
                _ => anyhow::bail!("unexpected text"),
            }
        }
    }

    #[test]
    fn opted_in_batch_retry_is_bounded_and_preserves_block_order() {
        let translator = ParallelRetryTranslator {
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            calls: Mutex::new(vec![]),
        };
        let result = translate_segments(
            &translator,
            &["first", "second", "third"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["หนึ่ง", "สอง", "สาม"]);
        assert!((2..=3).contains(&translator.max_active.load(Ordering::SeqCst)));
        assert_eq!(translator.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn opted_in_batch_retry_reports_failure_instead_of_misaligning_results() {
        let translator = ParallelRetryTranslator {
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            calls: Mutex::new(vec![]),
        };
        let result = translate_segments(
            &translator,
            &["first", "failure", "third"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("simulated failure")
        );
        assert!(translator.max_active.load(Ordering::SeqCst) <= 3);
    }

    #[test]
    fn separate_batch_keeps_source_blocks_separate_and_ordered() {
        struct Separate;
        impl Translator for Separate {
            fn supports_separate_batch(&self) -> bool {
                true
            }
            fn translate_separate_batch(
                &self,
                segments: &[&str],
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
                _: &str,
            ) -> anyhow::Result<Option<Vec<String>>> {
                assert_eq!(segments, ["first ||| phrase", "second"]);
                Ok(Some(vec!["หนึ่ง".into(), "สอง".into()]))
            }
            fn translate(
                &self,
                _: &str,
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
            ) -> anyhow::Result<String> {
                panic!("should not need an individual retry")
            }
        }
        let result = translate_segments(
            &Separate,
            &["first ||| phrase", "second"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["หนึ่ง", "สอง"]);
    }

    #[test]
    fn incomplete_separate_batch_is_retried_without_misplacing_text() {
        struct Incomplete;
        impl Translator for Incomplete {
            fn supports_separate_batch(&self) -> bool {
                true
            }
            fn batch_retry_parallelism(&self) -> usize {
                3
            }
            fn translate_separate_batch(
                &self,
                _: &[&str],
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
                _: &str,
            ) -> anyhow::Result<Option<Vec<String>>> {
                Ok(Some(vec!["wrong count".into()]))
            }
            fn translate(
                &self,
                text: &str,
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
            ) -> anyhow::Result<String> {
                Ok(format!("translated {text}"))
            }
        }
        let result = translate_segments(
            &Incomplete,
            &["a", "b", "c"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["translated a", "translated b", "translated c"]);
    }

    #[test]
    fn opted_in_provider_translates_individually_in_parallel_when_batching_disabled() {
        let translator = ParallelRetryTranslator {
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            calls: Mutex::new(vec![]),
        };
        let result = translate_segments(
            &translator,
            &["first", "second", "third"],
            "",
            None,
            &LanguageTag("th".into()),
            false,
            None,
        )
        .unwrap();
        assert_eq!(result, ["หนึ่ง", "สอง", "สาม"]);
        assert!((2..=3).contains(&translator.max_active.load(Ordering::SeqCst)));
        assert_eq!(translator.calls.lock().unwrap().len(), 3);
    }

    #[test]
    fn confirmed_empty_batch_retries_blocks_instead_of_failing() {
        struct EmptyBatch;
        impl Translator for EmptyBatch {
            fn batch_retry_parallelism(&self) -> usize {
                3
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
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
            ) -> anyhow::Result<String> {
                Ok(format!("translated {text}"))
            }
        }
        let result = translate_segments(
            &EmptyBatch,
            &["a", "b", "c"],
            "",
            None,
            &LanguageTag("th".into()),
            true,
            None,
        )
        .unwrap();
        assert_eq!(result, ["translated a", "translated b", "translated c"]);
    }

    #[test]
    fn batch_network_errors_are_not_fanned_out_into_more_requests() {
        struct FailedBatch(AtomicUsize);
        impl Translator for FailedBatch {
            fn batch_retry_parallelism(&self) -> usize {
                3
            }
            fn translate(
                &self,
                _: &str,
                _: Option<&LanguageTag>,
                _: &LanguageTag,
                _: Option<&str>,
            ) -> anyhow::Result<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                anyhow::bail!("rate limited")
            }
        }
        let translator = FailedBatch(AtomicUsize::new(0));
        assert!(
            translate_segments(
                &translator,
                &["a", "b", "c"],
                "",
                None,
                &LanguageTag("th".into()),
                true,
                None
            )
            .is_err()
        );
        assert_eq!(translator.0.load(Ordering::SeqCst), 1);
    }
}
