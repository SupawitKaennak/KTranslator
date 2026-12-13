use crate::core::types::LanguageTag;
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Shared language code → human-readable name mapping
// ---------------------------------------------------------------------------

/// Convert a BCP-47-ish language tag to a human-readable name for AI prompts.
pub fn lang_name(tag: &LanguageTag) -> &str {
    crate::core::ocr_languages::english_name(&tag.0).unwrap_or(tag.0.as_str())
}

/// Convert an optional source language tag to a name, defaulting to "auto-detect".
pub fn lang_name_or_auto(tag: Option<&LanguageTag>) -> &str {
    match tag {
        Some(t) => lang_name(t),
        None => "auto-detect",
    }
}

// ---------------------------------------------------------------------------
// Structured prompt builder for line-aligned batch translation
// ---------------------------------------------------------------------------

/// The separator used between lines in the batch translation protocol.
/// Three pipe characters are extremely rare in natural text, making them
/// a reliable delimiter that AI models can reproduce accurately.
pub const LINE_SEPARATOR: &str = "|||";

/// A ready-to-send prompt pair (system + user message).
pub struct TranslationPrompt {
    pub system: String,
    pub user: String,
}

/// Build a translation prompt from OCR text lines.
///
/// - **Single line:** Simple "translate to X" prompt.
/// - **Multi-line:** Uses the `|||` separator protocol for reliable line alignment.
pub fn build_translation_prompt(
    lines: &[&str],
    source: Option<&LanguageTag>,
    target: &LanguageTag,
) -> TranslationPrompt {
    let target_name = lang_name(target);
    let source_name = lang_name_or_auto(source);
    let thai_spacing = if target.0.eq_ignore_ascii_case("th")
        || target.0.eq_ignore_ascii_case("thai")
        || target.0.to_ascii_lowercase().starts_with("th-")
    {
        " Use natural Thai spacing; do not add spaces between every word."
    } else {
        ""
    };

    if lines.len() <= 1 {
        // ── Single-line mode ─────────────────────────────────────────────
        // Use extremely compact instructions to save maximum input tokens per request.
        let system = format!("Translate to {target_name}. Output translation ONLY.{thai_spacing}");
        let user = lines.first().unwrap_or(&"").to_string();
        TranslationPrompt { system, user }
    } else {
        // ── Multi-line batch mode (Numbered List protocol) ───────────────
        // Use numbered lines which is much more robust for Llama/OpenAI models.
        let mut joined_input = String::new();
        for (i, line) in lines.iter().enumerate() {
            joined_input.push_str(&format!("{}. {}\n", i + 1, line));
        }

        let system = format!(
            "You are an expert professional manga/game translator.\n\
             Input: A numbered list of {count} text segments.\n\
             Task: Translate EACH segment to {target_name}.\n\
             \n\
             STRICT RULES:\n\
             1. Output EXACTLY {count} translated lines.\n\
             2. Use the same numbering format (1. Translation).\n\
             3. Do NOT merge segments or summarize the content.\n\
             4. Do NOT add any notes, explanations, or meta-talk.\n\
             5. If a segment is empty, output the number and an empty translation (e.g. \"5. \").\n\
             6. Prevent hallucinations: translate ONLY what is written.\n\
             7. Maintain professional grammar, correct capitalization, and punctuation.\n\
             8. Output ONLY the numbered list in {target_name}.{thai_spacing}\n",
            count = lines.len(),
            target_name = target_name,
            thai_spacing = thai_spacing,
        );

        let user = if source.is_some() {
            format!(
                "Translate these {count} segments from {source_name} to {target_name}:\n\n{joined_input}",
                count = lines.len()
            )
        } else {
            format!(
                "Translate these {count} segments to {target_name}:\n\n{joined_input}",
                count = lines.len()
            )
        };

        TranslationPrompt { system, user }
    }
}

