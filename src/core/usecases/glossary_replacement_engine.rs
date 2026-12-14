use crate::core::settings::{GlossaryEntry, GlossaryType};
use std::collections::HashMap;

pub struct GlossaryEngine;

impl GlossaryEngine {
    /// Checks if input text perfectly matches any stored TranslationMemory entry.
    pub fn apply_translation_memory(text: &str, entries: &[GlossaryEntry]) -> Option<String> {
        let trimmed = text.trim();
        for entry in entries {
            if entry.enabled
                && entry.entry_type == GlossaryType::TranslationMemory
                && entry.source.trim().eq_ignore_ascii_case(trimmed)
            {
                return Some(entry.target.clone());
            }
        }
        None
    }

    /// Filters glossary entries that appear in the text, sorted by priority (descending).
    pub fn filter_active_entries(text: &str, entries: &[GlossaryEntry]) -> Vec<GlossaryEntry> {
        let mut active = Vec::new();
        let lower_text = text.to_lowercase();

        for entry in entries {
            if !entry.enabled || entry.source.trim().is_empty() {
                continue;
            }

            // TranslationMemory and Overrides are handled separately
            if entry.entry_type == GlossaryType::TranslationMemory
                || entry.entry_type == GlossaryType::PhraseOverride
                || entry.entry_type == GlossaryType::ProtectedWord
            {
                continue;
            }

            if lower_text.contains(&entry.source.to_lowercase()) {
                active.push(entry.clone());
            }
        }

        active.sort_by_key(|entry| std::cmp::Reverse(entry.priority));
        active
    }

    /// Formats active glossary rules into clear instructions for injection into LLM System prompts.
    pub fn build_glossary_guidance(active_entries: &[GlossaryEntry]) -> String {
        if active_entries.is_empty() {
            return String::new();
        }

        let mut lines = Vec::new();
        for entry in active_entries {
            let label = match entry.entry_type {
                GlossaryType::CharacterName => "Character Name",
                GlossaryType::GameTerminology => "Game Terminology",
                GlossaryType::SlangJargon => "Slang / Jargon",
                _ => "Custom Term",
            };
            lines.push(format!(
                "- \"{}\" -> \"{}\" ({})",
                entry.source, entry.target, label
            ));
        }

        lines.join("\n")
    }

