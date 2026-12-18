// #![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adapters;
mod core;
mod infrastructure;
mod user_interface;

fn main() -> eframe::Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,ktranslator=info"));

    tracing_subscriber::fmt().with_env_filter(filter).init();

    tracing::info!("KTranslator starting up...");
    #[cfg(windows)]
    infrastructure::cuda_runtime::prepare_dll_search_path();
    #[cfg(windows)]
    {
        use windows::Win32::UI::HiDpi::*;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        use windows::core::PCWSTR;
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // Set AppUserModelID to ensure taskbar icon shows correctly
            let app_id: Vec<u16> = "KTranslator".encode_utf16().chain(Some(0)).collect();
            let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(app_id.as_ptr()));
        }
    }

    let icon = include_bytes!("../assets/icons/icon.png");
    let icon_image = image::load_from_memory(icon)
        .expect("Failed to load app icon from assets/icons/icon.png")
        .resize(256, 256, image::imageops::FilterType::Lanczos3) // Resize for better compatibility
        .to_rgba8();
    let (width, height) = icon_image.dimensions();
    let icon_data = egui::IconData {
        rgba: icon_image.into_raw(),
        width,
        height,
    };

    let loaded = match infrastructure::settings::load_settings() {
        Ok(settings) => settings,
        Err(error) => {
            let message = format!(
                "KTranslator could not safely load or recover its settings. The existing files were left in place.\n\n{error:#}\n\nไม่สามารถอ่านหรือกู้คืนการตั้งค่าได้ โดยไฟล์เดิมยังคงอยู่"
            );
            tracing::error!("{message}");
            #[cfg(windows)]
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
                use windows::core::PCWSTR;
                let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
                let title: Vec<u16> = "KTranslator".encode_utf16().chain(Some(0)).collect();
                MessageBoxW(
                    None,
                    PCWSTR(text.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_OK | MB_ICONERROR,
                );
            }
            std::process::exit(1);
        }
    };
    let settings = loaded.settings;
    let recovery = loaded.recovery;
    let graphics_backend = settings.perf.graphics_backend;
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(std::sync::Arc::new(icon_data))
            .with_always_on_top()
            .with_resizable(true)
            // eframe uses this setting for every viewport's shared wgpu painter,
            // including the transparent frame and translation overlays.
            .with_transparent(true)
            // Show the first fully drawn frame, not the default Win32 background.
            .with_visible(false)
            .with_inner_size([550.0, 300.0]),
        wgpu_options: user_interface::graphics_backend::wgpu_configuration(graphics_backend),
        ..Default::default()
    };
    eframe::run_native(
        "KTranslator",
        native_options,
        Box::new(move |cc| {
            let app = user_interface::App::new(cc, settings);
            if let Some(recovery) = recovery {
                let i18n = user_interface::i18n::get_i18n(app.settings.ui_language);
                let status = if recovery.used_previous_backup {
                    i18n.tr(
                        "The previous settings backup was restored.",
                        "กู้คืนการตั้งค่าจากไฟล์สำรองก่อนหน้าแล้ว",
                    )
                } else {
                    i18n.tr(
                        "No usable previous backup was found; default settings were loaded.",
                        "ไม่พบไฟล์สำรองก่อนหน้าที่ใช้ได้ จึงใช้ค่าเริ่มต้น",
                    )
                };
                app.err_handler.report_simple(format!(
                    "{}\n{}\n{} {}",
                    i18n.tr("The settings file was damaged.", "ไฟล์การตั้งค่าเสียหาย"),
                    status,
                    i18n.tr("Original saved at:", "บันทึกไฟล์เดิมไว้ที่:"),
                    recovery.original_backup.display()
                ));
            }
            Ok(Box::new(app))
        }),
    )
}
