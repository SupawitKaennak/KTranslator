//! Selection of the graphics API for egui and overlay rendering.
use crate::infrastructure::settings::GraphicsBackend;
use eframe::{egui_wgpu, wgpu};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct GraphicsRuntimeInfo {
    pub requested: GraphicsBackend,
    pub actual: Option<wgpu::Backend>,
    pub adapter_name: Option<String>,
}

pub(crate) fn backend_label(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Dx12 => "DirectX 12",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        _ => "Unknown",
    }
}

pub(crate) fn requested_label(backend: GraphicsBackend) -> &'static str {
    match backend {
        GraphicsBackend::Auto => "Auto",
        GraphicsBackend::Vulkan => "Vulkan",
        GraphicsBackend::DirectX12 => "DirectX 12",
        GraphicsBackend::OpenGl => "OpenGL",
    }
}

pub(crate) fn needs_native_frame_glass(backend: Option<wgpu::Backend>) -> bool {
    cfg!(target_os = "windows") && matches!(backend, Some(wgpu::Backend::Dx12 | wgpu::Backend::Gl))
}

pub(crate) fn needs_native_frame_border(backend: Option<wgpu::Backend>) -> bool {
    cfg!(target_os = "windows") && matches!(backend, Some(wgpu::Backend::Gl))
}

fn requested_wgpu_backend(backend: GraphicsBackend) -> Option<wgpu::Backend> {
    match backend {
        GraphicsBackend::Auto => None,
        GraphicsBackend::Vulkan => Some(wgpu::Backend::Vulkan),
        GraphicsBackend::DirectX12 => Some(wgpu::Backend::Dx12),
        GraphicsBackend::OpenGl => Some(wgpu::Backend::Gl),
    }
}

impl GraphicsRuntimeInfo {
    pub(crate) fn from_context(
        cc: &eframe::CreationContext<'_>,
        requested: GraphicsBackend,
    ) -> Self {
        let info = cc
            .wgpu_render_state
            .as_ref()
            .map(|state| state.adapter.get_info());
        Self {
            requested,
            actual: info.as_ref().map(|info| info.backend),
            adapter_name: info.map(|info| info.name),
        }
    }

    pub(crate) fn used_fallback(&self) -> bool {
        requested_wgpu_backend(self.requested)
            .zip(self.actual)
            .is_some_and(|(requested, actual)| requested != actual)
    }
}

fn candidate_rank(
    backend: wgpu::Backend,
    device: wgpu::DeviceType,
    preferred: wgpu::Backend,
) -> (u8, u8) {
    let backend_rank = u8::from(backend != preferred);
    let device_rank = match device {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Cpu => 3,
        _ => 4,
    };
    (backend_rank, device_rank)
}

