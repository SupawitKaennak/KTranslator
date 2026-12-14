#[cfg(target_os = "windows")]
use windows::Data::Text::WordsSegmenter;
#[cfg(target_os = "windows")]
use windows::core::HSTRING;

/// Adds invisible break opportunities without inserting visible word spaces.
pub fn segment_thai(
    text: &str,
    mode: crate::infrastructure::settings::ThaiSegmentationMode,
) -> String {
    use crate::infrastructure::settings::ThaiSegmentationMode;

    if !text
        .chars()
        .any(|c| (c as u32) >= 0x0E01 && (c as u32) <= 0x0E5B)
    {
        return text.to_string();
    }

    match mode {
        ThaiSegmentationMode::Standard => return text.to_string(),
        ThaiSegmentationMode::SyllableLevel => {
            return syllable_segment_thai(text);
        }
        ThaiSegmentationMode::DictionaryAssisted => {}
    }

    #[cfg(target_os = "windows")]
    {
        let segmenter = WordsSegmenter::CreateWithLanguage(&HSTRING::from("th-TH"));
        if let Ok(segmenter) = segmenter {
            let tokens = segmenter.GetTokens(&HSTRING::from(text));
            if let Ok(tokens) = tokens {
                // The WinRT token list omits punctuation and whitespace. Use
                // UTF-16 positions instead of rebuilding from token text, so
                // punctuation, line breaks and supplementary characters survive.
                let starts: Vec<u32> = tokens
                    .into_iter()
                    .filter_map(|token| {
                        token
                            .SourceTextSegment()
                            .ok()
                            .map(|segment| segment.StartPosition)
                    })
                    .collect();
                return insert_word_boundaries(text, &starts);
            }
        }
    }
    text.to_string()
}

#[cfg(any(target_os = "windows", test))]
fn insert_word_boundaries(text: &str, starts: &[u32]) -> String {
    let boundaries: std::collections::HashSet<u32> = starts.iter().copied().collect();
    let mut out = String::with_capacity(text.len() + starts.len());
    let mut utf16_offset = 0u32;
    let mut previous = None;
    let is_word = |c: char| c.is_alphanumeric() || matches!(c as u32, 0x0E01..=0x0E5B);
    for c in text.chars() {
        if boundaries.contains(&utf16_offset) && previous.is_some_and(is_word) && is_word(c) {
            out.push('\u{200B}');
        }
        out.push(c);
        previous = Some(c);
        utf16_offset += c.len_utf16() as u32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_boundaries_preserve_punctuation_whitespace_and_surrogates() {
        // UTF-16 offsets: emoji 0..2, ก 2, ข 3, comma 4, newline 5, ค 6.
        assert_eq!(
            insert_word_boundaries("😀กข,\nค", &[2, 3, 6]),
            "😀ก\u{200B}ข,\nค"
        );
        assert_eq!(insert_word_boundaries("ก ข!", &[0, 2]), "ก ข!");
    }

    #[test]
    fn standard_preserves_natural_thai_spacing() {
        use crate::infrastructure::settings::ThaiSegmentationMode;
        for text in ["เบริลเซนเซก็อยู่ที่นี่แล้ว", "สวัสดี ครับ!"]
        {
            assert_eq!(segment_thai(text, ThaiSegmentationMode::Standard), text);
        }
    }
}

/// Syllable-level breaks using Thai combining-mark clusters (no dictionary).
fn syllable_segment_thai(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut prev_base = false;
    for c in text.chars() {
        let u = c as u32;
        let is_mark = (0x0E30..=0x0E3A).contains(&u)
            || (0x0E40..=0x0E44).contains(&u)
            || (0x0E47..=0x0E4E).contains(&u);
        let is_base = (0x0E01..=0x0E2E).contains(&u);
        if is_base && prev_base {
            out.push('\u{200B}');
        }
        out.push(c);
        prev_base = is_base && !is_mark;
    }
    out
}
