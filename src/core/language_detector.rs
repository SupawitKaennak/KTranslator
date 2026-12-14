use crate::core::{ports::OcrTextLine, types::LanguageTag};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OcrQuality {
    pub score: f32,
    pub is_confident: bool,
    pub meaningful_chars: usize,
}

/// Normalize regional BCP-47 OCR tags (e.g. `en-US`, `ja-JP`, `zh-TW`) into KTranslator's canonical tags.
pub fn normalize_base_tag(tag: &str) -> String {
    let lower = tag.trim().to_ascii_lowercase();
    if lower.starts_with("zh-hant")
        || lower.starts_with("zh-tw")
        || lower.starts_with("zh-hk")
        || lower.starts_with("zh-mo")
    {
        return "zh-Hant".to_string();
    }
    if lower.starts_with("zh") {
        return "zh-Hans".to_string();
    }
    let primary = lower.split(['-', '_']).next().unwrap_or(lower.as_str());
    match primary {
        "ja" | "jpn" => "ja".to_string(),
        "ko" | "kor" => "ko".to_string(),
        "th" | "tha" => "th".to_string(),
        "en" | "eng" => "en".to_string(),
        "fr" => "fr".to_string(),
        "de" => "de".to_string(),
        "es" => "es".to_string(),
        "it" => "it".to_string(),
        "pt" => "pt".to_string(),
        "ru" => "ru".to_string(),
        "uk" => "uk".to_string(),
        "bg" => "bg".to_string(),
        "sr" => "sr".to_string(),
        "hr" => "hr".to_string(),
        "sw" => "sw".to_string(),
        "af" => "af".to_string(),
        "ar" => "ar".to_string(),
        "vi" => "vi".to_string(),
        "id" => "id".to_string(),
        "hi" => "hi".to_string(),
        other => other.to_string(),
    }
}

fn is_hiragana(c: char) -> bool {
    ('\u{3040}'..='\u{309F}').contains(&c)
}

fn is_katakana(c: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&c) || ('\u{FF66}'..='\u{FF9F}').contains(&c)
}

fn is_han(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c)
}

fn is_hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7AF}').contains(&c)
        || ('\u{1100}'..='\u{11FF}').contains(&c)
        || ('\u{3130}'..='\u{318F}').contains(&c)
}

fn is_thai_letter(c: char) -> bool {
    ('\u{0E01}'..='\u{0E3A}').contains(&c) || ('\u{0E40}'..='\u{0E4E}').contains(&c)
}

fn is_thai_vowel_or_tone(c: char) -> bool {
    matches!(
        c,
        '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}'
    )
}

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(&c)
}

fn is_simplified_exclusive_han(c: char) -> bool {
    matches!(
        c,
        '这' | '个'
            | '们'
            | '来'
            | '说'
            | '会'
            | '没'
            | '学'
            | '车'
            | '东'
            | '发'
            | '为'
            | '对'
            | '里'
            | '从'
            | '时'
            | '过'
            | '还'
            | '欢'
            | '开'
            | '戏'
            | '请'
            | '见'
            | '长'
            | '门'
            | '问'
            | '间'
            | '关'
            | '电'
            | '话'
            | '机'
            | '无'
            | '头'
            | '买'
            | '卖'
            | '书'
            | '写'
            | '认'
            | '识'
            | '觉'
            | '让'
            | '给'
            | '找'
            | '进'
            | '边'
            | '点'
            | '样'
            | '种'
    )
}

fn is_traditional_exclusive_han(c: char) -> bool {
    matches!(
        c,
        '這' | '個'
            | '們'
            | '來'
            | '說'
            | '會'
            | '沒'
            | '學'
            | '車'
            | '東'
            | '發'
            | '為'
            | '對'
            | '裡'
            | '從'
            | '時'
            | '過'
            | '還'
            | '歡'
            | '開'
            | '戲'
            | '請'
            | '見'
            | '長'
            | '門'
            | '問'
            | '間'
            | '關'
            | '電'
            | '話'
            | '機'
            | '無'
            | '頭'
            | '買'
            | '賣'
            | '書'
            | '寫'
            | '認'
            | '識'
            | '覺'
            | '讓'
            | '給'
            | '進'
            | '邊'
            | '點'
            | '樣'
            | '種'
    )
}

