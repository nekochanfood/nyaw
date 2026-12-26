//! 起動時の診断情報。アプリのバージョンと配布形式、OS・カーネル・ウィンドウマネージャー・CPU・GPU・
//! グラフィックス API、VR ランタイムとデバイスを、ユーザーがバグ報告に貼れる1つのブロックとして
//! ログに出力する。情報の収集は各サブシステムの API（配布形式は `update`、デバイス名は
//! `vr`、コントローラーの機種名は `input`）から行い、OS ごとの取得はプラットフォーム側に閉じる。
//!
//! ```text
//! Version:        v2026.0.5-beta.1
//! Build:          466
//! Distribution:   AppImage
//! OS:             Arch Linux x86_64
//! Kernel:         Linux 6.6.114.1-microsoft-standard-WSL2
//! WM:             hyprland
//! CPU:            13th Gen Intel(R) Core(TM) i5-1334U (12) @ 2.50 GHz
//! GPU:            NVIDIA RTX 4070 Ti Super
//! API:            Vulkan 1.4.363
//! Runtime:        openvr
//! Device:         Meta Quest 3
//! Controller:     Oculus Quest3 (Left Controller)
//! Audio:          USB Audio Device (48000 Hz, 2ch)
//! Spatializer:    SteamAudio
//! ```
//! （実際はタブで列を揃える。値の無い項目は行ごと省く。コントローラーは1台につき1行。）

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::path::Component;

use vr::{DeviceNames, Hand, Pose, RawController, Runtime};

/// 1回の起動で集めた診断情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// 表示用の版（`v` 接頭辞を含む形で呼び出し側が渡す）。
    pub version: String,
    /// ビルド番号（コミット数）。分からないビルドでは `None`。
    pub build: Option<u32>,
    /// 配布形式（`source` / `Windows installer` / `AppImage` / `tar.gz` / `deb` / `rpm` / `pacman`）。
    pub distribution: String,
    pub os: Option<String>,
    pub kernel: Option<String>,
    /// ウィンドウマネージャー（Linux）/ DWM（Windows）。
    pub wm: Option<String>,
    pub cpu: Option<String>,
    pub gpu: Option<String>,
    /// グラフィックス API（Direct3D / Vulkan）。
    pub api: Option<String>,
    pub runtime: Option<String>,
    /// HMD の名前。
    pub device: Option<String>,
    /// コントローラーの名前（1台分が1要素）。
    pub controllers: Vec<String>,
    /// 音声出力デバイス（名前と形式）。
    pub audio: Option<String>,
    /// 空間音響の方式。
    pub spatializer: Option<String>,
}

/// ホスト環境のうち OS 側から集める項目。
#[derive(Debug, Default)]
pub(crate) struct Host {
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub wm: Option<String>,
    pub cpu: Option<String>,
    pub gpu: Option<String>,
    pub api: Option<String>,
}

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("no diagnostics backend is implemented for this target");

impl Info {
    /// `version` は表示形（`v2026.0.5-beta.1` など）。`build` はビルド番号。
    /// `devices` は接続直後のバックエンドから取り、`audio` は起動した音声エンジンから取る。
    pub fn collect(
        version: String,
        build: Option<u32>,
        runtime: Option<Runtime>,
        devices: &DeviceNames,
        audio: Option<&audio::Engine>,
    ) -> Self {
        let host = collect_host();
        let (audio_line, spatializer) = audio.map_or((None, None), audio_lines);
        Self {
            version,
            build,
            distribution: distribution(),
            os: host.os,
            kernel: host.kernel,
            wm: host.wm,
            cpu: host.cpu,
            gpu: host.gpu,
            api: host.api,
            runtime: runtime.map(|r| {
                match r {
                    Runtime::OpenVr => "openvr",
                    Runtime::OpenXr => "openxr",
                    Runtime::NoVr => "novr",
                }
                .to_owned()
            }),
            device: devices.hmd.as_deref().and_then(format_hmd_name),
            controllers: format_controllers(&devices.controllers),
            audio: audio_line,
            spatializer,
        }
    }

