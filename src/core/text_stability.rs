//! Per-region OCR text stability before translation.

#[derive(Clone, Debug, PartialEq)]
pub struct TextStabilityScope {
    pub rect: crate::core::types::Rect,
    pub display_id: u32,
    pub language_version: u32,
    pub delay_ms: u64,
    pub max_wait_ms: u64,
}

#[derive(Clone, Debug)]
pub struct TextWaitSnapshot {
    pub scope: TextStabilityScope,
    pub state: TextStability,
    pub frame_hash: Option<u64>,
    pub ocr: Option<CachedOcr>,
}

#[derive(Clone, Debug)]
pub struct CachedOcr {
    pub blocks: Vec<crate::core::ports::OcrTextBlock>,
    pub lines: Vec<crate::core::ports::OcrTextLine>,
    pub block_sizes: Vec<usize>,
    pub text: String,
    pub bubbles: Vec<crate::core::ports::OcrTextLine>,
    pub language: Option<crate::core::types::LanguageTag>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextStability {
    pub text: String,
    pub started_ms: Option<u64>,
    pub changed_ms: Option<u64>,
}

impl TextStability {
    /// Update the candidate and return whether it is ready for translation.
    pub fn observe(&mut self, text: &str, now_ms: u64, delay_ms: u64, max_wait_ms: u64) -> bool {
        let text = text.trim();
        if text.is_empty() {
            *self = Self::default();
            return true;
        }
        let started = *self.started_ms.get_or_insert(now_ms);
        if self.changed_ms.is_none() || self.text != text {
            self.text.clear();
            self.text.push_str(text);
            self.changed_ms = Some(now_ms);
        }
        let unchanged_for = now_ms.saturating_sub(self.changed_ms.unwrap_or(now_ms));
        unchanged_for >= delay_ms
            || (max_wait_ms > 0 && now_ms.saturating_sub(started) >= max_wait_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waits_for_latest_typewriter_text() {
        let mut gate = TextStability::default();
        assert!(!gate.observe("Hel", 1000, 500, 3000));
        assert!(!gate.observe("Hello", 1300, 500, 3000));
        assert!(!gate.observe("Hello", 1799, 500, 3000));
        assert!(gate.observe("Hello", 1800, 500, 3000));
    }
    #[test]
    fn maximum_wait_and_empty_text_are_handled() {
        let mut gate = TextStability::default();
        assert!(!gate.observe("a", 1000, 500, 3000));
        assert!(!gate.observe("ab", 3999, 500, 3000));
        assert!(gate.observe("abc", 4000, 500, 3000));
        assert!(gate.observe(" ", 4100, 500, 3000));
        assert_eq!(gate, TextStability::default());
        assert!(!gate.observe("new", 4200, 500, 3000));
    }
    #[test]
    fn zero_maximum_has_no_deadline_and_zero_delay_is_immediate() {
        let mut gate = TextStability::default();
        assert!(!gate.observe("a", 100, 500, 0));
        assert!(!gate.observe("ab", 10_000, 500, 0));
        assert!(gate.observe("ab", 10_500, 500, 0));
        let mut immediate = TextStability::default();
        assert!(immediate.observe("a", 100, 0, 0));
    }
}