fn detect_latin_language(text: &str) -> Option<&'static str> {
    let mut scores: [(&str, f32); 6] = [
        ("en", 0.0),
        ("de", 0.0),
        ("fr", 0.0),
        ("es", 0.0),
        ("it", 0.0),
        ("pt", 0.0),
    ];

    let lower = text.to_lowercase();
    for ch in lower.chars() {
        match ch {
            'ß' => scores[1].1 += 4.0,
            'ä' | 'ö' | 'ü' => scores[1].1 += 1.5,
            'ç' | 'œ' | 'ê' | 'î' | 'ô' | 'û' => scores[2].1 += 1.5,
            'à' | 'é' | 'è' => {
                scores[2].1 += 1.0;
                scores[4].1 += 0.6;
            }
            'ñ' | '¿' | '¡' => scores[3].1 += 4.0,
            'ã' | 'õ' => scores[5].1 += 4.0,
            _ => {}
        }
    }

    const EN_STOP: &[&str] = &[
        "the", "and", "is", "are", "was", "you", "that", "this", "for", "with", "have", "not",
        "but", "from", "can", "will", "press", "button", "continue", "game", "start",
    ];
    const DE_STOP: &[&str] = &[
        "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "mit", "ich", "sie", "für",
        "mich", "sind", "auf", "zu",
    ];
    const FR_STOP: &[&str] = &[
        "le", "la", "les", "des", "est", "une", "dans", "pour", "que", "pas", "qui", "avec",
        "vous", "très", "bonne", "nous",
    ];
    const ES_STOP: &[&str] = &[
        "el", "la", "los", "las", "que", "en", "por", "para", "con", "una", "no", "es", "su",
        "del", "como", "más",
    ];
    const IT_STOP: &[&str] = &[
        "il", "lo", "gli", "che", "non", "per", "con", "una", "sono", "della", "del", "nel",
        "anche", "come",
    ];
    const PT_STOP: &[&str] = &[
        "os", "as", "não", "que", "para", "com", "uma", "por", "do", "da", "em", "um", "mais",
        "como",
    ];

    for word in lower.split(|c: char| !is_latin_letter(c)) {
        if word.is_empty() {
            continue;
        }
        if EN_STOP.contains(&word) {
            scores[0].1 += 2.0;
        }
        if DE_STOP.contains(&word) {
            scores[1].1 += 2.0;
        }
        if FR_STOP.contains(&word) {
            scores[2].1 += 2.0;
        }
        if ES_STOP.contains(&word) {
            scores[3].1 += 2.0;
        }
        if IT_STOP.contains(&word) {
            scores[4].1 += 2.0;
        }
        if PT_STOP.contains(&word) {
            scores[5].1 += 2.0;
        }
    }

    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (best_lang, best_score) = scores[0];
    let second_score = scores[1].1;
    if best_score >= 2.0 && best_score > second_score {
        Some(best_lang)
    } else {
        None
    }
}