    /// タブで列を揃えた表示用の塊（行間は改行。末尾に改行は付けない）。
    pub fn format(&self) -> String {
        let mut lines = vec![tabbed("Version:", &self.version)];
        if let Some(build) = self.build {
            lines.push(tabbed("Build:", &build.to_string()));
        }
        lines.push(tabbed("Distribution:", &self.distribution));
        let fields = [
            ("OS:", &self.os),
            ("Kernel:", &self.kernel),
            ("WM:", &self.wm),
            ("CPU:", &self.cpu),
            ("GPU:", &self.gpu),
            ("API:", &self.api),
            ("Runtime:", &self.runtime),
            ("Device:", &self.device),
        ];
        for (label, value) in fields {
            if let Some(value) = value {
                lines.push(tabbed(label, value));
            }
        }
        for controller in &self.controllers {
            lines.push(tabbed("Controller:", controller));
        }
        if let Some(audio) = &self.audio {
            lines.push(tabbed("Audio:", audio));
        }
        if let Some(spatializer) = &self.spatializer {
            lines.push(tabbed("Spatializer:", spatializer));
        }
        lines.join("\n")
    }

    /// 見出し行とともにブロックとしてログに出力する（貼り付けてそのまま使える形にする）。
    pub fn log(&self) {
        logger::info_block!("device and environment information", self.format());
    }
}

/// 集めてそのままログに出力する。
pub fn log(
    version: &str,
    build: Option<u32>,
    runtime: Option<Runtime>,
    devices: &DeviceNames,
    audio: Option<&audio::Engine>,
) {
    Info::collect(version.to_owned(), build, runtime, devices, audio).log();
}

/// 音声エンジンから出力デバイスと空間音響の方式を取る。方式が確定するまで短く待つ
/// （読み込みは別スレッドのため、起動直後は `Starting` のことがある）。
fn audio_lines(engine: &audio::Engine) -> (Option<String>, Option<String>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while engine.spatializer() == audio::Spatializer::Starting
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let spatializer = match engine.spatializer() {
        audio::Spatializer::Starting => "Starting",
        audio::Spatializer::SteamAudio => "SteamAudio",
        audio::Spatializer::Panning => "Panning",
        audio::Spatializer::Unavailable => "Unavailable",
    };
    (
        engine.output().as_ref().map(format_audio),
        Some(spatializer.to_owned()),
    )
}

/// 出力デバイスの名前と形式（サンプルレートとチャンネル数）。
fn format_audio(output: &audio::OutputInfo) -> String {
    format!(
        "{} ({} Hz, {}ch)",
        output.device, output.sample_rate, output.channels
    )
}

/// 実行中のビルドの配布形式。配布物から起動していなければ `source`（`cargo run` など）。
fn distribution() -> String {
    use update::Package;
    match Package::current() {
        Some(Package::WindowsSetup) if is_source_build() => "source".into(),
        Some(Package::WindowsSetup) => "Windows installer".into(),
        Some(Package::AppImage) => "AppImage".into(),
        Some(Package::Tar) => "tar.gz".into(),
        Some(Package::Deb) => "deb".into(),
        Some(Package::Rpm) => "rpm".into(),
        Some(Package::Pacman) => "pacman".into(),
        None => "source".into(),
    }
}

/// ソースからビルドした成果物を実行中か。Windows は配布形式の判別が常にインストーラーになるため、
/// ビルド出力（`target` の下）か開発ビルドかで判別する。
fn is_source_build() -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    std::env::current_exe().is_ok_and(|exe| {
        exe.components()
            .any(|c| matches!(c, Component::Normal(s) if s == "target"))
    })
}

/// ホスト環境の収集は GPU ドライバーや外部コマンドを呼ぶため、返らない場合に備えて別スレッドで待ち時間を区切る
/// （更新の確認など、後続の起動処理を止めない）。間に合わなければ空にする。
fn collect_host() -> Host {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("diagnostics".into())
        .spawn(move || {
            #[cfg(windows)]
            let host = windows::host();
            #[cfg(target_os = "linux")]
            let host = linux::host();
            let _ = tx.send(host);
        });
    if spawned.is_err() {
        return Host::default();
    }
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap_or_default()
}

