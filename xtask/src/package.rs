use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
use walkdir::WalkDir;

const DIRECTML_HASH: &str = "9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1";
const FONTS: &[&str] = &[
    "NotoSans-Regular.ttf",
    "NotoSansArabic-Regular.ttf",
    "NotoSansDevanagari-Regular.ttf",
    "NotoSansJP-Regular.otf",
    "NotoSansKR-Regular.otf",
    "NotoSansSC-Regular.otf",
    "NotoSansTC-Regular.otf",
    "NotoSansThai.ttf",
    "OFL.txt",
    "NOTICE.txt",
];

pub struct Options {
    pub skip_build: bool,
    pub version: Option<String>,
    pub source: Option<PathBuf>,
    pub output: PathBuf,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            skip_build: false,
            version: None,
            source: None,
            output: PathBuf::from("dist"),
        }
    }
}

fn resolve(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("Cannot read {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let count = file.read(&mut buf)?;
        if count == 0 {
            break;
        }
        hash.update(&buf[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn copy_file(source: &Path, dest: &Path, binary: bool) -> Result<()> {
    let mut input =
        File::open(source).with_context(|| format!("Cannot open {}", source.display()))?;
    let len = input.metadata()?.len();
    ensure!(len > 0, "File is empty: {}", source.display());
    if binary {
        ensure!(
            len >= 64,
            "Invalid or truncated Windows executable: {}",
            source.display()
        );
        let mut magic = [0; 2];
        input.read_exact(&mut magic)?;
        ensure!(
            magic == *b"MZ",
            "Invalid Windows executable: {}",
            source.display()
        );
        use std::io::Seek;
        input.rewind()?;
    }
    fs::create_dir_all(dest.parent().context("Missing destination parent")?)?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(dest)?;
    std::io::copy(&mut input, &mut output)?;
    output.flush()?;
    ensure!(
        sha256_file(source)? == sha256_file(dest)?,
        "Copied file mismatch: {}",
        source.display()
    );
    Ok(())
}

fn copy_tree(source: &Path, dest: &Path) -> Result<()> {
    for entry in WalkDir::new(source).follow_links(false) {
        let entry = entry?;
        let relative = entry.path().strip_prefix(source)?;
        if entry.file_type().is_dir() {
            fs::create_dir_all(dest.join(relative))?;
        } else if entry.file_type().is_file() {
            copy_file(entry.path(), &dest.join(relative), false)?;
        } else {
            bail!(
                "Unexpected link or special file in {}",
                entry.path().display()
            );
        }
    }
    Ok(())
}

fn metadata(root: &Path) -> Result<Value> {
    let output = crate::command_output(Command::new("cargo").current_dir(root).args([
        "metadata",
        "--offline",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        "x86_64-pc-windows-msvc",
    ]))?;
    Ok(serde_json::from_str(&output)?)
}

pub fn create(root: &Path, options: &Options) -> Result<PathBuf> {
    if !options.skip_build {
        let status = Command::new("cargo")
            .current_dir(root)
            .args(["build", "--release", "--locked", "--package", "ktranslator"])
            .status()
            .context("Could not start cargo build")?;
        ensure!(status.success(), "cargo build failed: {status}");
    }
    let metadata = match metadata(root) {
        Ok(metadata) => metadata,
        Err(first_error) => {
            eprintln!(
                "Dependency metadata is unavailable offline ({first_error:#}); fetching locked dependencies."
            );
            let status = Command::new("cargo")
                .current_dir(root)
                .args(["fetch", "--locked"])
                .status()
                .context("Could not start cargo fetch")?;
            ensure!(status.success(), "cargo fetch failed: {status}");
            metadata(root)?
        }
    };
    let version = match &options.version {
        Some(version) => version.clone(),
        None => metadata["packages"]
            .as_array()
            .context("Missing packages")?
            .iter()
            .find(|p| p["name"] == "ktranslator")
            .and_then(|p| p["version"].as_str())
            .context("Missing KTranslator version")?
            .to_owned(),
    };
    ensure!(
        !version.is_empty()
            && version.as_bytes()[0].is_ascii_alphanumeric()
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b)),
        "Invalid package version"
    );
    let source = match &options.source {
        Some(path) => resolve(root, path),
        None => PathBuf::from(
            metadata["target_directory"]
                .as_str()
                .context("Missing target directory")?,
        )
        .join("release"),
    };
    let source = source
        .canonicalize()
        .context("Release source directory not found")?;
    let output = resolve(root, &options.output);
    fs::create_dir_all(&output)?;
    let output = output.canonicalize()?;
    let archive = output.join(format!("KTranslator-V{version}-win-x64.zip"));
    ensure!(
        !archive.exists(),
        "Output already exists: {}",
        archive.display()
    );
    crate::licenses::verify_sources(root)?;

    // Both temporary paths are created inside the chosen output directory.
    let stage = tempfile::Builder::new()
        .prefix(".ktran-stage-")
        .tempdir_in(&output)?;
    ensure!(
        stage.path().parent() == Some(output.as_path()),
        "Invalid staging directory"
    );
    let app = stage.path().join("KTranslator");
    fs::create_dir(&app)?;
    for name in ["ktranslator.exe", "DirectML.dll"] {
        copy_file(&source.join(name), &app.join(name), true)?;
    }
    for entry in fs::read_dir(&source)? {
        let entry = entry?;
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        if lower.starts_with("onnxruntime") && lower.ends_with(".dll") && entry.path().is_file() {
            copy_file(&entry.path(), &app.join(name), true)?;
        }
    }
    for name in [
        "README.md",
        "LICENSE",
        "docs/release-readiness.md",
        "docs/third-party-licenses.md",
    ] {
        copy_file(&root.join(name), &app.join(name), false)?;
    }
    for name in FONTS {
        copy_file(
            &root.join("assets/fonts").join(name),
            &app.join("assets/fonts").join(name),
            false,
        )?;
    }
    crate::licenses::collect(root, &app.join("third-party"), &metadata)?;
    copy_tree(&root.join("licenses"), &app.join("licenses"))?;

    let mut native_info = String::from(
        "# Packaged native binaries\nCheck these exact files against the component notices and the distributor bundle before release.\n",
    );
    let mut binaries: Vec<_> = fs::read_dir(&app)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            name == "directml.dll" || (name.starts_with("onnxruntime") && name.ends_with(".dll"))
        })
        .collect();
    binaries.sort();
    for binary in binaries {
        let hash = sha256_file(&binary)?;
        let name = binary.file_name().unwrap().to_string_lossy();
        let version = native_file_version(&binary).unwrap_or_else(|| "not available".into());
        native_info.push_str(&format!(
            "- {name}: file version {version}; SHA-256 {hash}\n"
        ));
        if name.eq_ignore_ascii_case("DirectML.dll") && hash != DIRECTML_HASH {
            native_info.push_str("  This file does not match the audited DirectML 1.15.4 x64 DLL; obtain its exact terms.\n");
            eprintln!(
                "Warning: DirectML.dll differs from the audited 1.15.4 DLL; review its exact redistribution terms."
            );
        }
    }
    fs::write(app.join("third-party/NATIVE-BINARIES.md"), native_info)?;
    let mut files: Vec<_> = WalkDir::new(&app)
        .follow_links(false)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();
    files.sort();
    let mut checksums = String::new();
    for file in &files {
        let relative = file
            .strip_prefix(&app)?
            .to_string_lossy()
            .replace('\\', "/");
        checksums.push_str(&format!("{}  {relative}\n", sha256_file(file)?));
    }
    fs::write(app.join("SHA256SUMS.txt"), checksums)?;
    files.push(app.join("SHA256SUMS.txt"));
    files.sort();
    let temp = tempfile::Builder::new()
        .prefix(".ktran-package-")
        .suffix(".zip")
        .tempfile_in(&output)?;
    let mut zip = zip::ZipWriter::new(temp);
    let zip_options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for file in files {
        let relative = file
            .strip_prefix(&app)?
            .to_string_lossy()
            .replace('\\', "/");
        zip.start_file(format!("KTranslator/{relative}"), zip_options)?;
        std::io::copy(&mut File::open(file)?, &mut zip)?;
    }
    let temp = zip.finish()?;
    temp.persist_noclobber(&archive)
        .with_context(|| format!("Cannot create {}", archive.display()))?;
    println!("Portable package created: {}", archive.display());
    println!("Models, settings, history, logs, and API keys are not included.");
    Ok(archive)
}

