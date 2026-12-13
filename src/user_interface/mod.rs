pub mod application;
pub mod application_initializer;
pub mod application_services;
mod adaptive_inpaint;
#[cfg(target_os = "windows")]
mod native_frame_glass;
#[cfg(target_os = "windows")]
mod alpha_overlay_presenter;
pub mod components;
mod font_loader_setup;
pub(crate) mod graphics_backend;
pub mod i18n;
mod live_frame;
mod oriented_overlay;
mod region_selection_overlay;
mod transparent_overlay_renderer;
mod thai_overlay_layout;
mod viewport_visibility;
#[cfg(target_os = "windows")]
mod tray;

pub use application::App;