/// Detect the primary source language from OCR text using Unicode script distribution and stopword scoring.
pub fn detect_language(text: &str, engine_hint: Option<&str>) -> Option<LanguageTag> {
    let mut hiragana = 0usize;
    let mut katakana = 0usize;
    let mut han = 0usize;
    let mut hangul = 0usize;
    let mut thai = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut latin = 0usize;

    let mut simp_han = 0usize;
    let mut trad_han = 0usize;
    let mut has_ukrainian = false;
    let mut has_serbian = false;

    for c in text.chars() {
        if is_hiragana(c) {
            hiragana += 1;
        } else if is_katakana(c) {
            katakana += 1;
        } else if is_han(c) {
            han += 1;
            if is_simplified_exclusive_han(c) {
                simp_han += 1;
            } else if is_traditional_exclusive_han(c) {
                trad_han += 1;
            }
        } else if is_hangul(c) {
            hangul += 1;
        } else if is_thai_letter(c) {
            thai += 1;
        } else if is_cyrillic(c) {
            cyrillic += 1;
            if matches!(c, 'і' | 'ї' | 'є' | 'ґ' | 'І' | 'Ї' | 'Є' | 'Ґ') {
                has_ukrainian = true;
            } else if matches!(
                c,
                'ђ' | 'ј' | 'љ' | 'њ' | 'ћ' | 'џ' | 'Ђ' | 'Ј' | 'Љ' | 'Њ' | 'Ћ' | 'Џ'
            ) {
                has_serbian = true;
            }
        } else if is_arabic(c) {
            arabic += 1;
        } else if is_latin_letter(c) {
            latin += 1;
        }
    }

    let total_letters = hiragana + katakana + han + hangul + thai + cyrillic + arabic + latin;
    if total_letters == 0 {
        return None;
    }

    let hint_base = engine_hint.map(normalize_base_tag);

    let kana = hiragana + katakana;
    if kana > 0 && (kana + han) >= hangul.max(thai) {
        return Some(LanguageTag("ja".to_string()));
    }
    if hangul > 0 && hangul >= thai && hangul >= kana {
        return Some(LanguageTag("ko".to_string()));
    }
    if thai > 0 && thai >= hangul {
        return Some(LanguageTag("th".to_string()));
    }
    if arabic > 0 && arabic >= latin {
        return Some(LanguageTag("ar".to_string()));
    }
    if cyrillic > 0 && cyrillic >= latin {
        let code = if has_ukrainian {
            "uk"
        } else if has_serbian {
            "sr"
        } else {
            match hint_base.as_deref() {
                Some("uk") => "uk",
                Some("bg") => "bg",
                Some("sr") => "sr",
                _ => "ru",
            }
        };
        return Some(LanguageTag(code.to_string()));
    }
    if han > 0 {
        // Pure Kanji/Hanzi without Kana: respect Japanese hint unless Simplified-only Chinese glyphs appear.
        if hint_base.as_deref() == Some("ja") && simp_han == 0 {
            return Some(LanguageTag("ja".to_string()));
        }
        if trad_han > simp_han || (trad_han == simp_han && hint_base.as_deref() == Some("zh-Hant"))
        {
            return Some(LanguageTag("zh-Hant".to_string()));
        }
        return Some(LanguageTag("zh-Hans".to_string()));
    }
    if latin > 0 {
        if let Some(detected) = detect_latin_language(text) {
            return Some(LanguageTag(detected.to_string()));
        }
    }

    None
}

