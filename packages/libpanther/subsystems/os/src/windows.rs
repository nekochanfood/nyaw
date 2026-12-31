//! Windows の保存先・ランタイム検出・タイマー・GPU 設定。
use std::io;
use std::path::PathBuf;

/// このアプリを次回起動するときに指定するパス（実行ファイル）。
pub fn launch_path() -> io::Result<PathBuf> {
    Ok(crate::side_by_side::launcher(std::env::current_exe()?))
}

/// OS のタイマーの精度を 1ms に設定する（プロセス終了まで有効）。Windows の既定は 15.6ms 刻みで、
/// フレームループの「1ms 譲る」待機が1刻みに丸められてフレームが延長される。
pub fn precise_timers() {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(period: u32) -> u32;
    }
    // SAFETY: 整数を渡すだけの Win32 API。
    unsafe {
        timeBeginPeriod(1);
    }
}

/// OS の表示言語の言語タグ（`ja`、`zh-CN`、`zh-Hant-TW` など）。決まっていなければ `None`。
pub fn ui_locale() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn LCIDToLocaleName(locale: u32, name: *mut u16, len: i32, flags: u32) -> i32;
    }
    let mut name = [0u16; 85];
    // SAFETY: 引数の無い Win32 API と、長さを渡したバッファーへの書き込み。
    let len = unsafe {
        let langid = GetUserDefaultUILanguage();
        LCIDToLocaleName(u32::from(langid), name.as_mut_ptr(), name.len() as i32, 0)
    };
    // 戻り値は終端の NUL を含む長さ。失敗は0。
    let len = usize::try_from(len).ok()?.checked_sub(1)?;
    crate::locale_tag(&String::from_utf16_lossy(&name[..len]))
}

/// OS の表示言語（ISO 639-1 の2文字など。`ja`、`fr`）。決まっていなければ `None`。
pub fn ui_language() -> Option<String> {
    crate::primary_language(&ui_locale()?)
}

/// このプロセスの GPU スケジューリングの優先度を引き上げる（プロセス終了まで有効。D3D11 も Vulkan も対象）。
/// 既定（通常）のままだと、ゲームが GPU を占有している間は小さな描画もゲームのフレームの後ろにキューイングされ、
/// リードバックの完了待機が1回 100ms 近くになりフレームループごと停止する。
/// REALTIME は管理者権限が必要なため HIGH を使用する。成功したか返す。
pub fn high_gpu_priority() -> bool {
    const D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH: i32 = 4;
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn D3DKMTSetProcessSchedulingPriorityClass(process: isize, priority: i32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
    }
    // SAFETY: 自プロセスの疑似ハンドルと整数を渡すだけ。戻り値は NTSTATUS（0が成功）。
    unsafe {
        D3DKMTSetProcessSchedulingPriorityClass(
            GetCurrentProcess(),
            D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH,
        ) == 0
    }
}

/// 管理者に昇格した権限で動いているか。調べられなければ、昇格しているものとして扱う（権限を絞る判断に使うため）。
pub fn elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0;
    // SAFETY: 自プロセスのトークンを開き、大きさを渡した構造体に書かせてから閉じる。
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        read.is_err() || elevation.TokenIsElevated != 0
    }
}

/// コンソールを持たない（`windows` サブシステムの）プロセスに標準エラー出力の先を用意する。
/// 端末から起動されていればその端末に、そうでなければ新しいコンソールウィンドウを作成する。既に存在すれば何も行わない。
pub fn attach_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole};
    // SAFETY: 定数を渡すだけの Win32 API。失敗（既にコンソールがある等）は無視してよい。
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            let _ = AllocConsole();
        }
    }
}

