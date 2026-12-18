use crate::core::{ports::OcrTextLine, types::LanguageTag};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OcrQuality {
    pub score: f32,
    pub is_confident: bool,
    pub meaningful_chars: usize,
}

/// Normalize regional BCP-47 OCR tags (e.g. `en-US`, `ja-JP`, `zh-TW`) into KTranslator's canonical tags.
pub fn normalize_base_tag(tag: &str) -> String {
    let lower = tag.trim().to_ascii_lowercase().replace('_', "-");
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
    c.is_ascii_alphabetic()
        || ('\u{00C0}'..='\u{024F}').contains(&c)
        || ('\u{1E00}'..='\u{1EFF}').contains(&c)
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

/// Convert Whatlang's ISO 639-3 identifiers to provider-friendly BCP-47 tags.
fn whatlang_tag(code: &str) -> Option<&'static str> {
    Some(match code {
        "epo" => "eo",
        "eng" => "en",
        "rus" => "ru",
        "cmn" => "zh-Hans",
        "spa" => "es",
        "por" => "pt",
        "ita" => "it",
        "ben" => "bn",
        "fra" => "fr",
        "deu" => "de",
        "ukr" => "uk",
        "kat" => "ka",
        "ara" => "ar",
        "hin" => "hi",
        "jpn" => "ja",
        "heb" => "he",
        "yid" => "yi",
        "pol" => "pl",
        "amh" => "am",
        "jav" => "jv",
        "kor" => "ko",
        "nob" => "no",
        "dan" => "da",
        "swe" => "sv",
        "fin" => "fi",
        "tur" => "tr",
        "nld" => "nl",
        "hun" => "hu",
        "ces" => "cs",
        "ell" => "el",
        "bul" => "bg",
        "bel" => "be",
        "mar" => "mr",
        "kan" => "kn",
        "ron" => "ro",
        "slv" => "sl",
        "hrv" => "hr",
        "srp" => "sr",
        "mkd" => "mk",
        "lit" => "lt",
        "lav" => "lv",
        "est" => "et",
        "tam" => "ta",
        "vie" => "vi",
        "urd" => "ur",
        "tha" => "th",
        "guj" => "gu",
        "uzb" => "uz",
        "pan" => "pa",
        "aze" => "az",
        "ind" => "id",
        "tel" => "te",
        "pes" => "fa",
        "mal" => "ml",
        "ori" => "or",
        "mya" => "my",
        "nep" => "ne",
        "sin" => "si",
        "khm" => "km",
        "tuk" => "tk",
        "aka" => "ak",
        "zul" => "zu",
        "sna" => "sn",
        "afr" => "af",
        "lat" => "la",
        "slk" => "sk",
        "cat" => "ca",
        "tgl" => "tl",
        "hye" => "hy",
        "cym" => "cy",
        _ => return None,
    })
}