    /// Raw translation services do not understand prompt instructions. Apply
    /// configured terms directly to their source text, without touching protected
    /// placeholders. The normal post-translation enforcement still applies.
    pub fn apply_machine_glossary(text: &str, entries: &[GlossaryEntry]) -> String {
        let mut rules: Vec<_> = entries
            .iter()
            .filter(|entry| {
                entry.enabled
                    && !entry.source.trim().is_empty()
                    && !entry.target.trim().is_empty()
                    && !entry.source.contains(['\r', '\n'])
                    && !entry.target.contains(['\r', '\n'])
                    && matches!(
                        entry.entry_type,
                        GlossaryType::CharacterName
                            | GlossaryType::GameTerminology
                            | GlossaryType::SlangJargon
                    )
            })
            .collect();
        rules.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| b.source.len().cmp(&a.source.len()))
        });
        if rules.is_empty() {
            return text.to_owned();
        }
        let patterns: Vec<_> = rules
            .iter()
            .map(|entry| {
                let source = entry.source.as_str();
                let left = if source
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    r"(?-u:\b)"
                } else {
                    ""
                };
                let right = if source
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    r"(?-u:\b)"
                } else {
                    ""
                };
                format!("{left}{}{right}", regex::escape(source))
            })
            .collect();
        let Ok(pattern) = regex::Regex::new(&format!("(?i)(?:{})", patterns.join("|"))) else {
            return text.to_owned();
        };
        let placeholders =
            regex::Regex::new(r"\[\[(?:GPROT|PROT)_\d+\]\]").expect("valid placeholder pattern");
        let replace = |chunk: &str| {
            pattern
                .replace_all(chunk, |caps: &regex::Captures<'_>| {
                    let matched = caps.get(0).unwrap().as_str();
                    rules
                        .iter()
                        .find(|entry| entry.source.to_lowercase() == matched.to_lowercase())
                        .map(|entry| entry.target.clone())
                        .unwrap_or_else(|| matched.to_owned())
                })
                .into_owned()
        };
        let mut output = String::with_capacity(text.len());
        let mut last = 0;
        for token in placeholders.find_iter(text) {
            output.push_str(&replace(&text[last..token.start()]));
            output.push_str(token.as_str());
            last = token.end();
        }
        output.push_str(&replace(&text[last..]));
        output
    }

    /// Applies immediate hard string replacements for PhraseOverride and masks ProtectedWords.
    pub fn apply_pre_override(
        text: &str,
        entries: &[GlossaryEntry],
    ) -> (String, HashMap<String, String>) {
        let mut current_text = text.to_string();
        let mut protected_map = HashMap::new();
        let mut g_counter = 0;

        // Apply PhraseOverride directly
        for entry in entries {
            if entry.enabled
                && entry.entry_type == GlossaryType::PhraseOverride
                && !entry.source.is_empty()
            {
                // Case-insensitive or sensitive replacement; simple native replace
                current_text = current_text.replace(&entry.source, &entry.target);
            }
        }

        // Mask ProtectedWords to string placeholders e.g. [[GPROT_X]]
        for entry in entries {
            if entry.enabled
                && entry.entry_type == GlossaryType::ProtectedWord
                && !entry.source.is_empty()
            {
                let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(&entry.source))
                    .case_insensitive(true)
                    .build()
                else {
                    continue;
                };
                let mut temp = String::new();
                let mut start = 0;

                for matched in pattern.find_iter(&current_text) {
                    temp.push_str(&current_text[start..matched.start()]);

                    let placeholder = format!("[[GPROT_{}]]", g_counter);
                    // Use target as override if specified, otherwise keep original
                    let override_val = if !entry.target.is_empty() {
                        entry.target.clone()
                    } else {
                        matched.as_str().to_string()
                    };
                    protected_map.insert(placeholder.clone(), override_val);
                    temp.push_str(&placeholder);

                    g_counter += 1;
                    start = matched.end();
                }
                temp.push_str(&current_text[start..]);
                current_text = temp;
            }
        }

        (current_text, protected_map)
    }

    /// Decodes ProtectedWord placeholders back into their mapped target strings.
    pub fn apply_post_override(text: &str, protected_map: &HashMap<String, String>) -> String {
        let mut current_text = text.to_string();
        for (placeholder, original) in protected_map {
            current_text = current_text.replace(placeholder, original);
        }
        current_text
    }

    /// Post-Translation Enforcer: Forcefully apply glossary rules (like CharacterNames)
    /// on the final translated text to ensure 100% delivery even if LLM ignores the system prompt instructions.
    pub fn apply_post_glossary_overrides(text: &str, entries: &[GlossaryEntry]) -> String {
        let mut current_text = text.to_string();

        // Sort active entries by length of source text descending to avoid substring collision (e.g. "Hana" replacing part of "Hanazono")
        let mut active_rules: Vec<GlossaryEntry> = entries
            .iter()
            .filter(|e| e.enabled && !e.source.trim().is_empty() && !e.target.trim().is_empty())
            .filter(|e| {
                e.entry_type == GlossaryType::CharacterName
                    || e.entry_type == GlossaryType::GameTerminology
                    || e.entry_type == GlossaryType::SlangJargon
                    || e.entry_type == GlossaryType::PhraseOverride
            })
            .cloned()
            .collect();

        active_rules.sort_by_key(|entry| std::cmp::Reverse(entry.source.len()));

        for entry in active_rules {
            // Apply case-insensitive replacements in the final translated text
            if let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(&entry.source))
                .case_insensitive(true)
                .build()
            {
                current_text = pattern
                    .replace_all(&current_text, regex::NoExpand(&entry.target))
                    .into_owned();
            }
        }

        current_text
    }
}

#[cfg(test)]
mod machine_glossary_tests {
    use super::*;

    fn name(source: &str, target: &str, priority: i32) -> GlossaryEntry {
        GlossaryEntry {
            enabled: true,
            source: source.into(),
            target: target.into(),
            entry_type: GlossaryType::CharacterName,
            priority,
        }
    }

    #[test]
    fn matches_terms_without_changing_substrings_or_protected_tokens() {
        let entries = vec![
            name("Hana", "ฮานะ", 0),
            name("Hanazono", "ฮานาโซโนะ", 0),
            name("PROT", "ผิด", 9),
        ];
        let input = "HANAZONO meets Hana, Hanako and [[PROT_0]] / [[GPROT_1]]";
        assert_eq!(
            GlossaryEngine::apply_machine_glossary(input, &entries),
            "ฮานาโซโนะ meets ฮานะ, Hanako and [[PROT_0]] / [[GPROT_1]]"
        );
    }

    #[test]
    fn handles_cjk_terms_without_whitespace() {
        assert_eq!(
            GlossaryEngine::apply_machine_glossary("花園さん", &[name("花園", "ฮานาโซโนะ", 0)]),
            "ฮานาโซโนะさん"
        );
    }

    #[test]
    fn unicode_case_mapping_uses_original_byte_offsets() {
        let protected = GlossaryEntry {
            entry_type: GlossaryType::ProtectedWord,
            ..name("Hana", "", 0)
        };
        let (masked, map) = GlossaryEngine::apply_pre_override("İHANA and Hana", &[protected]);
        assert_eq!(masked, "İ[[GPROT_0]] and [[GPROT_1]]");
        assert_eq!(
            GlossaryEngine::apply_post_override(&masked, &map),
            "İHANA and Hana"
        );
        assert_eq!(
            GlossaryEngine::apply_post_glossary_overrides(
                "İHANA and Hana",
                &[name("Hana", "$1", 0)]
            ),
            "İ$1 and $1"
        );
    }
}