/// Score OCR lines relative to the OCR engine language pack that produced them.
/// Used to reject mojibake from mismatched Windows OCR packs during multi-language probing.
pub fn score_ocr_quality(lines: &[OcrTextLine], engine_tag: &str) -> OcrQuality {
    let base = normalize_base_tag(engine_tag);
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut hangul = 0usize;
    let mut thai = 0usize;
    let mut stray_thai_marks = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut ascii_digits = 0usize;
    let mut multi_latin_chars = 0usize;
    let mut multi_latin_words = 0usize;
    let mut single_latin_fragments = 0usize;
    let mut symbol_noise = 0usize;

    for line in lines {
        let mut prev_thai_base = false;
        let mut in_word_len = 0usize;
        let mut word_has_vowel = false;

        let flush_word = |len: &mut usize,
                          has_vowel: &mut bool,
                          multi_chars: &mut usize,
                          multi_words: &mut usize,
                          single_frags: &mut usize| {
            if *len >= 2 && (*has_vowel || *len >= 3) {
                *multi_chars += *len;
                *multi_words += 1;
            } else if *len == 1 {
                *single_frags += 1;
            } else if *len == 2 {
                *multi_chars += 1;
            }
            *len = 0;
            *has_vowel = false;
        };

        for c in line.text.chars() {
            if is_latin_letter(c) {
                in_word_len += 1;
                let lc = c.to_ascii_lowercase();
                if matches!(lc, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
                    || ('\u{00C0}'..='\u{024F}').contains(&c)
                {
                    word_has_vowel = true;
                }
                prev_thai_base = false;
                continue;
            }

            flush_word(
                &mut in_word_len,
                &mut word_has_vowel,
                &mut multi_latin_chars,
                &mut multi_latin_words,
                &mut single_latin_fragments,
            );

            if is_hiragana(c) || is_katakana(c) {
                kana += 1;
                prev_thai_base = false;
            } else if is_han(c) {
                han += 1;
                prev_thai_base = false;
            } else if is_hangul(c) {
                hangul += 1;
                prev_thai_base = false;
            } else if is_thai_letter(c) {
                if is_thai_vowel_or_tone(c) && !prev_thai_base {
                    stray_thai_marks += 1;
                } else {
                    thai += 1;
                }
                prev_thai_base = true;
            } else if is_cyrillic(c) {
                cyrillic += 1;
                prev_thai_base = false;
            } else if is_arabic(c) {
                arabic += 1;
                prev_thai_base = false;
            } else if c.is_ascii_digit() {
                ascii_digits += 1;
                prev_thai_base = false;
            } else if !c.is_whitespace()
                && !matches!(
                    c,
                    '.' | ',' | '!' | '?' | '。' | '、' | '！' | '？' | ':' | '-' | '…'
                )
            {
                symbol_noise += 1;
                prev_thai_base = false;
            } else {
                prev_thai_base = false;
            }
        }

        flush_word(
            &mut in_word_len,
            &mut word_has_vowel,
            &mut multi_latin_chars,
            &mut multi_latin_words,
            &mut single_latin_fragments,
        );
    }

    let latin_total = multi_latin_chars + single_latin_fragments;
    let meaningful_chars =
        kana + han + hangul + thai + cyrillic + arabic + ascii_digits + latin_total;

    if meaningful_chars == 0 {
        return OcrQuality {
            score: 0.0,
            is_confident: false,
            meaningful_chars: 0,
        };
    }

    let ascii_alnum = (multi_latin_chars + ascii_digits) as f32;
    let (native_chars, base_score) = match base.as_str() {
        "ja" => (
            kana + han,
            (kana as f32 * 2.5) + (han as f32 * 1.5) + (ascii_alnum * 0.5),
        ),
        "zh-Hans" | "zh-Hant" => {
            let mut s = (han as f32 * 2.0) + (ascii_alnum * 0.5) - (kana as f32 * 1.5);
            if base == "zh-Hans" {
                let simp: usize = lines
                    .iter()
                    .flat_map(|l| l.text.chars())
                    .filter(|&c| is_simplified_exclusive_han(c))
                    .count();
                s += simp as f32 * 1.0;
            } else {
                let trad: usize = lines
                    .iter()
                    .flat_map(|l| l.text.chars())
                    .filter(|&c| is_traditional_exclusive_han(c))
                    .count();
                s += trad as f32 * 1.0;
            }
            (han, s)
        }
        "ko" => (
            hangul,
            (hangul as f32 * 2.5) + (han as f32 * 0.5) + (ascii_alnum * 0.5),
        ),
        "th" => (
            thai,
            (thai as f32 * 2.2) + (ascii_alnum * 0.5) - (stray_thai_marks as f32 * 2.0),
        ),
        "ru" | "uk" | "bg" | "sr" => (cyrillic, (cyrillic as f32 * 2.2) + (ascii_alnum * 0.5)),
        "ar" => (arabic, (arabic as f32 * 2.2) + (ascii_alnum * 0.5)),
        _ => (
            multi_latin_chars + ascii_digits,
            (multi_latin_chars as f32 * 1.5)
                + (multi_latin_words as f32 * 1.5)
                + (ascii_digits as f32 * 0.8),
        ),
    };

    let penalty = (symbol_noise as f32 * 1.5) + (single_latin_fragments as f32 * 1.5);
    let score = (base_score - penalty).max(0.0);
    let noise_total = symbol_noise + single_latin_fragments + stray_thai_marks;

    let is_non_latin_pack = matches!(
        base.as_str(),
        "ja" | "zh-Hans" | "zh-Hant" | "ko" | "th" | "ru" | "uk" | "bg" | "sr" | "ar"
    );

    let is_confident = if is_non_latin_pack {
        native_chars >= 1 && noise_total * 2 <= meaningful_chars && score >= 2.0
    } else {
        (multi_latin_words >= 1 || ascii_digits >= 2)
            && multi_latin_chars + ascii_digits >= 2
            && noise_total * 2 <= meaningful_chars
            && score >= 2.5
    };

    OcrQuality {
        score,
        is_confident,
        meaningful_chars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(text: &str) -> OcrTextLine {
        OcrTextLine {
            text: text.to_string(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 20.0,
            quad: None,
            bubble_idx: None,
        }
    }

    #[test]
    fn detects_japanese_with_kana_and_kanji() {
        let detected = detect_language("今日の世界はすごいですね", None);
        assert_eq!(detected, Some(LanguageTag("ja".to_string())));
    }

    #[test]
    fn detects_korean_hangul() {
        let detected = detect_language("안녕하세요 세계", None);
        assert_eq!(detected, Some(LanguageTag("ko".to_string())));
    }

    #[test]
    fn detects_thai() {
        let detected = detect_language("สวัสดีครับ ยินดีต้อนรับ", None);
        assert_eq!(detected, Some(LanguageTag("th".to_string())));
    }

    #[test]
    fn detects_simplified_vs_traditional_chinese() {
        assert_eq!(
            detect_language("欢迎来到这个新世界，请开始游戏", None),
            Some(LanguageTag("zh-Hans".to_string()))
        );
        assert_eq!(
            detect_language("歡迎來到這個新世界，請開始遊戲", None),
            Some(LanguageTag("zh-Hant".to_string()))
        );
    }

    #[test]
    fn detects_russian_vs_ukrainian() {
        assert_eq!(
            detect_language("Привет мир, как дела?", None),
            Some(LanguageTag("ru".to_string()))
        );
        assert_eq!(
            detect_language("Привіт світ, її мова", None),
            Some(LanguageTag("uk".to_string()))
        );
    }

    #[test]
    fn detects_latin_languages_without_forcing_short_ambiguous_words() {
        assert_eq!(
            detect_language(
                "You can press the button and continue the game",
                Some("en-us")
            ),
            Some(LanguageTag("en".to_string()))
        );
        assert_eq!(
            detect_language("Das ist nicht möglich für mich", Some("en-us")),
            Some(LanguageTag("de".to_string()))
        );
        assert_eq!(
            detect_language("C'est une très bonne idée pour vous", Some("en-us")),
            Some(LanguageTag("fr".to_string()))
        );
        // Single short Latin token with no stopwords should stay None so translator auto-detects.
        assert_eq!(detect_language("OK", Some("en-us")), None);
    }

    #[test]
    fn score_ocr_quality_prefers_matching_native_script_over_mojibake() {
        let ja_real = [mk_line("こんにちは、冒険者さん！")];
        let en_mojibake = [mk_line("| c . / \" _")];

        let q_ja = score_ocr_quality(&ja_real, "ja");
        let q_en_bad = score_ocr_quality(&en_mojibake, "en-us");

        assert!(q_ja.is_confident);
        assert!(!q_en_bad.is_confident);
        assert!(q_ja.score > q_en_bad.score);

        // Pure ASCII read by `ja` engine should not claim native Japanese confidence,
        // allowing probe fallback to English pack.
        let en_text = [mk_line("Press Start to Continue")];
        let q_ja_ascii = score_ocr_quality(&en_text, "ja");
        let q_en_good = score_ocr_quality(&en_text, "en-us");
        assert!(!q_ja_ascii.is_confident);
        assert!(q_en_good.is_confident);
        assert!(q_en_good.score > q_ja_ascii.score);
    }
}