/// Return a source language only when the evidence is reasonably clear.
/// Ambiguous short or mixed-script text is left to the translation provider.
pub fn detect_language(text: &str, engine_hint: Option<&str>) -> Option<LanguageTag> {
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut hangul = 0usize;
    let mut thai = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut latin = 0usize;
    let mut other = 0usize;
    let mut simplified = 0usize;
    let mut traditional = 0usize;

    for c in text.chars() {
        if is_hiragana(c) || is_katakana(c) {
            kana += 1;
        } else if is_han(c) {
            han += 1;
            simplified += usize::from(is_simplified_exclusive_han(c));
            traditional += usize::from(is_traditional_exclusive_han(c));
        } else if is_hangul(c) {
            hangul += 1;
        } else if is_thai_letter(c) {
            thai += 1;
        } else if is_cyrillic(c) {
            cyrillic += 1;
        } else if is_arabic(c) {
            arabic += 1;
        } else if is_latin_letter(c) {
            latin += 1;
        } else if c.is_alphabetic() {
            other += 1;
        }
    }
    let total = kana + han + hangul + thai + cyrillic + arabic + latin + other;
    if total == 0 {
        return None;
    }
    let dominant = |count: usize| count > 0 && count * 100 >= total * 70;
    let hint = engine_hint.map(normalize_base_tag);

    // These scripts distinguish the language reliably when they dominate the text.
    if kana > 0 && dominant(kana + han) {
        return Some(LanguageTag("ja".into()));
    }
    if dominant(hangul) {
        return Some(LanguageTag("ko".into()));
    }
    if dominant(thai) {
        return Some(LanguageTag("th".into()));
    }
    if dominant(cyrillic)
        && text
            .chars()
            .any(|c| matches!(c, 'ї' | 'є' | 'ґ' | 'Ї' | 'Є' | 'Ґ'))
    {
        return Some(LanguageTag("uk".into()));
    }
    if dominant(han) {
        // Kanji-only Japanese and shared Han characters cannot safely be
        // distinguished from Chinese without more context.
        if hint.as_deref() == Some("ja") && simplified == 0 {
            return Some(LanguageTag("ja".into()));
        }
        if simplified > traditional {
            return Some(LanguageTag("zh-Hans".into()));
        }
        if traditional > simplified {
            return Some(LanguageTag("zh-Hant".into()));
        }
        return None;
    }

    // Short fragments and mixed scripts are especially prone to false
    // positives. OCR engine language packs are not proof of the text language.
    if total < 12 || ![cyrillic, arabic, latin, other].into_iter().any(dominant) {
        return None;
    }
    let info = whatlang::detect(text)?;
    if !info.is_reliable() {
        return None;
    }
    whatlang_tag(info.lang().code()).map(|tag| LanguageTag(tag.to_string()))
}