#[cfg(windows)]
fn native_file_version(path: &Path) -> Option<String> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    #[link(name = "version")]
    unsafe extern "system" {
        fn GetFileVersionInfoSizeW(path: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(path: *const u16, handle: u32, len: u32, data: *mut c_void) -> i32;
        fn VerQueryValueW(
            data: *const c_void,
            subblock: *const u16,
            result: *mut *mut c_void,
            len: *mut u32,
        ) -> i32;
    }
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // The system version API owns the queried pointer inside `data`; validate
    // its reported length and copy fields before the backing buffer is dropped.
    unsafe {
        let len = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if len == 0 {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, len, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut result = ptr::null_mut();
        let mut result_len = 0;
        let slash = [b'\\' as u16, 0];
        if VerQueryValueW(
            data.as_ptr().cast(),
            slash.as_ptr(),
            &mut result,
            &mut result_len,
        ) == 0
            || result.is_null()
            || result_len < 16
        {
            return None;
        }
        let fields = result.cast::<u32>();
        if fields.read_unaligned() != 0xfeef04bd {
            return None;
        }
        let ms = fields.add(2).read_unaligned();
        let ls = fields.add(3).read_unaligned();
        Some(format!(
            "{}.{}.{}.{}",
            ms >> 16,
            ms & 0xffff,
            ls >> 16,
            ls & 0xffff
        ))
    }
}

#[cfg(not(windows))]
fn native_file_version(_path: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_archive_contains_required_files_and_preserves_existing_output() -> Result<()> {
        let root = crate::root();
        let target = root.join("target");
        fs::create_dir_all(&target)?;
        let temp = tempfile::Builder::new()
            .prefix(".package-test-")
            .tempdir_in(&target)?;
        let source = temp.path().join("source");
        let output = temp.path().join("output");
        fs::create_dir(&source)?;
        let mut binary = vec![0u8; 128];
        binary[..2].copy_from_slice(b"MZ");
        for name in [
            "ktranslator.exe",
            "DirectML.dll",
            "onnxruntime_providers_shared.dll",
            "unrelated.dll",
        ] {
            fs::write(source.join(name), &binary)?;
        }
        for name in ["settings.json", "translation-history.jsonl", "debug.log"] {
            fs::write(source.join(name), b"private")?;
        }
        fs::create_dir(source.join("models"))?;
        fs::write(source.join("models/private.onnx"), b"private")?;
        let options = Options {
            skip_build: true,
            version: None,
            source: Some(source.clone()),
            output: output.clone(),
        };
        let archive = create(&root, &options)?;
        let manifest = metadata(&root)?;
        let version = manifest["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["name"] == "ktranslator")
            .unwrap()["version"]
            .as_str()
            .unwrap();
        assert_eq!(
            archive.file_name().unwrap(),
            format!("KTranslator-V{version}-win-x64.zip").as_str()
        );
        let original_hash = sha256_file(&archive)?;
        let mut zip = zip::ZipArchive::new(File::open(&archive)?)?;
        for name in [
            "ktranslator.exe",
            "DirectML.dll",
            "onnxruntime_providers_shared.dll",
            "README.md",
            "LICENSE",
            "SHA256SUMS.txt",
            "docs/release-readiness.md",
            "docs/third-party-licenses.md",
            "third-party/INDEX.md",
            "third-party/NATIVE-BINARIES.md",
            "licenses/sources.json",
            "licenses/crate-overrides.json",
            "licenses/native/directml-1.15.4-LICENSE.txt",
            "licenses/native/directml-1.15.4-LICENSE-CODE.txt",
            "licenses/native/directml-1.15.4-ThirdPartyNotices.txt",
            "licenses/native/onnxruntime-1.31.0-LICENSE.txt",
            "licenses/native/onnxruntime-1.31.0-ThirdPartyNotices.txt",
            "licenses/data/CC-BY-3.0.txt",
            "licenses/data/symspell-repository-MIT.txt",
            "licenses/data/wordninja-original-MIT.txt",
            "assets/fonts/NotoSansJP-Regular.otf",
            "assets/fonts/NotoSansThai.ttf",
            "assets/fonts/OFL.txt",
            "assets/fonts/NOTICE.txt",
        ] {
            assert!(
                zip.by_name(&format!("KTranslator/{name}")).is_ok(),
                "Missing {name}"
            );
        }
        for name in [
            "settings.json",
            "translation-history.jsonl",
            "debug.log",
            "unrelated.dll",
            "models/private.onnx",
        ] {
            assert!(
                zip.by_name(&format!("KTranslator/{name}")).is_err(),
                "Unexpected {name}"
            );
        }
        let mut index = String::new();
        zip.by_name("KTranslator/third-party/INDEX.md")?
            .read_to_string(&mut index)?;
        assert!(
            index.lines().any(
                |line| line.contains("egui 0.31.1:") && line.contains("verified upstream file")
            )
        );
        assert!(
            index
                .lines()
                .any(|line| line.contains("fxhash 0.2.1:") && line.contains("review upstream"))
        );
        let mut native = String::new();
        zip.by_name("KTranslator/third-party/NATIVE-BINARIES.md")?
            .read_to_string(&mut native)?;
        assert!(native.contains("does not match the audited"));
        let mut sums = String::new();
        zip.by_name("KTranslator/SHA256SUMS.txt")?
            .read_to_string(&mut sums)?;
        assert!(sums.contains("assets/fonts/NotoSansJP-Regular.otf"));
        let mut packed_executable = Vec::new();
        zip.by_name("KTranslator/ktranslator.exe")?
            .read_to_end(&mut packed_executable)?;
        assert_eq!(packed_executable, binary);
        assert!(sums.lines().any(
            |line| line == format!("{:x}  ktranslator.exe", Sha256::digest(&packed_executable))
        ));
        drop(zip);
        assert!(create(&root, &options).is_err());
        assert_eq!(sha256_file(&archive)?, original_hash);
        fs::write(source.join("DirectML.dll"), b"invalid")?;
        let invalid = Options {
            version: Some("invalid".into()),
            ..options
        };
        assert!(create(&root, &invalid).is_err());
        assert!(!output.join("KTranslator-Vinvalid-win-x64.zip").exists());
        assert!(fs::read_dir(&output)?.all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".ktran-")
        }));
        Ok(())
    }
}