pub fn build_translation_prompt_with_behavior(
    lines: &[&str],
    source: Option<&LanguageTag>,
    target: &LanguageTag,
    behavior: Option<&crate::core::settings::TranslationBehaviorSettings>,
    context_hint: Option<&str>,
) -> TranslationPrompt {
    let mut base = build_translation_prompt(lines, source, target);

    if let Some(beh) = behavior {
        // Apply Prompt Customization Overrides if enabled
        if beh.custom_prompts.enabled {
            let target_name = lang_name(target);
            let source_name = lang_name_or_auto(source);

            base.system = beh
                .custom_prompts
                .system_prompt
                .replace("{source_lang}", source_name)
                .replace("{target_lang}", target_name);

            if lines.len() <= 1 {
                let txt = lines.first().unwrap_or(&"");
                base.user = beh
                    .custom_prompts
                    .single_line_user_prompt
                    .replace("{source_lang}", source_name)
                    .replace("{target_lang}", target_name)
                    .replace("{text}", txt);
            } else {
                let mut joined_input = String::new();
                for (i, line) in lines.iter().enumerate() {
                    joined_input.push_str(&format!("{}. {}\n", i + 1, line));
                }
                base.user = beh
                    .custom_prompts
                    .multi_line_user_prompt
                    .replace("{source_lang}", source_name)
                    .replace("{target_lang}", target_name)
                    .replace("{count}", &lines.len().to_string())
                    .replace("{numbered_lines}", &joined_input);
            }
        }

        let mut custom_guidance = String::new();

        // 1. Literal vs Natural slider
        if beh.literal_natural_slider < 0.35 {
            custom_guidance.push_str(" - Focus on highly literal accuracy, maintaining source sentence structure and idioms directly.\n");
        } else if beh.literal_natural_slider > 0.65 {
            custom_guidance.push_str(" - Focus on highly natural localization, seamlessly rewriting idioms for professional native flow.\n");
        } else {
            custom_guidance.push_str(
                " - Balance literal semantic fidelity with smooth, natural readability.\n",
            );
        }

        // 2. Preservations
        if beh.preserve_honorifics {
            custom_guidance.push_str(" - STRONGLY PRESERVE character honorifics (e.g. -san, -sama, senpai, sensei) as-is in the translated text.\n");
        }
        if beh.preserve_emojis {
            custom_guidance.push_str(
                " - Retain all original emojis, kaomojis, and expressive punctuation icons.\n",
            );
        }
        if beh.preserve_formatting {
            custom_guidance
                .push_str(" - Preserve original spacing, indentation, and inline formatting.\n");
        }
        if beh.preserve_line_breaks && lines.len() > 1 {
            custom_guidance
                .push_str(" - Keep the exact same number of lines and line breaks as the input.\n");
        }
        if beh.preserve_punctuation {
            custom_guidance.push_str(
                " - Do not add, remove, or replace punctuation marks unless required by grammar.\n",
            );
        }
        if beh.contextual_translation {
            custom_guidance.push_str(" - Use reference context only for names/tone continuity; never copy it into the output.\n");
        }
        if beh.profanity_filter {
            custom_guidance.push_str(" - STRICT PROFANITY FILTER: Mask or replace offensive language with professional mild expressions.\n");
        }

        // 3. Tone
        match beh.tone {
            crate::core::settings::TranslationTone::Formal => custom_guidance.push_str(" - TONE: Maintain a formal, respectable, and polite voice.\n"),
            crate::core::settings::TranslationTone::Casual => custom_guidance.push_str(" - TONE: Maintain a highly informal, casual, and lively conversational voice.\n"),
            crate::core::settings::TranslationTone::Polite => custom_guidance.push_str(" - TONE: Use standard polite forms suitable for respectful public communication.\n"),
            _ => {}
        }

        // 4. Presets
        match beh.preset {
            crate::core::settings::TranslationStylePreset::JrpgMode => custom_guidance.push_str(" - STYLE PRESET: JRPG Mode. Use epic fantasy jargon for skills, clear crisp terms for items, and dramatic dialogue styling.\n"),
            crate::core::settings::TranslationStylePreset::AnimeSubtitle => custom_guidance.push_str(" - STYLE PRESET: Anime Subtitle Mode. Prioritize punchy, highly dynamic, fast-paced dialog subtitles.\n"),
            crate::core::settings::TranslationStylePreset::VisualNovel => custom_guidance.push_str(" - STYLE PRESET: Visual Novel Mode. Capture rich subtext, emotional depth, and immersive descriptive text accurately.\n"),
            crate::core::settings::TranslationStylePreset::StreamerMode => custom_guidance.push_str(" - STYLE PRESET: Streamer Overlay Mode. Keep translations concise, readable at a glance, and strictly safe-for-work.\n"),
            _ => {}
        }

        if !custom_guidance.is_empty() {
            base.system.push_str(&format!(
                "\n\nBEHAVIOR & STYLE OVERRIDES:\n{}",
                custom_guidance
            ));
        }
    }

    if let Some(ctx) = context_hint.filter(|c| !c.is_empty()) {
        base.user = format!(
            "Reference only (do NOT translate):\n{ctx}\n\n---\n{}",
            base.user
        );
    }

    base
}

// ---------------------------------------------------------------------------
// Response parser — multi-strategy alignment
// ---------------------------------------------------------------------------