/// A previously successful Windows OCR pack is only a fast-path candidate.
/// If the recognized text clearly points to another language, probe the other packs.
pub fn ocr_pack_matches_text(lines: &[OcrTextLine], engine_tag: &str) -> bool {
    let text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    detect_language(&text, Some(engine_tag)).is_none_or(|detected| {
        normalize_base_tag(detected.as_str()) == normalize_base_tag(engine_tag)
    })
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
    let mut other_letters = 0usize;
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
            } else if c.is_alphabetic() {
                other_letters += 1;
                prev_thai_base = false;
            } else if c.is_ascii_digit() {
                ascii_digits += 1;
                prev_thai_base = false;
            } else if unicode_normalization::char::is_combining_mark(c) {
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
        kana + han + hangul + thai + cyrillic + arabic + other_letters + ascii_digits + latin_total;

    if meaningful_chars == 0 {
        return OcrQuality {
            score: 0.0,
            is_confident: false,
            meaningful_chars: 0,
        };
    }

    let ascii_alnum = (multi_latin_chars + ascii_digits) as f32;
    let joined_text = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let matching_non_latin_script = whatlang::detect_script(&joined_text).filter(|script| {
        *script != whatlang::Script::Latin
            && script
                .langs()
                .iter()
                .any(|language| whatlang_tag(language.code()) == Some(base.as_str()))
    });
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
        _ if matching_non_latin_script.is_some() => {
            let native = other_letters + arabic + cyrillic;
            (native, native as f32 * 2.2 + ascii_alnum * 0.5)
        }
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

    let is_non_latin_pack = matching_non_latin_script.is_some()
        || matches!(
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
    fn uncertain_russian_falls_back_and_distinct_ukrainian_is_detected() {
        let russian = "Привет, как у тебя дела? Я очень рад тебя сегодня видеть!";
        assert_eq!(
            detect_language(russian, None),
            None,
            "A low-confidence result should be left to the provider"
        );
        assert_eq!(
            detect_language("Привіт світ, її мова", None),
            Some(LanguageTag("uk".to_string()))
        );
    }

    #[test]
    fn supported_model_languages_map_to_provider_tags() {
        for language in whatlang::Lang::all() {
            assert!(
                whatlang_tag(language.code()).is_some(),
                "{}",
                language.code()
            );
        }
        assert_eq!(normalize_base_tag("zh_TW"), "zh-Hant");
    }

    #[test]
    fn detects_varied_language_samples() {
        let samples = [
            (
                "en",
                "This is a wonderful day and we are going to explore the city together.",
            ),
            (
                "es",
                "Esta es una historia sobre la familia y las personas que viven en la ciudad.",
            ),
            (
                "fr",
                "Nous allons découvrir ensemble cette belle histoire dans notre ville.",
            ),
            (
                "de",
                "Wir gehen heute zusammen durch die Stadt und besuchen unsere Freunde.",
            ),
            (
                "it",
                "Questa è una storia importante sulla famiglia e sulla vita di ogni giorno.",
            ),
            (
                "pt",
                "Estamos felizes por encontrar nossos amigos e conhecer uma nova cidade.",
            ),
            (
                "nl",
                "Vandaag gaan we samen naar de stad en bezoeken we onze oude vrienden.",
            ),
            (
                "pl",
                "To jest piękna historia o rodzinie i przyjaciołach w naszym mieście.",
            ),
            (
                "tr",
                "Bugün arkadaşlarımızla birlikte şehre gidip güzel yerleri ziyaret edeceğiz.",
            ),
            (
                "id",
                "Hari ini kami akan pergi bersama teman untuk melihat kota yang indah.",
            ),
            (
                "vi",
                "Hôm nay chúng tôi sẽ cùng nhau đi thăm thành phố và gặp bạn bè.",
            ),
            (
                "ar",
                "هذه قصة جميلة عن العائلة والأصدقاء الذين يعيشون في المدينة الكبيرة.",
            ),
            (
                "fa",
                "این داستان زیبایی درباره خانواده و دوستانی است که در شهر زندگی می کنند.",
            ),
            ("hi", "यह एक सुंदर कहानी है जिसमें परिवार और दोस्त शहर में रहते हैं।"),
            (
                "bn",
                "এটি একটি সুন্দর গল্প যেখানে পরিবার এবং বন্ধুরা শহরে বসবাস করে।",
            ),
            (
                "el",
                "Αυτή είναι μια όμορφη ιστορία για την οικογένεια και τους φίλους μας.",
            ),
        ];
        let mut failures = Vec::new();
        let mut identified = 0;
        for (expected, text) in samples {
            let actual = detect_language(text, Some("en-US"));
            match actual.as_ref().map(LanguageTag::as_str) {
                Some(tag) if tag == expected => identified += 1,
                None => {}
                Some(_) => failures.push(format!("{expected}: {actual:?}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        assert!(
            identified >= 12,
            "Only {identified} samples were identified"
        );
    }

    #[test]
    fn ambiguous_text_and_wrong_ocr_hint_do_not_force_a_language() {
        for text in ["OK", "先生", "12345", "مرحبا hello"] {
            assert_eq!(detect_language(text, Some("en-US")), None, "{text}");
        }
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

    #[test]
    fn windows_ocr_quality_recognizes_more_installed_language_scripts() {
        for (lang, text) in [
            ("el", "Αυτή είναι μια όμορφη ιστορία"),
            ("hi", "यह एक सुंदर कहानी है"),
            ("bn", "এটি একটি সুন্দর গল্প"),
            ("fa", "این داستان زیبایی درباره خانواده است"),
        ] {
            let lines = [mk_line(text)];
            let matched = score_ocr_quality(&lines, lang);
            let unrelated = score_ocr_quality(&lines, "en-US");
            assert!(matched.is_confident, "{lang}: {matched:?}");
            assert!(
                matched.score > unrelated.score,
                "{lang}: {matched:?} vs {unrelated:?}"
            );
        }
    }

    #[test]
    fn windows_ocr_fast_path_does_not_lock_to_a_previous_language() {
        let french = [mk_line("C'est une très bonne idée pour vous")];
        assert!(!ocr_pack_matches_text(&french, "en-US"));
        assert!(ocr_pack_matches_text(&french, "fr-FR"));
        assert!(ocr_pack_matches_text(&[mk_line("OK")], "en-US"));
    }
}
