fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.png");
    println!("cargo:rerun-if-env-changed=KTRANSLATOR_BUILD_VERSION");
    let version = std::env::var("KTRANSLATOR_BUILD_VERSION")
        .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").expect("Cargo version is missing"));
    let core = version
        .split_once('-')
        .map_or(version.as_str(), |(core, suffix)| {
            assert!(!suffix.is_empty(), "Invalid prerelease version");
            core
        });
    assert!(
        version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'),
        "Invalid application version"
    );
    let numbers: Vec<u16> = core
        .split('.')
        .map(|part| {
            assert!(
                !part.is_empty() && (part.len() == 1 || !part.starts_with('0')),
                "Invalid application version"
            );
            part.parse()
                .expect("Version components must be between 0 and 65535")
        })
        .collect();
    assert_eq!(
        numbers.len(),
        3,
        "Application version must have major, minor and patch components"
    );
    println!("cargo:rustc-env=KTRANSLATOR_APP_VERSION={version}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    use image::codecs::ico::{IcoEncoder, IcoFrame};
    use image::imageops::FilterType;
    use std::{fs::File, path::PathBuf};

    // ICO frames are limited to 256×256. Generate multiple sizes from the
    // source image in OUT_DIR so building never overwrites a tracked asset.
    let source = image::open("assets/icons/icon.png").expect("Cannot open application icon");
    let frames: Vec<_> = [16, 24, 32, 48, 64, 128, 256]
        .into_iter()
        .map(|size| {
            let pixels = source
                .resize_exact(size, size, FilterType::Lanczos3)
                .to_rgba8();
            IcoFrame::as_png(pixels.as_raw(), size, size, image::ExtendedColorType::Rgba8)
                .expect("Cannot encode application icon frame")
        })
        .collect();
    let icon = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is not set"))
        .join("ktran-icon.ico");
    IcoEncoder::new(File::create(&icon).expect("Cannot create application icon"))
        .encode_images(&frames)
        .expect("Cannot encode application icon");

    let mut resources = winres::WindowsResource::new();
    let numeric_version = (u64::from(numbers[0]) << 48)
        | (u64::from(numbers[1]) << 32)
        | (u64::from(numbers[2]) << 16);
    resources.set_version_info(winres::VersionInfo::FILEVERSION, numeric_version);
    resources.set_version_info(winres::VersionInfo::PRODUCTVERSION, numeric_version);
    resources.set("FileVersion", &version);
    resources.set("ProductVersion", &version);
    resources.set_icon(icon.to_str().expect("Icon path is not valid Unicode"));
    resources.compile().expect(
        "Cannot embed Windows application icon; ensure the Windows resource compiler is installed",
    );
}