/// 制御文字（改行・エスケープシーケンスなど）を外す。値が行や端末の状態を壊さないようにする。
fn sanitize(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// `label` の後にタブを付け、値の開始列を16に揃える（タブ幅は8の倍数として数える）。
fn tabbed(label: &str, value: &str) -> String {
    let mut out = String::with_capacity(label.len() + value.len() + 2);
    out.push_str(label);
    let mut col = label.chars().count();
    loop {
        out.push('\t');
        col = (col / 8 + 1) * 8;
        if col >= 16 {
            break;
        }
    }
    out.push_str(&sanitize(value));
    out
}

/// HMD の名前からドライバーの前置き（`{steamvr}` など）を外す。
fn format_hmd_name(name: &str) -> Option<String> {
    let name = name.rsplit('}').next().unwrap_or(name).trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// コントローラーの生の名前を、機種名と手のペアに整える。
fn format_controllers(controllers: &[(Hand, String)]) -> Vec<String> {
    controllers
        .iter()
        .filter_map(|(hand, raw)| {
            let label = match hand {
                Hand::Left => "Left",
                Hand::Right => "Right",
            };
            let raw = raw.rsplit('}').next().unwrap_or(raw).trim();
            if raw.is_empty() {
                return None;
            }
            // レンダーモデル名から機種が分かるものは、その製品名で出す。
            if let Some(model) = input::Model::from_render_model(raw) {
                return Some(format!("{} ({label} Controller)", model.name()));
            }
            // OpenXR のインタラクションプロファイル名は入力層の判定を通す。
            if raw.contains('/') {
                let raw_controller = RawController {
                    hand: *hand,
                    profile: raw.to_owned(),
                    model: String::new(),
                    aim: Pose::IDENTITY,
                    inputs: Vec::new(),
                };
                if let Some(model) = input::Controller::known_model(&raw_controller) {
                    return Some(format!("{} ({label} Controller)", model.name()));
                }
            }
            // それ以外はランタイムの申告そのまま（名前自体に手を含むことがある）。
            Some(raw.to_owned())
        })
        .collect()
}

/// `/etc/os-release` から表示名（`PRETTY_NAME`、無ければ `NAME`）。引用符は外す。
#[cfg(any(target_os = "linux", test))]
fn parse_os_release(text: &str) -> Option<String> {
    let mut name = None;
    let mut pretty = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            pretty = Some(unquote(value));
        } else if let Some(value) = line.strip_prefix("NAME=") {
            name = Some(unquote(value));
        }
    }
    pretty.or(name).filter(|v| !v.is_empty())
}

#[cfg(any(target_os = "linux", test))]
fn unquote(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .to_owned()
}

/// `/proc/sys/kernel/osrelease` の内容に `Linux` を付ける。
#[cfg(any(target_os = "linux", test))]
fn parse_kernel_release(release: &str) -> Option<String> {
    let release = release.trim();
    if release.is_empty() {
        return None;
    }
    Some(if release.starts_with("Linux ") {
        release.to_owned()
    } else {
        format!("Linux {release}")
    })
}

