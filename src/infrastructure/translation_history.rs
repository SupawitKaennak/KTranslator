//! Persistent, reviewed translations. New records append to the journal;
//! deleting entries atomically rewrites it without the removed records.
use anyhow::{Context, Result, bail};
#[cfg(not(test))]
use directories::ProjectDirs;
use indexmap::IndexMap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key(String, String, String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub source_lang: String,
    pub target_lang: String,
    pub source: String,
    pub translation: String,
    pub approved: bool,
}

impl HistoryEntry {
    fn key(&self) -> Key {
        Key(
            self.source_lang.to_ascii_lowercase(),
            self.target_lang.to_ascii_lowercase(),
            self.source.trim().to_owned(),
        )
    }
    fn valid(&self) -> bool {
        !self.source_lang.trim().is_empty()
            && !self.target_lang.trim().is_empty()
            && !self.source.trim().is_empty()
            && !self.translation.trim().is_empty()
    }
}

pub struct History {
    path: PathBuf,
    entries: IndexMap<Key, HistoryEntry>,
    write_error: Option<String>,
    suppressed: HashSet<Key>,
}

impl History {
    fn open(path: PathBuf) -> Result<Self> {
        let mut entries = IndexMap::new();
        if path.exists() {
            let mut file = fs::File::open(&path).context("Cannot open translation history")?;
            if file.metadata()?.len() > 0 {
                file.seek(SeekFrom::End(-1))?;
                let mut last = [0];
                file.read_exact(&mut last)?;
                if last[0] != b'\n' {
                    bail!("Translation history has an incomplete final record");
                }
                file.rewind()?;
            }
            for (number, line) in BufReader::new(file).lines().enumerate() {
                let line = line.context("Cannot read translation history")?;
                if line.trim().is_empty() {
                    continue;
                }
                let entry: HistoryEntry = serde_json::from_str(&line).with_context(|| {
                    format!("Invalid translation history at line {}", number + 1)
                })?;
                if !entry.valid() {
                    bail!("Incomplete translation history at line {}", number + 1);
                }
                entries.insert(entry.key(), entry);
            }
        }
        Ok(Self {
            path,
            entries,
            write_error: None,
            suppressed: HashSet::new(),
        })
    }

    fn append(&mut self, entries: &[HistoryEntry]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        if let Some(error) = &self.write_error {
            bail!("History writing is paused: {error}");
        }
        let mut bytes = Vec::new();
        for entry in entries {
            serde_json::to_writer(&mut bytes, entry)?;
            bytes.push(b'\n');
        }
        let result = (|| -> Result<()> {
            let parent = self.path.parent().context("History path has no parent")?;
            fs::create_dir_all(parent).context("Cannot create history folder")?;
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .context("Cannot open translation history for writing")?;
            file.write_all(&bytes)
                .context("Cannot write translation history")?;
            file.flush().context("Cannot flush translation history")?;
            Ok(())
        })();
        if let Err(error) = result {
            let detail = format!("Cannot write translation history: {error}");
            self.write_error = Some(detail.clone());
            bail!(detail);
        }
        for entry in entries {
            self.entries.insert(entry.key(), entry.clone());
        }
        Ok(())
    }

    pub fn record(
        &mut self,
        source_lang: &str,
        target_lang: &str,
        pairs: &[(&str, &str)],
    ) -> Result<()> {
        if source_lang.is_empty() || target_lang.is_empty() {
            return Ok(());
        }
        let mut pending = IndexMap::new();
        for (source, translation) in pairs {
            let entry = HistoryEntry {
                source_lang: source_lang.to_ascii_lowercase(),
                target_lang: target_lang.to_ascii_lowercase(),
                source: source.trim().into(),
                translation: translation.trim().into(),
                approved: false,
            };
            let key = entry.key();
            if entry.valid() && !self.entries.contains_key(&key) && !self.suppressed.contains(&key)
            {
                pending.entry(key).or_insert(entry);
            }
        }
        self.append(&pending.into_values().collect::<Vec<_>>())
    }

    pub fn approved(&self, source_lang: &str, target_lang: &str, source: &str) -> Option<String> {
        let key = Key(
            source_lang.to_ascii_lowercase(),
            target_lang.to_ascii_lowercase(),
            source.trim().to_owned(),
        );
        self.entries
            .get(&key)
            .filter(|entry| entry.approved)
            .map(|entry| entry.translation.clone())
    }

