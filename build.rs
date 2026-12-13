fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.png");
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
    resources.set_icon(icon.to_str().expect("Icon path is not valid Unicode"));
    resources.compile().expect(
        "Cannot embed Windows application icon; ensure the Windows resource compiler is installed",
    );
}
