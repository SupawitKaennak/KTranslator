/// Languages PaddleOCR can recognize (PP-OCR multilingual: CJK, Latin, Cyrillic,
/// Arabic, Devanagari, Tamil, Telugu, Kannada, Thai, Greek).
/// Codes are BCP-47 / ISO so translation providers accept them.
pub struct OcrLanguage {
    pub code: &'static str,
    pub name: &'static str,
}

pub const PADDLE_LANGUAGES: &[OcrLanguage] = &[
    OcrLanguage {
        code: "abq",
        name: "Abaza",
    },
    OcrLanguage {
        code: "af",
        name: "Afrikaans",
    },
    OcrLanguage {
        code: "sq",
        name: "Albanian",
    },
    OcrLanguage {
        code: "ang",
        name: "Angika",
    },
    OcrLanguage {
        code: "ar",
        name: "Arabic",
    },
    OcrLanguage {
        code: "av",
        name: "Avar",
    },
    OcrLanguage {
        code: "az",
        name: "Azerbaijani",
    },
    OcrLanguage {
        code: "be",
        name: "Belarusian",
    },
    OcrLanguage {
        code: "bh",
        name: "Bihari",
    },
    OcrLanguage {
        code: "bho",
        name: "Bhojpuri",
    },
    OcrLanguage {
        code: "bs",
        name: "Bosnian",
    },
    OcrLanguage {
        code: "bg",
        name: "Bulgarian",
    },
    OcrLanguage {
        code: "ce",
        name: "Chechen",
    },
    OcrLanguage {
        code: "zh-Hans",
        name: "Chinese Simplified",
    },
    OcrLanguage {
        code: "zh-Hant",
        name: "Chinese Traditional",
    },
    OcrLanguage {
        code: "hr",
        name: "Croatian",
    },
    OcrLanguage {
        code: "cs",
        name: "Czech",
    },
    OcrLanguage {
        code: "da",
        name: "Danish",
    },
    OcrLanguage {
        code: "dar",
        name: "Dargwa",
    },
    OcrLanguage {
        code: "nl",
        name: "Dutch",
    },
    OcrLanguage {
        code: "en",
        name: "English",
    },
    OcrLanguage {
        code: "et",
        name: "Estonian",
    },
    OcrLanguage {
        code: "fr",
        name: "French",
    },
    OcrLanguage {
        code: "de",
        name: "German",
    },
    OcrLanguage {
        code: "el",
        name: "Greek",
    },
    OcrLanguage {
        code: "bgc",
        name: "Haryanvi",
    },
    OcrLanguage {
        code: "hi",
        name: "Hindi",
    },
    OcrLanguage {
        code: "hu",
        name: "Hungarian",
    },
    OcrLanguage {
        code: "is",
        name: "Icelandic",
    },
    OcrLanguage {
        code: "id",
        name: "Indonesian",
    },
    OcrLanguage {
        code: "inh",
        name: "Ingush",
    },
    OcrLanguage {
        code: "ga",
        name: "Irish",
    },
    OcrLanguage {
        code: "it",
        name: "Italian",
    },
    OcrLanguage {
        code: "ja",
        name: "Japanese",
    },
    OcrLanguage {
        code: "kbd",
        name: "Kabardian",
    },
    OcrLanguage {
        code: "kn",
        name: "Kannada",
    },
    OcrLanguage {
        code: "gom",
        name: "Konkani",
    },
    OcrLanguage {
        code: "ko",
        name: "Korean",
    },
    OcrLanguage {
        code: "ku",
        name: "Kurdish",
    },
    OcrLanguage {
        code: "lbe",
        name: "Lak",
    },
    OcrLanguage {
        code: "la",
        name: "Latin",
    },
    OcrLanguage {
        code: "lv",
        name: "Latvian",
    },
    OcrLanguage {
        code: "lez",
        name: "Lezgi",
    },
    OcrLanguage {
        code: "lt",
        name: "Lithuanian",
    },
    OcrLanguage {
        code: "mag",
        name: "Magahi",
    },
    OcrLanguage {
        code: "mai",
        name: "Maithili",
    },
    OcrLanguage {
        code: "ms",
        name: "Malay",
    },
    OcrLanguage {
        code: "mt",
        name: "Maltese",
    },
    OcrLanguage {
        code: "mi",
        name: "Maori",
    },
    OcrLanguage {
        code: "mr",
        name: "Marathi",
    },
    OcrLanguage {
        code: "mn",
        name: "Mongolian",
    },
    OcrLanguage {
        code: "ne",
        name: "Nepali",
    },
    OcrLanguage {
        code: "new",
        name: "Newari",
    },
    OcrLanguage {
        code: "no",
        name: "Norwegian",
    },
    OcrLanguage {
        code: "oc",
        name: "Occitan",
    },
    OcrLanguage {
        code: "fa",
        name: "Persian",
    },
    OcrLanguage {
        code: "pl",
        name: "Polish",
    },
    OcrLanguage {
        code: "pt",
        name: "Portuguese",
    },
    OcrLanguage {
        code: "ro",
        name: "Romanian",
    },
    OcrLanguage {
        code: "ru",
        name: "Russian",
    },
    OcrLanguage {
        code: "sa",
        name: "Sanskrit",
    },
    OcrLanguage {
        code: "sr",
        name: "Serbian",
    },
    OcrLanguage {
        code: "sk",
        name: "Slovak",
    },
    OcrLanguage {
        code: "sl",
        name: "Slovenian",
    },
    OcrLanguage {
        code: "es",
        name: "Spanish",
    },
    OcrLanguage {
        code: "sw",
        name: "Swahili",
    },
    OcrLanguage {
        code: "sv",
        name: "Swedish",
    },
    OcrLanguage {
        code: "tab",
        name: "Tabasaran",
    },
    OcrLanguage {
        code: "tl",
        name: "Tagalog",
    },
    OcrLanguage {
        code: "ta",
        name: "Tamil",
    },
    OcrLanguage {
        code: "te",
        name: "Telugu",
    },
    OcrLanguage {
        code: "th",
        name: "Thai",
    },
    OcrLanguage {
        code: "tr",
        name: "Turkish",
    },
    OcrLanguage {
        code: "uk",
        name: "Ukrainian",
    },
    OcrLanguage {
        code: "ur",
        name: "Urdu",
    },
    OcrLanguage {
        code: "ug",
        name: "Uyghur",
    },
    OcrLanguage {
        code: "uz",
        name: "Uzbek",
    },
    OcrLanguage {
        code: "vi",
        name: "Vietnamese",
    },
    OcrLanguage {
        code: "cy",
        name: "Welsh",
    },
    OcrLanguage {
        code: "ady",
        name: "Adyghe",
    },
];

pub fn english_name(code: &str) -> Option<&'static str> {
    PADDLE_LANGUAGES
        .iter()
        .find(|lang| lang.code.eq_ignore_ascii_case(code))
        .map(|lang| lang.name)
}

pub fn language_label(code: &str) -> String {
    match english_name(code) {
        Some(name) => format!("{name} ({code})"),
        None => code.to_string(),
    }
}
