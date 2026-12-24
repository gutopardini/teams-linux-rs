//! Startup graphics backend selection.
//!
//! On Linux GPUs without hardware Vulkan (such as older NVIDIA cards on
//! `nouveau`), Flatpak runtimes ship Mesa's software Vulkan driver (`lavapipe`),
//! which `wgpu` selects by default and which corrupts Iced's glyph atlas.
//! Probing for a hardware Vulkan adapter at startup lets us keep GPU rendering
//! everywhere hardware Vulkan is available while automatically switching to
//! Iced's crisp `tiny-skia` software renderer otherwise.

use iced::wgpu;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterSummary {
    pub name: String,
    pub device_type: wgpu::DeviceType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendChoice {
    KeepDefault,
    ForceTinySkia,
    ExplicitTinySkia,
}

pub fn is_hardware_vulkan_adapter(adapter: &AdapterSummary) -> bool {
    if !matches!(
        adapter.device_type,
        wgpu::DeviceType::DiscreteGpu
            | wgpu::DeviceType::IntegratedGpu
            | wgpu::DeviceType::VirtualGpu
    ) {
        return false;
    }
    let lower = adapter.name.to_ascii_lowercase();
    !["llvmpipe", "lavapipe", "softpipe", "swiftshader", "software"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn requests_tiny_skia(iced_backend: &str) -> bool {
    iced_backend
        .split(',')
        .map(str::trim)
        .find(|candidate| !candidate.is_empty())
        .is_some_and(|first| {
            first.eq_ignore_ascii_case("tiny-skia") || first.eq_ignore_ascii_case("tiny_skia")
        })
}

pub fn select_backend(
    iced_backend: Option<&str>,
    wgpu_backend: Option<&str>,
    vulkan_adapters: &[AdapterSummary],
) -> BackendChoice {
    if let Some(value) = iced_backend.map(str::trim).filter(|value| !value.is_empty()) {
        return if requests_tiny_skia(value) {
            BackendChoice::ExplicitTinySkia
        } else {
            BackendChoice::KeepDefault
        };
    }
    if wgpu_backend.map(str::trim).is_some_and(|value| !value.is_empty()) {
        return BackendChoice::KeepDefault;
    }
    if vulkan_adapters.iter().any(is_hardware_vulkan_adapter) {
        BackendChoice::KeepDefault
    } else {
        BackendChoice::ForceTinySkia
    }
}

fn probe_vulkan_adapters() -> Vec<AdapterSummary> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        flags: wgpu::InstanceFlags::empty(),
        ..Default::default()
    });
    instance
        .enumerate_adapters(wgpu::Backends::VULKAN)
        .into_iter()
        .map(|adapter| {
            let info = adapter.get_info();
            AdapterSummary {
                name: info.name,
                device_type: info.device_type,
            }
        })
        .collect()
}

/// Configures `ICED_BACKEND` before Iced starts any background threads.
///
/// Must be called from the single-threaded startup path in `main()`.
pub fn configure_startup_renderer() {
    let iced_backend = std::env::var("ICED_BACKEND").ok();
    let wgpu_backend = std::env::var("WGPU_BACKEND").ok();
    let adapters = if iced_backend
        .as_deref()
        .map(str::trim)
        .is_some_and(|value| !value.is_empty())
        || wgpu_backend
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty())
    {
        Vec::new()
    } else {
        probe_vulkan_adapters()
    };

    match select_backend(iced_backend.as_deref(), wgpu_backend.as_deref(), &adapters) {
        BackendChoice::KeepDefault => {}
        BackendChoice::ExplicitTinySkia => {
            crate::video_surface::set_software_renderer(true);
        }
        BackendChoice::ForceTinySkia => {
            // SAFETY: called once on the main thread before Iced or any worker
            // threads are spawned.
            unsafe {
                std::env::set_var("ICED_BACKEND", "tiny-skia");
            }
            crate::video_surface::set_software_renderer(true);
            eprintln!(
                "teams-linux-rs: no hardware Vulkan adapter found; using tiny-skia software renderer (set WGPU_BACKEND or ICED_BACKEND to override)."
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, device_type: wgpu::DeviceType) -> AdapterSummary {
        AdapterSummary {
            name: name.to_owned(),
            device_type,
        }
    }

    #[test]
    fn keeps_wgpu_when_hardware_vulkan_gpu_is_present() {
        let adapters = vec![
            adapter("AMD Radeon Graphics (RADV RENOIR)", wgpu::DeviceType::IntegratedGpu),
            adapter("llvmpipe (LLVM 19.1.7, 256 bits)", wgpu::DeviceType::Cpu),
        ];
        assert_eq!(select_backend(None, None, &adapters), BackendChoice::KeepDefault);
    }

    #[test]
    fn falls_back_to_tiny_skia_when_only_lavapipe_or_no_vulkan_exists() {
        let lavapipe_only = vec![adapter(
            "llvmpipe (LLVM 21.1.0, 256 bits)",
            wgpu::DeviceType::Cpu,
        )];
        assert_eq!(
            select_backend(None, None, &lavapipe_only),
            BackendChoice::ForceTinySkia
        );
        assert_eq!(select_backend(None, None, &[]), BackendChoice::ForceTinySkia);
    }

    #[test]
    fn treats_named_software_rasterizer_as_non_hardware() {
        let adapters = vec![adapter(
            "SwiftShader Device (Subzero)",
            wgpu::DeviceType::VirtualGpu,
        )];
        assert_eq!(
            select_backend(None, None, &adapters),
            BackendChoice::ForceTinySkia
        );
    }

    #[test]
    fn respects_explicit_user_backend_overrides() {
        let lavapipe_only = vec![adapter("llvmpipe", wgpu::DeviceType::Cpu)];
        assert_eq!(
            select_backend(None, Some("gl"), &lavapipe_only),
            BackendChoice::KeepDefault
        );
        assert_eq!(
            select_backend(Some("wgpu"), None, &lavapipe_only),
            BackendChoice::KeepDefault
        );
        assert_eq!(
            select_backend(Some("tiny-skia"), None, &[]),
            BackendChoice::ExplicitTinySkia
        );
        assert_eq!(
            select_backend(Some("tiny_skia,wgpu"), None, &[]),
            BackendChoice::ExplicitTinySkia
        );
    }
}
