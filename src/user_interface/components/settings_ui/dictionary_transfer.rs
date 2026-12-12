use crate::infrastructure::settings::{GlossaryEntry, GlossaryType};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::Path,
};

const FORMAT: &str = "ktranslator-dictionary";
const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DictionaryFile {
    format: String,
    version: u32,
    entries: Vec<GlossaryEntry>,
}

fn decode(bytes: &[u8]) -> Result<Vec<GlossaryEntry>> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let file: DictionaryFile = serde_json::from_slice(bytes).context("Invalid dictionary JSON")?;
    if file.format != FORMAT || file.version != VERSION {
        bail!("Unsupported dictionary format or version");
    }
    for entry in &file.entries {
        if entry.source.trim().is_empty()
            || (entry.target.trim().is_empty() && entry.entry_type != GlossaryType::ProtectedWord)
        {
            bail!("A dictionary entry has an empty source or target");
        }
    }
    Ok(file.entries)
}

pub(super) fn read_dictionary(path: &Path) -> Result<Vec<GlossaryEntry>> {
    let file = std::fs::File::open(path).context("Could not open dictionary")?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        bail!("Dictionary exceeds the 16 MB limit");
    }
    decode(&bytes)
}

pub(super) fn write_dictionary(path: &Path, entries: &[GlossaryEntry]) -> Result<()> {
    let file = DictionaryFile {
        format: FORMAT.into(),
        version: VERSION,
        entries: entries.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        bail!("Dictionary exceeds the 16 MB limit");
    }
    decode(&bytes).context("Cannot export an incomplete dictionary entry")?;
    // Write in the destination directory so a failed write leaves the old file intact.
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).context("Could not create temporary file")?;
    temp.write_all(&bytes)?;
    temp.flush()?;
    temp.persist(path)
        .map_err(|e| e.error)
        .context("Could not save dictionary")?;
    Ok(())
}

/// Preserve existing entries, including their target and enabled state.
pub(super) fn merge_entries(
    existing: &mut Vec<GlossaryEntry>,
    incoming: Vec<GlossaryEntry>,
) -> (usize, usize) {
    let key = |e: &GlossaryEntry| (e.entry_type.clone(), e.source.trim().to_lowercase());
    let mut known: HashSet<_> = existing.iter().map(key).collect();
    let mut added = 0;
    let mut skipped = 0;
    for entry in incoming {
        if known.insert(key(&entry)) {
            existing.push(entry);
            added += 1;
        } else {
            skipped += 1;
        }
    }
    (added, skipped)
}

#[cfg(target_os = "windows")]
pub(super) fn choose_file(
    save: bool,
    owner: isize,
    thai: bool,
) -> Result<Option<std::path::PathBuf>> {
    choose_file_named(save, owner, "ktranslator-dictionary.json", thai)
}

#[cfg(target_os = "windows")]
pub(super) fn choose_file_named(
    save: bool,
    owner: isize,
    default_name: &str,
    thai: bool,
) -> Result<Option<std::path::PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows::{
        Win32::{Foundation::HWND, UI::Controls::Dialogs::*},
        core::{PCWSTR, PWSTR},
    };
    let mut filename = vec![0u16; 32768];
    if save {
        for (dest, src) in filename.iter_mut().zip(default_name.encode_utf16()) {
            *dest = src;
        }
    }
    let filter: Vec<u16> = (if thai {
        "ไฟล์ JSON\0*.json\0ไฟล์ทั้งหมด\0*.*\0\0"
    } else {
        "JSON files\0*.json\0All files\0*.*\0\0"
    })
    .encode_utf16()
    .collect();
    let extension: Vec<u16> = "json\0".encode_utf16().collect();
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut std::ffi::c_void),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(filename.as_mut_ptr()),
        nMaxFile: filename.len() as u32,
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    // The buffers remain alive until the modal native dialog returns.
    let selected = unsafe {
        if save {
            GetSaveFileNameW(&mut options)
        } else {
            GetOpenFileNameW(&mut options)
        }
    };
    if !selected.as_bool() {
        let error = unsafe { CommDlgExtendedError() };
        if error.0 == 0 {
            return Ok(None);
        }
        bail!("File dialog failed (error {})", error.0);
    }
    let len = filename
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(filename.len());
    Ok(Some(std::path::PathBuf::from(
        std::ffi::OsString::from_wide(&filename[..len]),
    )))
}

#[cfg(not(target_os = "windows"))]
pub(super) fn choose_file(_: bool, _: isize, _: bool) -> Result<Option<std::path::PathBuf>> {
    bail!("Dictionary file selection is currently supported on Windows")
}

#[cfg(not(target_os = "windows"))]
pub(super) fn choose_file_named(
    _: bool,
    _: isize,
    _: &str,
    _: bool,
) -> Result<Option<std::path::PathBuf>> {
    bail!("File selection is currently supported on Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str, target: &str) -> GlossaryEntry {
        GlossaryEntry {
            enabled: true,
            source: source.into(),
            target: target.into(),
            entry_type: GlossaryType::TranslationMemory,
            priority: 10,
        }
    }

    #[test]
    fn round_trip_and_merge_keep_existing_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dictionary.json");
        let saved = vec![entry("Hello", "สวัสดี"), entry("Goodbye", "ลาก่อน")];
        write_dictionary(&path, &saved).unwrap();
        let loaded = read_dictionary(&path).unwrap();
        assert_eq!(loaded, saved);
        let mut existing = vec![entry("HELLO", "เดิม")];
        assert_eq!(merge_entries(&mut existing, loaded), (1, 1));
        assert_eq!(existing[0].target, "เดิม");
        assert_eq!(existing[1].target, "ลาก่อน");
    }

    #[test]
    fn reject_other_files_invalid_entries_and_newer_versions() {
        assert!(decode(br#"{"provider":"Google"}"#).is_err());
        assert!(
            decode(br#"{"format":"ktranslator-dictionary","version":2,"entries":[]}"#).is_err()
        );
        let bad = DictionaryFile {
            format: FORMAT.into(),
            version: VERSION,
            entries: vec![entry("", "x")],
        };
        assert!(decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
}
