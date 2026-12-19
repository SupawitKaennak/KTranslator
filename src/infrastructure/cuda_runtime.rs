//! Find NVIDIA's installed CUDA/cuDNN DLLs without changing system settings.
use std::path::{Path, PathBuf};

fn version_from_dir(path: &Path) -> Option<Vec<u32>> {
    let name = path.file_name()?.to_str()?.trim_start_matches(['v', 'V']);
    let parts: Option<Vec<_>> = name.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| parts.len() >= 2)
}

fn cudnn_in_root(root: &Path, cuda_version: &str) -> Option<PathBuf> {
    [
        root.join("bin").join(cuda_version).join("x64"),
        root.join("bin").join(cuda_version),
        root.join("bin").join("x64"),
        root.join("bin"),
        root.to_path_buf(),
    ]
    .into_iter()
    .find(|dir| dir.join("cudnn64_9.dll").is_file())
}

fn discover_cudnn(
    program_files: Option<&Path>,
    cuda_home: &Path,
    explicit_cudnn: Option<&Path>,
) -> Option<PathBuf> {
    let cuda_version = version_from_dir(cuda_home)?;
    let version = format!("{}.{}", cuda_version[0], cuda_version[1]);
    if let Some(path) = explicit_cudnn.and_then(|root| cudnn_in_root(root, &version)) {
        return Some(path);
    }
    let install_dir = program_files?.join("NVIDIA").join("CUDNN");
    let mut versions: Vec<_> = std::fs::read_dir(install_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| version_from_dir(&entry.path()).map(|version| (version, entry.path())))
        .filter(|(version, _)| version.first() == Some(&9))
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions
        .into_iter()
        .find_map(|(_, root)| cudnn_in_root(&root, &version))
}

/// Called before app worker threads start; changes this process's PATH only.
pub fn prepare_dll_search_path() {
    let Some(cuda_home) = std::env::var_os("CUDA_PATH").map(PathBuf::from) else {
        return;
    };
    let explicit_cudnn = std::env::var_os("CUDNN_PATH").map(PathBuf::from);
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let cudnn = discover_cudnn(
        program_files.as_deref(),
        &cuda_home,
        explicit_cudnn.as_deref(),
    );
    let mut paths: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let candidates = [cuda_home.join("bin").join("x64"), cuda_home.join("bin")];
    let mut changed = false;
    for candidate in candidates.into_iter().chain(cudnn) {
        if candidate.is_dir()
            && !paths.iter().any(|existing| {
                existing
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&candidate.to_string_lossy())
            })
        {
            tracing::info!(path = %candidate.display(), "Adding installed NVIDIA library directory for this process");
            paths.push(candidate);
            changed = true;
        }
    }
    if !changed {
        return;
    }
    match std::env::join_paths(paths) {
        Ok(path) => {
            // Windows environment APIs are thread-safe. In the app this runs
            // before any of our worker threads are started.
            unsafe { std::env::set_var("PATH", path) };
        }
        Err(error) => tracing::warn!(%error, "Could not configure CUDA DLL search path"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_newest_cudnn_for_the_selected_cuda_version() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("NVIDIA/CUDNN");
        for (cudnn, cuda) in [
            ("v9.3", "13.2"),
            ("v9.22", "12.9"),
            ("v9.22", "13.2"),
            ("v8.9", "13.2"),
        ] {
            let bin = root.join(cudnn).join("bin").join(cuda).join("x64");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join("cudnn64_9.dll"), b"test").unwrap();
        }
        let cuda = dir.path().join("CUDA/v13.2");
        assert_eq!(
            discover_cudnn(Some(dir.path()), &cuda, None),
            Some(root.join("v9.22/bin/13.2/x64"))
        );
        let missing = dir.path().join("CUDA/v13.1");
        assert_eq!(discover_cudnn(Some(dir.path()), &missing, None), None);
        assert_eq!(
            discover_cudnn(None, &cuda, Some(&root.join("v9.22"))),
            Some(root.join("v9.22/bin/13.2/x64"))
        );
    }
}
