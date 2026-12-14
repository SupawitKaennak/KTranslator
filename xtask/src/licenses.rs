use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
};

fn text<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .with_context(|| format!("Missing {field} in license metadata"))
}

fn safe_relative(path: &str) -> Result<&Path> {
    let path = Path::new(path);
    if path
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        && path.components().next().is_some()
    {
        Ok(path)
    } else {
        bail!("Invalid relative license path: {}", path.display())
    }
}

pub fn verify_sources(root: &Path) -> Result<()> {
    let sources: Value = serde_json::from_slice(&fs::read(root.join("licenses/sources.json"))?)?;
    for entry in sources.as_array().context("Invalid license sources list")? {
        let relative = safe_relative(text(entry, "file")?)?;
        if !relative.starts_with("licenses") {
            bail!("License source outside licenses/: {}", relative.display());
        }
        let file = root.join(relative);
        if crate::package::sha256_file(&file)? != text(entry, "sha256")?.to_ascii_lowercase() {
            bail!("License source checksum mismatch: {}", relative.display());
        }
    }
    Ok(())
}

fn is_notice(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["license", "licence", "copying", "notice", "copyright"]
        .iter()
        .any(|prefix| {
            name == *prefix
                || name
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(['.', '_', '-']))
        })
}

fn notice_files(root: &Path, package: &Value) -> Result<Vec<PathBuf>> {
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && is_notice(&entry.file_name().to_string_lossy()) {
            files.insert(entry.path());
        }
    }
    if let Some(name) = package.get("license_file").and_then(Value::as_str) {
        if let Ok(relative) = safe_relative(name) {
            let file = root.join(relative);
            if file
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.file_type().is_file())
            {
                files.insert(file);
            }
        }
    }
    let fonts = root.join("fonts");
    if fonts.is_dir() {
        for entry in fs::read_dir(fonts)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if entry.file_type()?.is_file()
                && (name.contains("license") || name.contains("licence") || name.starts_with("ofl"))
            {
                files.insert(entry.path());
            }
        }
    }
    Ok(files.into_iter().collect())
}