    pub fn review(
        &mut self,
        original: &HistoryEntry,
        translation: &str,
        approved: bool,
    ) -> Result<()> {
        let Some(existing) = self.entries.get(&original.key()) else {
            bail!("History entry no longer exists");
        };
        if translation.trim().is_empty() {
            bail!("Translation cannot be empty");
        }
        let mut updated = existing.clone();
        updated.translation = translation.trim().into();
        updated.approved = approved;
        if *existing != updated {
            self.append(&[updated])?;
        }
        Ok(())
    }

    /// Approve pending entries together, preserving edits supplied by the UI.
    /// Validate the entire batch before writing anything to the journal.
    pub fn approve_many(&mut self, reviews: &[(HistoryEntry, String)]) -> Result<usize> {
        let mut updates = IndexMap::new();
        for (original, translation) in reviews {
            let Some(existing) = self.entries.get(&original.key()) else {
                bail!("History entry no longer exists");
            };
            if existing.approved {
                continue;
            }
            if translation.trim().is_empty() {
                bail!("Cannot approve an empty translation");
            }
            let mut updated = existing.clone();
            updated.translation = translation.trim().to_owned();
            updated.approved = true;
            updates.insert(updated.key(), updated);
        }
        let count = updates.len();
        self.append(&updates.into_values().collect::<Vec<_>>())?;
        Ok(count)
    }

    fn matches_search(entry: &HistoryEntry, query: &str) -> bool {
        query.is_empty()
            || entry.source.to_lowercase().contains(query)
            || entry.translation.to_lowercase().contains(query)
    }

    pub fn pending_count(&self, search: &str) -> usize {
        let query = search.trim().to_lowercase();
        self.entries
            .values()
            .filter(|entry| !entry.approved && Self::matches_search(entry, &query))
            .count()
    }

