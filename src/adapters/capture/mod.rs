pub mod capture_adapter_factory;
pub mod screenshots_crate_adapter;
#[cfg(target_os = "windows")]
mod windows_capture_common;
#[cfg(target_os = "windows")]
mod dxgi_capture_adapter;
#[cfg(target_os = "windows")]
mod wgc_capture_adapter;