/// Parse a translation response back into individual lines, aligned to the
/// expected OCR line count. Uses multiple fallback strategies:
///
/// 1. `|||` separator (preferred — matches our prompt protocol)
/// 2. Numbered list (`1. text`, `1) text`, `1: text`, `[1] text`)
/// 3. Plain newline split
/// 4. Best-effort pad/truncate
pub fn parse_translation_response(raw: &str, expected_count: usize) -> Vec<String> {
    if expected_count == 0 {
        return vec![];
    }

    let trimmed = raw.trim();

    // A single dialogue block may itself contain multiple translated lines.
    if expected_count == 1 {
        return vec![trimmed.to_string()];
    }

    // ── Strategy 1: ||| separator ────────────────────────────────────────
    if trimmed.contains(LINE_SEPARATOR) {
        let parts: Vec<String> = trimmed
            .split(LINE_SEPARATOR)
            .map(|s| s.trim().to_string())
            .collect();
        if parts.len() == expected_count {
            return parts;
        }
        // If close enough (off by 1-2), try to align
        if parts.len() >= expected_count {
            return parts[..expected_count].to_vec();
        }
    }

    // ── Strategy 2: Numbered list (Fallback) ─────────────────────────────
    // Regex matches "1. text", "**1.** text", "- 1. text", "[1] text", etc.
    static RE_NUMBERED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?m)^[\s\*\-]*[\[\(]?\s*(\d+)\s*[\]\)]?[\s\.\:\->\*]+\s*(.*)$").unwrap()
    });

    let mut numbered_result = vec![String::new(); expected_count];
    let mut matched_indices = std::collections::HashSet::new();

    for caps in RE_NUMBERED.captures_iter(trimmed) {
        if let Ok(num) = caps[1].parse::<usize>() {
            if num > 0 && num <= expected_count {
                let content = caps[2].trim().to_string();
                if numbered_result[num - 1].len() < content.len() {
                    numbered_result[num - 1] = content;
                    matched_indices.insert(num - 1);
                }
            }
        }
    }

    if matched_indices.len() >= expected_count.div_ceil(2) {
        return numbered_result;
    }

    // ── Strategy 3: Plain newline split ──────────────────────────────────
    let lines: Vec<String> = trimmed
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    if lines.len() == expected_count {
        return lines;
    }

    // ── Strategy 4: Best-effort pad/truncate ─────────────────────────────
    let mut result = if lines.len() > expected_count {
        lines[..expected_count].to_vec()
    } else {
        lines
    };

    // Pad with empty strings to reach expected count
    while result.len() < expected_count {
        result.push(String::new());
    }

    result
}

/// Parse only responses that can be assigned to every requested segment.
/// A partial or ambiguous response must be retried, not padded or shifted.
pub fn parse_aligned_translation(raw: &str, expected_count: usize) -> Option<Vec<String>> {
    if expected_count == 0 {
        return Some(Vec::new());
    }
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if expected_count == 1 {
        return Some(vec![raw.to_owned()]);
    }
    if raw.contains(LINE_SEPARATOR) {
        let parts: Vec<String> = raw
            .split(LINE_SEPARATOR)
            .map(|s| s.trim().to_owned())
            .collect();
        return (parts.len() == expected_count && parts.iter().all(|s| !s.is_empty()))
            .then_some(parts);
    }
    static NUMBERED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[ \t]*(?:\*\*)?(?:\[(\d+)\]|(\d+)[.):-])(?:\*\*)?[ \t]+(.+?)\s*$")
            .unwrap()
    });
    let lines: Vec<_> = raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let matches: Vec<_> = lines
        .iter()
        .filter_map(|line| NUMBERED.captures(line))
        .collect();
    if !matches.is_empty() {
        if matches.len() != lines.len() || matches.len() != expected_count {
            return None;
        }
        let mut result = vec![String::new(); expected_count];
        for caps in matches {
            let index = caps
                .get(1)
                .or_else(|| caps.get(2))?
                .as_str()
                .parse::<usize>()
                .ok()?;
            if index == 0 || index > expected_count || !result[index - 1].is_empty() {
                return None;
            }
            result[index - 1] = caps.get(3)?.as_str().trim().to_owned();
            if result[index - 1].is_empty() {
                return None;
            }
        }
        return Some(result);
    }
    (lines.len() == expected_count).then(|| lines.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod response_tests {
    use super::parse_translation_response;

    #[test]
    fn thai_prompts_request_natural_spacing_for_single_and_multiple_segments() {
        use super::build_translation_prompt;
        use crate::core::types::LanguageTag;
        for tag in ["th", "Thai", "th-TH"] {
            for lines in [&["hello"][..], &["hello", "world"][..]] {
                let prompt = build_translation_prompt(lines, None, &LanguageTag(tag.into()));
                assert!(prompt.system.contains("natural Thai spacing"));
                assert!(!prompt.system.contains("วัน นี้"));
            }
        }
    }

    #[test]
    fn single_dialogue_keeps_every_translation_line() {
        assert_eq!(
            parse_translation_response("บรรทัดแรก\nบรรทัดต่อไป", 1),
            vec!["บรรทัดแรก\nบรรทัดต่อไป"]
        );
    }

    #[test]
    fn aligned_parser_rejects_missing_duplicate_and_extra_segments() {
        use super::parse_aligned_translation as parse;
        assert_eq!(
            parse("first|||second", 2),
            Some(vec!["first".into(), "second".into()])
        );
        assert_eq!(
            parse("2. second\n1. first", 2),
            Some(vec!["first".into(), "second".into()])
        );
        assert!(parse("1. first\n3. third", 3).is_none());
        assert!(parse("1. first\n1. duplicate", 2).is_none());
        assert!(parse("one merged result", 2).is_none());
        assert!(parse("one|||two|||three", 2).is_none());
    }
}