/// 環境変数からウィンドウマネージャー／デスクトップセッションの名前（小文字）。
/// コンポジター固有の変数（Hyprland・sway・i3）を優先し、次にセッション名を見る。
#[cfg(any(target_os = "linux", test))]
fn wm_from_env(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    for (key, name) in [
        ("HYPRLAND_INSTANCE_SIGNATURE", "hyprland"),
        ("SWAYSOCK", "sway"),
        ("I3SOCK", "i3"),
    ] {
        if var(key).is_some_and(|v| !v.is_empty()) {
            return Some(name.into());
        }
    }
    for key in [
        "DESKTOP_SESSION",
        "XDG_SESSION_DESKTOP",
        "XDG_CURRENT_DESKTOP",
        "WINDOW_MANAGER",
    ] {
        if let Some(value) = var(key) {
            let name = value
                .rsplit(['/', ':'])
                .next()
                .unwrap_or_default()
                .trim_end_matches(".desktop")
                .to_ascii_lowercase();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// `/proc/cpuinfo` から CPU 名・論理コア数・周波数を組み立てる。
#[cfg(any(target_os = "linux", test))]
fn parse_cpuinfo(text: &str) -> Option<String> {
    let mut model = None;
    let mut mhz = None;
    let mut cores = 0usize;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "model name" | "Hardware" if model.is_none() => model = Some(value.to_owned()),
            "cpu MHz" if mhz.is_none() => mhz = value.parse::<f64>().ok(),
            "processor" => cores += 1,
            _ => {}
        }
    }
    format_cpu(model?, (cores > 0).then_some(cores), mhz)
}

/// CPU 名に論理コア数と周波数を付ける（朝の `fastfetch` の書き方）。
fn format_cpu(name: String, cores: Option<usize>, mhz: Option<f64>) -> Option<String> {
    let mut out = name;
    if let Some(cores) = cores {
        out.push_str(&format!(" ({cores})"));
    }
    if let Some(mhz) = mhz.filter(|v| *v > 0.0) {
        out.push_str(&format!(" @ {:.2} GHz", mhz / 1000.0));
    }
    (!out.is_empty()).then_some(out)
}

/// Direct3D の feature level（生の値）から表示形を作る。
#[cfg(any(windows, test))]
fn format_direct3d(level: u32) -> String {
    let text = match level {
        0xb100 => "11.1",
        0xb000 => "11.0",
        0xa100 => "10.1",
        0xa000 => "10.0",
        0x9300 => "9.3",
        0x9200 => "9.2",
        0x9100 => "9.1",
        other => return format!("Direct3D 11.0 [level {other:#x}]"),
    };
    format!("Direct3D 11.0 [level {text}]")
}

/// `Vulkan` の API バージョン（32ビットの詰め方）から表示形を作る。
#[cfg(any(target_os = "linux", test))]
fn format_vulkan_version(version: u32) -> String {
    format!(
        "Vulkan {}.{}.{}",
        version >> 22,
        (version >> 12) & 0x3ff,
        version & 0xfff
    )
}

/// `reg query` の出力から名前の値を取り出す（`REG_SZ` / `REG_DWORD`）。
#[cfg(any(windows, test))]
fn parse_reg_value(out: &str, name: &str) -> Option<String> {
    let line = out
        .lines()
        .find(|l| l.contains(name) && l.contains("REG_"))?;
    let rest = line.split_once("REG_")?.1;
    let value = rest.split_whitespace().nth(1)?;
    if rest.starts_with("DWORD") {
        let value = u32::from_str_radix(value.trim_start_matches("0x"), 16).ok()?;
        Some(value.to_string())
    } else {
        Some(value.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sample() -> Info {
        Info {
            version: "v2026.0.5-beta.1".into(),
            build: Some(466),
            distribution: "pacman".into(),
            os: Some("Arch Linux x86_64".into()),
            kernel: Some("Linux 6.6.114.1-microsoft-standard-WSL2".into()),
            wm: Some("hyprland".into()),
            cpu: Some("13th Gen Intel(R) Core(TM) i5-1334U (12) @ 2.50 GHz".into()),
            gpu: Some("NVIDIA RTX 4070 Ti Super".into()),
            api: Some("Vulkan 1.3.281".into()),
            runtime: Some("openvr".into()),
            device: Some("Meta Quest 3".into()),
            controllers: vec!["Oculus Quest3 (Left Controller)".into()],
            audio: Some("USB Audio Device (48000 Hz, 2ch)".into()),
            spatializer: Some("SteamAudio".into()),
        }
    }

    /// 指定された書式そのままにタブで揃うこと。
    #[test]
    fn block_matches_the_requested_format() {
        assert_eq!(
            sample().format(),
            "Version:\tv2026.0.5-beta.1\n\
             Build:\t\t466\n\
             Distribution:\tpacman\n\
             OS:\t\tArch Linux x86_64\n\
             Kernel:\t\tLinux 6.6.114.1-microsoft-standard-WSL2\n\
             WM:\t\thyprland\n\
             CPU:\t\t13th Gen Intel(R) Core(TM) i5-1334U (12) @ 2.50 GHz\n\
             GPU:\t\tNVIDIA RTX 4070 Ti Super\n\
             API:\t\tVulkan 1.3.281\n\
             Runtime:\topenvr\n\
             Device:\t\tMeta Quest 3\n\
             Controller:\tOculus Quest3 (Left Controller)\n\
             Audio:\t\tUSB Audio Device (48000 Hz, 2ch)\n\
             Spatializer:\tSteamAudio"
        );
    }

    #[test]
    fn unknown_fields_are_omitted_and_controllers_repeat_the_label() {
        let mut info = sample();
        info.wm = None;
        info.device = None;
        info.controllers = vec!["A (Left Controller)".into(), "A (Right Controller)".into()];
        let text = info.format();
        assert!(!text.contains("WM:"), "{text}");
        assert!(!text.contains("Device:"), "{text}");
        let controllers: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("Controller:"))
            .collect();
        assert_eq!(controllers.len(), 2, "{text}");
    }

    #[test]
    fn control_characters_are_dropped_from_values() {
        assert_eq!(
            tabbed(
                "WM:",
                "a
b[31mc"
            ),
            "WM:		ab[31mc"
        );
    }

    #[test]
    fn labels_wide_and_narrow_reach_the_same_column() {
        // タブ stops: "OS:" はタブ2つ、"Controller:" は1つでどちらも16列目に揃う。
        assert_eq!(tabbed("OS:", "x"), "OS:\t\tx");
        assert_eq!(tabbed("Controller:", "x"), "Controller:\tx");
        assert_eq!(tabbed("Distribution:", "x"), "Distribution:\tx");
    }

    #[test]
    fn os_release_gives_the_display_name() {
        let text = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
        assert_eq!(parse_os_release(text).as_deref(), Some("Arch Linux"));
        assert_eq!(
            parse_os_release("NAME=Debian GNU/Linux\n").as_deref(),
            Some("Debian GNU/Linux")
        );
        assert_eq!(parse_os_release("ID=arch\n"), None);
    }

    #[test]
    fn kernel_release_gets_the_linux_prefix() {
        assert_eq!(
            parse_kernel_release("6.6.114.1-microsoft-standard-WSL2\n").as_deref(),
            Some("Linux 6.6.114.1-microsoft-standard-WSL2")
        );
        assert_eq!(
            parse_kernel_release("Linux 6.8.0\n").as_deref(),
            Some("Linux 6.8.0")
        );
        assert_eq!(parse_kernel_release(" \n"), None);
    }

    #[test]
    fn window_manager_comes_from_the_environment() {
        let env = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            move |key: &str| map.get(key).cloned()
        };
        assert_eq!(
            wm_from_env(env(&[("HYPRLAND_INSTANCE_SIGNATURE", "abc")])).as_deref(),
            Some("hyprland")
        );
        assert_eq!(
            wm_from_env(env(&[("SWAYSOCK", "/run/sway")])).as_deref(),
            Some("sway")
        );
        assert_eq!(
            wm_from_env(env(&[("DESKTOP_SESSION", "Hyprland")])).as_deref(),
            Some("hyprland")
        );
        assert_eq!(
            wm_from_env(env(&[("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")])).as_deref(),
            Some("gnome")
        );
        assert_eq!(wm_from_env(env(&[])), None);
    }

    #[test]
    fn cpuinfo_gives_name_cores_and_frequency() {
        let mut text = String::new();
        for i in 0..12 {
            text.push_str(&format!("processor\t: {i}\nmodel name\t: 13th Gen Intel(R) Core(TM) i5-1334U\ncpu MHz\t\t: 2500.000\n\n"));
        }
        assert_eq!(
            parse_cpuinfo(&text).as_deref(),
            Some("13th Gen Intel(R) Core(TM) i5-1334U (12) @ 2.50 GHz")
        );
        assert_eq!(parse_cpuinfo(""), None);
    }

    #[test]
    fn controller_names_are_formatted_by_kind() {
        let by_render_model = format_controllers(&[(
            Hand::Left,
            "{oculus}oculus_quest_plus_controller_left".into(),
        )]);
        assert_eq!(by_render_model, ["Meta Quest Touch Plus (Left Controller)"]);

        let by_profile = format_controllers(&[(Hand::Right, "valve/index_controller".into())]);
        assert_eq!(by_profile, ["Valve Index Controller (Right Controller)"]);

        // ランタイムの申告そのまま（手を含む名前）はそのまま出す。
        let verbatim =
            format_controllers(&[(Hand::Left, "Oculus Quest3 (Left Controller)".into())]);
        assert_eq!(verbatim, ["Oculus Quest3 (Left Controller)"]);
    }

    #[test]
    fn hmd_name_drops_the_driver_prefix() {
        assert_eq!(
            format_hmd_name("{steamvr}hmd_vive").as_deref(),
            Some("hmd_vive")
        );
        assert_eq!(
            format_hmd_name("Meta Quest 3").as_deref(),
            Some("Meta Quest 3")
        );
        assert_eq!(format_hmd_name(""), None);
        assert_eq!(format_hmd_name("{steamvr}"), None);
    }

    #[test]
    fn reg_query_output_is_parsed() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\r\n    ProductName    REG_SZ    Windows 11 Pro\r\n    UBR    REG_DWORD    0x1a2b\r\n";
        assert_eq!(
            parse_reg_value(out, "ProductName").as_deref(),
            Some("Windows")
        );
        assert_eq!(parse_reg_value(out, "UBR").as_deref(), Some("6699"));
        assert_eq!(parse_reg_value(out, "Missing"), None);
    }

    #[test]
    fn direct3d_level_is_decoded() {
        assert_eq!(format_direct3d(0xb100), "Direct3D 11.0 [level 11.1]");
        assert_eq!(format_direct3d(0xb000), "Direct3D 11.0 [level 11.0]");
        assert_eq!(format_direct3d(0xa100), "Direct3D 11.0 [level 10.1]");
    }

    #[test]
    fn vulkan_version_is_decoded() {
        // Vulkan 1.3.281 = 1<<22 | 3<<12 | 281
        assert_eq!(
            format_vulkan_version((1 << 22) | (3 << 12) | 281),
            "Vulkan 1.3.281"
        );
    }

    #[test]
    fn audio_output_is_formatted_with_its_format() {
        let output = audio::OutputInfo {
            device: "USB Audio Device".into(),
            sample_rate: 48_000,
            channels: 2,
        };
        assert_eq!(format_audio(&output), "USB Audio Device (48000 Hz, 2ch)");
    }

    /// オフラインのエンジン（出力デバイスなし）でも、方式は取れること。
    #[test]
    fn audio_lines_come_from_the_engine() {
        let engine = audio::Engine::offline(48_000, false);
        let (device, spatializer) = audio_lines(&engine);
        assert_eq!(device, None);
        assert_eq!(spatializer.as_deref(), Some("Panning"));
    }

    #[test]
    fn runtime_labels_are_lowercase() {
        let empty = DeviceNames::default();
        for (runtime, label) in [
            (Runtime::OpenVr, "openvr"),
            (Runtime::OpenXr, "openxr"),
            (Runtime::NoVr, "novr"),
        ] {
            let info = Info::collect("v0".into(), None, Some(runtime), &empty, None);
            assert_eq!(info.runtime.as_deref(), Some(label));
            assert!(
                info.format().contains(&format!("Runtime:\t{label}")),
                "{}",
                info.format()
            );
        }
    }

    /// この環境で実際に集められること（形だけ確認する。値は環境による）。
    #[test]
    fn collecting_on_this_machine_does_not_panic() {
        let info = Info::collect("vtest".into(), Some(1), None, &DeviceNames::default(), None);
        assert_eq!(info.version, "vtest");
        assert!(!info.distribution.is_empty());
        assert!(!info.format().is_empty());
        for value in [&info.os, &info.kernel, &info.cpu].into_iter().flatten() {
            assert!(!value.trim().is_empty());
        }
    }
}
