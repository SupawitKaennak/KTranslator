use crate::core::ports::TranslationHistory;

/// Connects the application-wide history journal and background recorder to the pipeline.
pub struct SharedTranslationHistory;

impl TranslationHistory for SharedTranslationHistory {
    fn recording_token(&self) -> Option<u64> {
        super::history_recorder::recording_token()
    }

    fn approved(
        &self,
        source_lang: &str,
        target_lang: &str,
        sources: &[&str],
    ) -> Option<Vec<Option<String>>> {
        let history = super::translation_history::shared().ok()?.lock();
        Some(
            sources
                .iter()
                .map(|source| history.approved(source_lang, target_lang, source))
                .collect(),
        )
    }

    fn record(
        &self,
        token: Option<u64>,
        source_lang: &str,
        target_lang: &str,
        pairs: &[(&str, &str)],
        notify: Box<dyn FnOnce() + Send>,
    ) -> anyhow::Result<()> {
        super::history_recorder::record(token, source_lang, target_lang, pairs, notify)
    }
}