pub fn collect(root: &Path, destination: &Path, metadata: &Value) -> Result<()> {
    let workspace: BTreeSet<_> = metadata["workspace_members"]
        .as_array()
        .context("Missing workspace members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut packages: Vec<_> = metadata["packages"]
        .as_array()
        .context("Missing packages")?
        .iter()
        .filter(|p| !workspace.contains(p["id"].as_str().unwrap_or("")))
        .collect();
    packages.sort_by(|a, b| {
        (a["name"].as_str(), a["version"].as_str(), a["id"].as_str()).cmp(&(
            b["name"].as_str(),
            b["version"].as_str(),
            b["id"].as_str(),
        ))
    });
    let overrides: Value =
        serde_json::from_slice(&fs::read(root.join("licenses/crate-overrides.json"))?)?;
    let mut index = String::from(
        "# Third-party Rust dependency inventory\n\nGenerated from Cargo metadata for the Windows target. License expressions are upstream declarations, not a completed legal review.\nThe inventory may include build or test dependencies. Missing license files and separately distributed native binaries require review.\n\n",
    );
    let mut missing = 0;
    for (number, package) in packages.iter().enumerate() {
        let name = text(package, "name")?;
        let version = text(package, "version")?;
        let safe_name: String = format!("{:04}-{name}-{version}", number + 1)
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._+-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let package_root = Path::new(text(package, "manifest_path")?)
            .parent()
            .context("Invalid crate manifest path")?;
        let files = notice_files(package_root, package)?;
        let mut resolved_override = None;
        if files.is_empty() {
            if let Some(entry) = overrides.get(format!("{name}@{version}")) {
                let relative = safe_relative(text(entry, "file")?)?;
                if !relative.starts_with(Path::new("licenses/crates")) {
                    bail!("Invalid license override path for {name} {version}");
                }
                let notice = root.join(relative);
                if crate::package::sha256_file(&notice)?
                    != text(entry, "sha256")?.to_ascii_lowercase()
                {
                    bail!("License override checksum mismatch for {name} {version}");
                }
                let vcs = fs::read(package_root.join(".cargo_vcs_info.json"))
                    .ok()
                    .and_then(|data| serde_json::from_slice::<Value>(&data).ok());
                if vcs.as_ref().and_then(|v| v["git"]["sha1"].as_str()) == Some(text(entry, "vcs")?)
                {
                    resolved_override = Some((entry, notice));
                } else {
                    eprintln!(
                        "Warning: upstream revision does not match license override for {name} {version}"
                    );
                }
            }
        }
        let declared = package["license"].as_str().unwrap_or_else(|| {
            if package["license_file"].is_string() {
                "See declared license file"
            } else {
                "Not declared"
            }
        });
        let info = if !files.is_empty() {
            format!("files: licenses/{safe_name}/")
        } else if resolved_override.is_some() {
            format!("verified upstream file: licenses/{safe_name}/")
        } else {
            missing += 1;
            "license file not present in downloaded crate; review upstream".into()
        };
        index.push_str(&format!("- {name} {version}: {declared}; {info}\n"));
        if let Some(repository) = package["repository"].as_str() {
            index.push_str(&format!("  Source: {repository}\n"));
        }
        let package_dest = destination.join("licenses").join(&safe_name);
        if let Some((entry, path)) = resolved_override {
            index.push_str(&format!(
                "  License source: {}; revision: {}; SHA-256: {}\n",
                text(entry, "source")?,
                text(entry, "vcs")?,
                text(entry, "sha256")?
            ));
            crate::package::copy_file(&path, &package_dest.join(path.file_name().unwrap()), false)?;
        }
        for file in files {
            let relative = file.strip_prefix(package_root)?;
            crate::package::copy_file(&file, &package_dest.join(relative), false)?;
        }
    }
    fs::create_dir_all(destination)?;
    fs::write(destination.join("INDEX.md"), index)?;
    println!(
        "Collected metadata for {} third-party dependencies; {missing} need upstream license-file review.",
        packages.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> Result<()> {
        let status = Command::new("git").current_dir(dir).args(args).status()?;
        ensure!(status.success(), "git failed: {args:?}");
        Ok(())
    }

    use anyhow::ensure;

    #[test]
    fn license_sources_survive_windows_git_checkout() -> Result<()> {
        let root = crate::root();
        verify_sources(&root)?;
        let target = root.join("target");
        fs::create_dir_all(&target)?;
        let temp = tempfile::Builder::new()
            .prefix(".license-git-test-")
            .tempdir_in(target)?;
        let source = temp.path().join("source");
        let checkout = temp.path().join("checkout");
        fs::create_dir(&source)?;
        fs::copy(root.join(".gitattributes"), source.join(".gitattributes"))?;
        let sources: Value =
            serde_json::from_slice(&fs::read(root.join("licenses/sources.json"))?)?;
        for item in sources.as_array().unwrap() {
            let file = safe_relative(text(item, "file")?)?;
            let dest = source.join(file);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(root.join(file), dest)?;
        }
        git(&source, &["init", "-q"])?;
        git(&source, &["-c", "core.autocrlf=true", "add", "--all"])?;
        git(
            &source,
            &[
                "-c",
                "user.name=LicenseTest",
                "-c",
                "user.email=license-test@invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                "test",
            ],
        )?;
        fs::create_dir(&checkout)?;
        let work_tree = format!("--work-tree={}", checkout.display());
        git(
            &source,
            &[
                "-c",
                "core.autocrlf=true",
                &work_tree,
                "checkout",
                "-f",
                "HEAD",
                "--",
                ".",
            ],
        )?;
        for item in sources.as_array().unwrap() {
            let file = safe_relative(text(item, "file")?)?;
            assert_eq!(
                crate::package::sha256_file(&checkout.join(file))?,
                text(item, "sha256")?,
                "{}",
                file.display()
            );
        }
        Ok(())
    }
}