    pub fn recent_filtered(
        &self,
        search: &str,
        limit: usize,
        pending_only: bool,
    ) -> Vec<HistoryEntry> {
        let query = search.trim().to_lowercase();
        self.entries
            .values()
            .rev()
            .filter(|entry| {
                (!pending_only || !entry.approved) && Self::matches_search(entry, &query)
            })
            .take(limit)
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub fn recent(&self, search: &str, limit: usize) -> Vec<HistoryEntry> {
        self.recent_filtered(search, limit, false)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn error(&self) -> Option<&str> {
        self.write_error.as_deref()
    }
    pub fn snapshot(&self) -> Vec<HistoryEntry> {
        self.entries.values().cloned().collect()
    }

    /// Rewrite the journal atomically so deleted entries and earlier versions
    /// do not reappear when history is loaded again.
    pub fn remove_many(&mut self, entries: &[HistoryEntry]) -> Result<usize> {
        if let Some(error) = &self.write_error {
            bail!("History writing is paused: {error}");
        }
        let keys: HashSet<_> = entries
            .iter()
            .map(HistoryEntry::key)
            .filter(|key| self.entries.contains_key(key))
            .collect();
        if keys.is_empty() {
            return Ok(0);
        }
        let parent = self.path.parent().context("History path has no parent")?;
        fs::create_dir_all(parent).context("Cannot create history folder")?;
        let mut file = tempfile::NamedTempFile::new_in(parent)
            .context("Cannot create temporary history file")?;
        for (key, entry) in &self.entries {
            if !keys.contains(key) {
                serde_json::to_writer(&mut file, entry).context("Cannot write history")?;
                file.write_all(b"\n").context("Cannot write history")?;
            }
        }
        file.flush().context("Cannot flush history")?;
        file.persist(&self.path)
            .map_err(|error| error.error)
            .context("Cannot replace history")?;
        self.entries.retain(|key, _| !keys.contains(key));
        let count = keys.len();
        // A still-visible OCR region may be processed again immediately. Do not
        // re-add discarded text until the next app session or an explicit import.
        self.suppressed.extend(keys);
        Ok(count)
    }

    pub fn import(&mut self, entries: Vec<HistoryEntry>) -> Result<(usize, usize)> {
        let mut additions = IndexMap::new();
        let mut skipped = 0;
        for entry in entries {
            if !entry.valid() {
                bail!("Imported history contains an incomplete entry");
            }
            let key = entry.key();
            if self.entries.contains_key(&key) || additions.contains_key(&key) {
                skipped += 1;
            } else {
                additions.insert(key, entry);
            }
        }
        let added = additions.len();
        let additions: Vec<_> = additions.into_values().collect();
        self.append(&additions)?;
        for entry in additions {
            self.suppressed.remove(&entry.key());
        }
        Ok((added, skipped))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryBackup {
    format: String,
    version: u32,
    entries: Vec<HistoryEntry>,
}

const BACKUP_LIMIT: u64 = 16 * 1024 * 1024;

pub fn export_backup(path: &Path, entries: Vec<HistoryEntry>) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(&HistoryBackup {
        format: "ktranslator-history".into(),
        version: 1,
        entries,
    })?;
    if bytes.len() as u64 > BACKUP_LIMIT {
        bail!("History backup exceeds 16 MB");
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&bytes)?;
    file.flush()?;
    file.persist(path)
        .map_err(|error| error.error)
        .context("Cannot save history backup")?;
    Ok(())
}

pub fn read_backup(path: &Path) -> Result<Vec<HistoryEntry>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(BACKUP_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > BACKUP_LIMIT {
        bail!("History backup exceeds 16 MB");
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let backup: HistoryBackup = serde_json::from_slice(bytes).context("Invalid history backup")?;
    if backup.format != "ktranslator-history" || backup.version != 1 {
        bail!("Unsupported history backup format or version");
    }
    if backup.entries.iter().any(|entry| !entry.valid()) {
        bail!("History backup has an incomplete entry");
    }
    Ok(backup.entries)
}

static HISTORY: OnceLock<std::result::Result<Mutex<History>, String>> = OnceLock::new();

#[cfg(not(test))]
fn history_path() -> Result<PathBuf> {
    let dirs = ProjectDirs::from("com", "ktranslator", "ktranslator")
        .context("Cannot locate application data directory")?;
    Ok(dirs.data_local_dir().join("translation-history.jsonl"))
}

#[cfg(test)]
fn history_path() -> Result<PathBuf> {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    Ok(DIR
        .get_or_init(|| tempfile::tempdir().expect("create isolated test history"))
        .path()
        .join("history.jsonl"))
}

pub fn shared() -> std::result::Result<&'static Mutex<History>, &'static str> {
    match HISTORY.get_or_init(|| {
        history_path()
            .and_then(History::open)
            .map(Mutex::new)
            .map_err(|e| format!("{e:#}"))
    }) {
        Ok(history) => Ok(history),
        Err(error) => Err(error.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_deduplicates_and_only_reuses_reviewed_per_language() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let mut h = History::open(path.clone()).unwrap();
        h.record("en", "th", &[("Hello", "สวัสดี"), ("Hello", "อื่น")])
            .unwrap();
        h.record("en", "th", &[("Hello", "ผิด")]).unwrap();
        h.record("en", "ja", &[("Hello", "こんにちは")]).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h.approved("en", "th", "Hello"), None);
        let entry = h.recent("สวัสดี", 10).pop().unwrap();
        h.review(&entry, "หวัดดี", true).unwrap();
        let reopened = History::open(path).unwrap();
        assert_eq!(
            reopened.approved("en", "th", "Hello").as_deref(),
            Some("หวัดดี")
        );
        assert_eq!(reopened.approved("en", "ja", "Hello"), None);
        assert_eq!(reopened.approved("en", "th", "hello"), None);
    }

    #[test]
    fn broken_journal_does_not_get_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        fs::write(&path, "invalid json\n").unwrap();
        assert!(History::open(path.clone()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "invalid json\n");
    }

    #[test]
    fn history_backup_restores_approval_and_keeps_existing_records() {
        let dir = tempfile::tempdir().unwrap();
        let mut original = History::open(dir.path().join("original.jsonl")).unwrap();
        original
            .record("en", "th", &[("Hello", "สวัสดี"), ("Goodbye", "ลาก่อน")])
            .unwrap();
        let approved = original.recent("Hello", 1).pop().unwrap();
        original.review(&approved, "หวัดดี", true).unwrap();
        let backup = dir.path().join("backup.json");
        export_backup(&backup, original.snapshot()).unwrap();
        let mut restored = History::open(dir.path().join("restored.jsonl")).unwrap();
        restored.record("en", "th", &[("Goodbye", "เดิม")]).unwrap();
        assert_eq!(
            restored.import(read_backup(&backup).unwrap()).unwrap(),
            (1, 1)
        );
        assert_eq!(
            restored.approved("en", "th", "Hello").as_deref(),
            Some("หวัดดี")
        );
        assert_eq!(restored.recent("Goodbye", 1)[0].translation, "เดิม");
        fs::write(
            &backup,
            "{\"format\":\"wrong\",\"version\":1,\"entries\":[]}",
        )
        .unwrap();
        assert!(read_backup(&backup).is_err());
    }

    #[test]
    fn incomplete_final_journal_record_is_not_appended_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        fs::write(&path, "{}").unwrap();
        assert!(History::open(path.clone()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "{}");
    }

    #[test]
    fn batch_approval_respects_filter_edits_and_rejects_empty_without_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let mut h = History::open(path.clone()).unwrap();
        h.record(
            "en",
            "th",
            &[("cat", "แมว"), ("cat food", "อาหารแมว"), ("dog", "หมา")],
        )
        .unwrap();
        assert_eq!(h.pending_count("cat"), 2);
        let matching = h.recent_filtered("cat", 50, true);
        let invalid = vec![
            (matching[0].clone(), "แก้ไข".to_string()),
            (matching[1].clone(), " ".to_string()),
        ];
        assert!(h.approve_many(&invalid).is_err());
        assert_eq!(h.pending_count("cat"), 2);
        let reviews: Vec<_> = matching
            .into_iter()
            .map(|entry| {
                let translation = if entry.source == "cat" {
                    "แมวน้อย".into()
                } else {
                    entry.translation.clone()
                };
                (entry, translation)
            })
            .collect();
        assert_eq!(h.approve_many(&reviews).unwrap(), 2);
        let reopened = History::open(path).unwrap();
        assert_eq!(
            reopened.approved("en", "th", "cat").as_deref(),
            Some("แมวน้อย")
        );
        assert_eq!(reopened.pending_count("cat"), 0);
        assert_eq!(reopened.pending_count(""), 1);
        assert_eq!(reopened.approved("en", "th", "dog"), None);
    }

    #[test]
    fn deletion_removes_all_versions_on_disk_and_suppresses_immediate_recapture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let mut history = History::open(path.clone()).unwrap();
        history
            .record("en", "th", &[("bad OCR", "old"), ("keep", "right")])
            .unwrap();
        let bad = history.recent("bad OCR", 1).pop().unwrap();
        history.review(&bad, "corrected", true).unwrap();
        assert_eq!(history.remove_many(&[bad]).unwrap(), 1);
        history
            .record("en", "th", &[("bad OCR", "repeated")])
            .unwrap();
        assert_eq!(history.len(), 1);
        let journal = fs::read_to_string(&path).unwrap();
        assert!(!journal.contains("bad OCR"));
        assert!(!journal.contains("corrected"));
        let mut reopened = History::open(path).unwrap();
        assert_eq!(reopened.len(), 1);
        reopened
            .record("en", "th", &[("bad OCR", "new session")])
            .unwrap();
        assert_eq!(reopened.len(), 2);
        let all = reopened.snapshot();
        assert_eq!(reopened.remove_many(&all).unwrap(), 2);
        assert!(reopened.snapshot().is_empty());
        assert!(fs::read_to_string(&reopened.path).unwrap().is_empty());
    }

    #[test]
    fn explicit_import_restores_deleted_history_in_current_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut history = History::open(dir.path().join("history.jsonl")).unwrap();
        history
            .record("en", "th", &[("example", "ตัวอย่าง")])
            .unwrap();
        let entries = history.snapshot();
        history.remove_many(&entries).unwrap();
        assert_eq!(history.import(entries).unwrap(), (1, 0));
        assert_eq!(history.len(), 1);
    }

    #[test]
    fn deleting_one_language_pair_keeps_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let mut history = History::open(path.clone()).unwrap();
        history.record("en", "th", &[("Hello", "สวัสดี")]).unwrap();
        history
            .record("en", "ja", &[("Hello", "こんにちは")])
            .unwrap();
        let to_remove: Vec<_> = history
            .snapshot()
            .into_iter()
            .filter(|entry| entry.target_lang == "th")
            .collect();
        assert_eq!(history.remove_many(&to_remove).unwrap(), 1);
        let reopened = History::open(path).unwrap();
        assert_eq!(reopened.len(), 1);
        assert_eq!(reopened.snapshot()[0].target_lang, "ja");
    }
}