/// Keep all compiled backends available so a missing requested API can fall back.
pub(crate) fn wgpu_configuration(requested: GraphicsBackend) -> egui_wgpu::WgpuConfiguration {
    let mut config = egui_wgpu::WgpuConfiguration {
        present_mode: wgpu::PresentMode::AutoNoVsync,
        ..Default::default()
    };
    if let Some(preferred) = requested_wgpu_backend(requested) {
        if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
            setup.instance_descriptor.backends = wgpu::Backends::PRIMARY | wgpu::Backends::GL;
            setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
                let selected = adapters
                    .iter()
                    .filter(|adapter| {
                        surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                    })
                    .min_by_key(|adapter| {
                        let info = adapter.get_info();
                        candidate_rank(info.backend, info.device_type, preferred)
                    })
                    .ok_or_else(|| "No graphics adapter supports the window surface".to_owned())?;
                let info = selected.get_info();
                if info.backend != preferred {
                    tracing::warn!(requested = ?preferred, actual = ?info.backend, adapter = %info.name, "Requested graphics backend unavailable; using fallback");
                }
                Ok(selected.clone())
            }));
        }
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dx12_and_opengl_use_native_frame_glass() {
        assert_eq!(
            needs_native_frame_glass(Some(wgpu::Backend::Dx12)),
            cfg!(target_os = "windows")
        );
        assert_eq!(
            needs_native_frame_glass(Some(wgpu::Backend::Gl)),
            cfg!(target_os = "windows")
        );
        assert!(!needs_native_frame_glass(Some(wgpu::Backend::Vulkan)));
        assert!(!needs_native_frame_glass(None));
        assert_eq!(
            needs_native_frame_border(Some(wgpu::Backend::Gl)),
            cfg!(target_os = "windows")
        );
        assert!(!needs_native_frame_border(Some(wgpu::Backend::Dx12)));
        assert!(!needs_native_frame_border(Some(wgpu::Backend::Vulkan)));
    }

    #[test]
    fn requested_backend_wins_then_prefers_discrete_gpu() {
        let preferred = wgpu::Backend::Vulkan;
        assert!(
            candidate_rank(
                wgpu::Backend::Vulkan,
                wgpu::DeviceType::IntegratedGpu,
                preferred
            ) < candidate_rank(
                wgpu::Backend::Dx12,
                wgpu::DeviceType::DiscreteGpu,
                preferred
            )
        );
        assert!(
            candidate_rank(
                wgpu::Backend::Vulkan,
                wgpu::DeviceType::DiscreteGpu,
                preferred
            ) < candidate_rank(
                wgpu::Backend::Vulkan,
                wgpu::DeviceType::IntegratedGpu,
                preferred
            )
        );
    }

    #[test]
    fn fallback_is_reported_only_for_explicit_unavailable_choice() {
        let info = GraphicsRuntimeInfo {
            requested: GraphicsBackend::DirectX12,
            actual: Some(wgpu::Backend::Vulkan),
            adapter_name: None,
        };
        assert!(info.used_fallback());
        assert!(
            !GraphicsRuntimeInfo {
                requested: GraphicsBackend::Auto,
                ..info.clone()
            }
            .used_fallback()
        );
        assert!(
            !GraphicsRuntimeInfo {
                actual: None,
                ..info
            }
            .used_fallback()
        );
    }

    #[test]
    fn explicit_choice_installs_selector_without_disabling_fallbacks() {
        for choice in [
            GraphicsBackend::Vulkan,
            GraphicsBackend::DirectX12,
            GraphicsBackend::OpenGl,
        ] {
            let config = wgpu_configuration(choice);
            let egui_wgpu::WgpuSetup::CreateNew(setup) = config.wgpu_setup else {
                panic!("expected new wgpu setup")
            };
            assert!(setup.native_adapter_selector.is_some());
            assert!(
                setup
                    .instance_descriptor
                    .backends
                    .contains(wgpu::Backends::VULKAN)
            );
            assert!(
                setup
                    .instance_descriptor
                    .backends
                    .contains(wgpu::Backends::GL)
            );
            assert!(
                setup
                    .instance_descriptor
                    .backends
                    .contains(wgpu::Backends::DX12)
            );
        }
        let egui_wgpu::WgpuSetup::CreateNew(auto) =
            wgpu_configuration(GraphicsBackend::Auto).wgpu_setup
        else {
            panic!("expected new wgpu setup")
        };
        assert!(auto.native_adapter_selector.is_none());
    }

    #[test]
    #[ignore = "requires a working graphics adapter"]
    fn available_backend_choices_can_create_a_device() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for choice in [
            GraphicsBackend::Vulkan,
            GraphicsBackend::DirectX12,
            GraphicsBackend::OpenGl,
        ] {
            let egui_wgpu::WgpuSetup::CreateNew(setup) = wgpu_configuration(choice).wgpu_setup
            else {
                panic!("expected new wgpu setup")
            };
            let instance = wgpu::Instance::new(&setup.instance_descriptor);
            let adapters = instance.enumerate_adapters(setup.instance_descriptor.backends);
            let adapter = setup.native_adapter_selector.as_ref().unwrap()(&adapters, None).unwrap();
            let info = adapter.get_info();
            eprintln!(
                "requested={choice:?}, actual={:?}, adapter={}",
                info.backend, info.name
            );
            runtime
                .block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .unwrap();
        }
    }
}
