//! Windows のホスト情報。レジストリーを `reg.exe` で読み（`os` のランタイム検出と同じ）、
//! GPU 名と Direct3D の feature level は DXGI のアダプターで実際にデバイスを作って確認する。
use windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE;

use super::{Host, format_cpu, format_direct3d, parse_reg_value};

const CURRENT_VERSION: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const CPU0: &str = r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0";
const DISPLAY_CLASS: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

pub fn host() -> Host {
    let (dxgi_gpu, api) = direct3d();
    Host {
        os: os_name(),
        kernel: kernel_version(),
        wm: Some("DWM".into()),
        cpu: cpu_name(),
        gpu: dxgi_gpu.or_else(gpu_name),
        api,
    }
}

/// DXGI のアダプター（ソフトウェアレンダラーを除く）で D3D11 デバイスを作り、
/// 実際に得られた feature level とアダプターの名前を返す。作れなければ両方 `None`。
fn direct3d() -> (Option<String>, Option<String>) {
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{
                D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
            },
            Direct3D11::{
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                ID3D11Device,
            },
            Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory6},
        },
    };
    use windows::core::Interface;

    let Ok(factory) = (unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS::default()) }) else {
        return (None, None);
    };
    let factory: IDXGIFactory6 = factory;
    for index in 0.. {
        let adapter = match unsafe { factory.EnumAdapters(index) } {
            Ok(adapter) => match adapter.cast::<IDXGIAdapter1>() {
                Ok(adapter) => adapter,
                Err(_) => break,
            },
            Err(_) => break,
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        let name = String::from_utf16_lossy(&desc.Description)
            .trim_matches('\0')
            .trim()
            .to_owned();
        let mut device: Option<ID3D11Device> = None;
        let mut level = D3D_FEATURE_LEVEL::default();
        let created = unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[
                    D3D_FEATURE_LEVEL_11_1,
                    D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_10_1,
                ]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                None,
            )
        };
        if created.is_ok() && device.is_some() {
            return (
                (!name.is_empty()).then_some(name),
                Some(format_direct3d(level.0 as u32)),
            );
        }
    }
    (None, None)
}

fn reg_output(key: &str, name: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    // コンソールなしで起動したときに、reg.exe のウィンドウを出さない。
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .args(["query", key, "/v", name])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `REG_SZ` の値（空白を含みうるため、型の後ろ全部を取る）。
fn reg_string(key: &str, name: &str) -> Option<String> {
    let out = reg_output(key, name)?;
    let line = out
        .lines()
        .find(|l| l.contains(name) && l.contains("REG_SZ"))?;
    let value = line.split_once("REG_SZ")?.1.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// `REG_DWORD` の値。
fn reg_dword(key: &str, name: &str) -> Option<String> {
    parse_reg_value(&reg_output(key, name)?, name)
}

fn os_name() -> Option<String> {
    let mut name = reg_string(CURRENT_VERSION, "ProductName")?;
    if let Some(display) = reg_dword(CURRENT_VERSION, "DisplayVersion")
        .or_else(|| reg_string(CURRENT_VERSION, "DisplayVersion"))
    {
        name.push(' ');
        name.push_str(&display);
    }
    name.push(' ');
    name.push_str(std::env::consts::ARCH);
    Some(name)
}

fn kernel_version() -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for name in [
        "CurrentMajorVersionNumber",
        "CurrentMinorVersionNumber",
        "CurrentBuildNumber",
        "UBR",
    ] {
        if let Some(value) =
            reg_dword(CURRENT_VERSION, name).or_else(|| reg_string(CURRENT_VERSION, name))
        {
            parts.push(value);
        }
    }
    (!parts.is_empty()).then(|| format!("Windows NT {}", parts.join(".")))
}

fn cpu_name() -> Option<String> {
    let name = reg_string(CPU0, "ProcessorNameString")?;
    let mhz = reg_dword(CPU0, "~MHz").and_then(|v| v.parse::<f64>().ok());
    let cores = std::thread::available_parallelism().ok().map(|n| n.get());
    format_cpu(name, cores, mhz)
}

fn gpu_name() -> Option<String> {
    // 表示アダプターの列挙は0000から順にあり、先頭が通常の主アダプター。
    for i in 0..16 {
        if let Some(desc) = reg_string(&format!(r"{DISPLAY_CLASS}\{i:04}"), "DriverDesc") {
            return Some(desc);
        }
    }
    None
}
