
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
    if segments.is_empty() { return Ok(Vec::new()); }
    if enable_batching && segments.len() > 1 {
        let separator = translator.batch_segment_separator().unwrap_or("\n");
        let raw = translator.translate_with_guidance(&segments.join(separator), source, target, context_hint, guidance)?;
        if let Some(aligned) = crate::core::llm_prompt_builder::parse_aligned_translation(&raw, segments.len()) {
            return Ok(aligned);
        }
        tracing::warn!(segments = segments.len(), "Translation batch could not be aligned; retrying each block separately");
    }
    segments.iter().map(|segment| {
        let raw = translator.translate_with_guidance(segment, source, target, context_hint, guidance)?;
        if raw.trim().is_empty() { anyhow::bail!("Translation provider returned an empty block"); }
        Ok(raw)
    }).collect()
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
        let result = translator.translate_with_guidance(text, source, target, context_hint, guidance);
        tracing::debug!(elapsed_ms = started.elapsed().as_millis(), calls = 1, success = result.is_ok(), "Translation completed");
        return result;
    }

    let calls = non_empty.len();
    let mut out = Vec::with_capacity(non_empty.len());
    for line in non_empty {
        out.push(translator.translate_with_guidance(line.trim(), source, target, None, guidance)?);
    }
    tracing::debug!(elapsed_ms = started.elapsed().as_millis(), calls, "Translation completed");
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MergingTranslator(Mutex<Vec<String>>);
    impl Translator for MergingTranslator {
        fn translate(&self, text: &str, _: Option<&LanguageTag>, _: &LanguageTag, _: Option<&str>) -> anyhow::Result<String> {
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
        let result = translate_segments(&translator, &["first", "second", "third"], "", None, &LanguageTag("th".into()), true, None).unwrap();
        assert_eq!(result, ["one", "two", "three"]);
        assert_eq!(translator.0.lock().unwrap().len(), 4);
    }

    struct DelimitedTranslator;
    impl Translator for DelimitedTranslator {
        fn batch_segment_separator(&self) -> Option<&'static str> { Some(" ||| ") }
        fn translate(&self, text: &str, _: Option<&LanguageTag>, _: &LanguageTag, _: Option<&str>) -> anyhow::Result<String> {
            assert_eq!(text, "first ||| second");
            Ok("one ||| two".into())
        }
    }

    #[test]
    fn raw_translation_provider_keeps_explicit_block_boundaries() {
        let result = translate_segments(&DelimitedTranslator, &["first", "second"], "- Hana -> ฮานะ", None, &LanguageTag("th".into()), true, None).unwrap();
        assert_eq!(result, ["one", "two"]);
    }

    #[test]
    fn failed_batch_retry_never_sends_guidance_as_raw_source() {
        let translator = MergingTranslator(Mutex::new(Vec::new()));
        let result = translate_segments(&translator, &["first", "second", "third"], "- Hana -> ฮานะ", None, &LanguageTag("th".into()), true, None).unwrap();
        assert_eq!(result, ["one", "two", "three"]);
        assert!(translator.0.lock().unwrap().iter().all(|text| !text.contains("Hana") && !text.contains("GLOSSARY")));
    }
}