/// エラーのダイアログを表示し、閉じられるまで待機する（コンソールが無くてもユーザーに視認可能）。
pub fn error_dialog(title: &str, text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::HSTRING;
    // SAFETY: 所有者なしのダイアログに、呼び出しの間だけ生きている文字列を渡す。
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// エラーと、続け方を選ぶボタンのダイアログを表示し、閉じられるまで待機する。`action` のボタンが押されたら `true`、
/// `close` のボタンか Esc などで閉じられたら `false`。表示できなければ、選択肢の無い [`error_dialog`] を表示して `false` を返す。
pub fn error_dialog_with_action(
    title: &str,
    heading: &str,
    text: &str,
    action: &str,
    close: &str,
) -> bool {
    use windows::Win32::UI::Controls::{
        TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_ERROR_ICON,
        TDF_ALLOW_DIALOG_CANCELLATION, TaskDialogIndirect,
    };
    use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDOK};
    use windows::core::{HSTRING, PCWSTR};
    let wide = [title, heading, text, action, close].map(HSTRING::from);
    let [wide_title, wide_heading, wide_text, wide_action, wide_close] =
        wide.each_ref().map(|s| PCWSTR(s.as_ptr()));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: IDOK.0,
            pszButtonText: wide_action,
        },
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL.0,
            pszButtonText: wide_close,
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: wide_title,
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_ERROR_ICON,
        },
        pszMainInstruction: wide_heading,
        pszContent: wide_text,
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        ..Default::default()
    };
    let mut pressed = 0;
    // SAFETY: 所有者なしのダイアログに、呼び出しの間だけ生きている文字列とボタンの配列を渡す。
    match unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) } {
        Ok(()) => pressed == IDOK.0,
        Err(e) => {
            logger::warn!("cannot show a dialog with buttons", error = e);
            error_dialog(title, &format!("{heading}\n\n{text}"));
            false
        }
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// アプリの設定の保存先: `%LOCALAPPDATA%\<識別子>`（開発版は [`crate::AppInfo::config_name`]）。
pub fn config_dir() -> Option<PathBuf> {
    Some(env_path("LOCALAPPDATA")?.join(crate::app().config_name()))
}

/// ユーザーのデータの置き場: `%LOCALAPPDATA%\<識別子>`。
pub fn data_dir() -> Option<PathBuf> {
    let root = env_path("LOCALAPPDATA")?;
    Some(root.join(crate::app().id))
}

/// ログファイルの置き場: `%LOCALAPPDATA%\<識別子>\logs`。
pub fn log_dir() -> Option<PathBuf> {
    let root = env_path("LOCALAPPDATA")?;
    Some(root.join(crate::app().id).join("logs"))
}

/// SteamVR はインストール時に `openvrpaths.vrpath` を書き出す。存在すれば OpenVR が利用可能。
pub fn openvr_paths_file() -> Option<PathBuf> {
    let dir = env_path("LOCALAPPDATA")?;
    Some(dir.join("openvr").join("openvrpaths.vrpath")).filter(|p| p.exists())
}

/// 設定されていれば、アクティブな OpenXR ランタイムのマニフェスト。
pub fn openxr_runtime_manifest() -> Option<PathBuf> {
    if let Some(p) = env_path("XR_RUNTIME_JSON") {
        return Some(p);
    }
    active_runtime_from_registry().filter(|p| p.exists())
}

/// `reg query` の出力から `ActiveRuntime` の値（マニフェストのパス）を取り出す。
fn parse_reg_value(out: &str) -> Option<PathBuf> {
    let line = out.lines().find(|l| l.contains("REG_SZ"))?;
    let value = line.split_once("REG_SZ")?.1.trim();
    (!value.is_empty()).then(|| PathBuf::from(value))
}

/// `HKLM\SOFTWARE\Khronos\OpenXR\1` の `ActiveRuntime`。
// ponytail: reg.exe を呼び出す（依存を追加しない）。毎回プロセスを起動するため、頻繁に呼び出すなら winreg にする。
fn active_runtime_from_registry() -> Option<PathBuf> {
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Khronos\OpenXR\1",
            "/v",
            "ActiveRuntime",
        ])
        .output()
        .ok()?;
    parse_reg_value(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_language_is_a_language_code() {
        // 実行環境に左右されるため、値は確認せず、形だけを確認する。
        if let Some(language) = ui_language() {
            assert!(
                language.chars().all(|c| c.is_ascii_lowercase()),
                "{language}"
            );
        }
    }

    #[test]
    fn parses_reg_query_output() {
        let out = r"
HKEY_LOCAL_MACHINE\SOFTWARE\Khronos\OpenXR\1
    ActiveRuntime    REG_SZ    C:\Program Files\SteamVR\steamxr_win64.json
";
        assert_eq!(
            parse_reg_value(out),
            Some(PathBuf::from(
                r"C:\Program Files\SteamVR\steamxr_win64.json"
            ))
        );
        assert_eq!(parse_reg_value("ERROR: not found"), None);
    }

    #[test]
    fn config_dir_is_namespaced() {
        // CI のシェルには LOCALAPPDATA が設定されている。
        let name = if cfg!(debug_assertions) {
            "app-dev"
        } else {
            "app"
        };
        assert!(config_dir().unwrap().ends_with(name));
    }

    #[test]
    fn log_dir_is_namespaced() {
        assert!(
            log_dir()
                .unwrap()
                .ends_with(std::path::Path::new("app").join("logs"))
        );
    }

    #[test]
    fn raises_gpu_priority_without_admin() {
        assert!(high_gpu_priority());
    }
}
