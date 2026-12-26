//! Linux のホスト情報。OS・カーネル・CPU は `/etc/os-release` と `/proc` から読み、
//! GPU と Vulkan の版は Vulkan ローダーを通して列挙する。
use std::ffi::CStr;

use super::{
    Host, format_vulkan_version, parse_cpuinfo, parse_kernel_release, parse_os_release, wm_from_env,
};

pub fn host() -> Host {
    let (gpu, api) = vulkan();
    Host {
        os: read("/etc/os-release")
            .and_then(|text| parse_os_release(&text))
            .map(|name| format!("{name} {}", std::env::consts::ARCH)),
        kernel: read("/proc/sys/kernel/osrelease").and_then(|text| parse_kernel_release(&text)),
        wm: wm_from_env(|key| std::env::var(key).ok()),
        cpu: read("/proc/cpuinfo").and_then(|text| parse_cpuinfo(&text)),
        gpu,
        api: Some(api),
    }
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Vulkan の物理デバイスから GPU 名と API の版を取る。ローダーが無ければ GPU は `None`、API は `Vulkan`。
fn vulkan() -> (Option<String>, String) {
    let fallback = (None, "Vulkan".to_owned());
    let Ok(entry) = (unsafe { ash::Entry::load() }) else {
        return fallback;
    };
    let info = ash::vk::InstanceCreateInfo::default();
    let Ok(instance) = (unsafe { entry.create_instance(&info, None) }) else {
        return fallback;
    };
    let devices = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
    // 外付け・内蔵より先に単体 GPU を選ぶ（ノート PC で描画に使うのはそちらことが多い）。
    let rank = |t: ash::vk::PhysicalDeviceType| match t {
        ash::vk::PhysicalDeviceType::DISCRETE_GPU => 3,
        ash::vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
        ash::vk::PhysicalDeviceType::VIRTUAL_GPU => 1,
        _ => 0,
    };
    let mut best: Option<(i32, String, String)> = None;
    for device in devices {
        let props = unsafe { instance.get_physical_device_properties(device) };
        let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
            .to_string_lossy()
            .trim()
            .to_owned();
        if name.is_empty() {
            continue;
        }
        let score = rank(props.device_type);
        if best.as_ref().is_none_or(|(s, _, _)| score >= *s) {
            best = Some((score, name, format_vulkan_version(props.api_version)));
        }
    }
    unsafe { instance.destroy_instance(None) };
    match best {
        Some((_, name, api)) => (Some(name), api),
        None => fallback,
    }
}
