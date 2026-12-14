mod adaptive_inpaint;
#[cfg(target_os = "windows")]
mod alpha_overlay_presenter;
pub mod application;
pub mod application_initializer;
mod application_runtime;
pub mod application_services;
mod blur_background;
pub mod components;
mod font_loader_setup;
pub(crate) mod graphics_backend;
pub mod i18n;
mod live_frame;
#[cfg(target_os = "windows")]
mod native_frame_glass;
mod oriented_overlay;
mod popup_renderer;
mod region_selection_overlay;
mod repaint;
mod thai_overlay_layout;
mod transparent_overlay_renderer;
#[cfg(target_os = "windows")]
mod tray;
mod viewport_visibility;

pub use application::App;
