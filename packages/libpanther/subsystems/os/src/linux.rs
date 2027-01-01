//! Linux の保存先・ランタイム検出・タイマー・GPU 設定。保存先は XDG Base Directory に従う。
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// Linux の `sleep` は hrtimer によりナノ秒単位の精度を持つため、タイマーの精度は変更しない。
pub fn precise_timers() {}

/// OS の表示言語の言語タグ（`ja`、`zh-CN`、`zh-Hant-TW` など）。決まっていなければ `None`。
pub fn ui_locale() -> Option<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))?;
    crate::locale_tag(&locale)
}

/// OS の表示言語（ISO 639-1 の2文字など。`ja`、`fr`）。決まっていなければ `None`。
pub fn ui_language() -> Option<String> {
    crate::primary_language(&ui_locale()?)
}

/// Linux には GPU のスケジューリング優先度をプロセス単位で引き上げる汎用の API がない（Vulkan のキューの優先度は
/// デバイスの生成時に指定する）。常に `false` を返す。
// ponytail: VK_EXT_global_priority / VK_KHR_global_priority を使えばキューの優先度を上げられるが、wgpu にはこれを指定する手段がない。
pub fn high_gpu_priority() -> bool {
    false
}

/// root の権限で動いているか。
pub fn elevated() -> bool {
    // SAFETY: 引数が無く、失敗しない呼び出し。
    unsafe { libc::geteuid() == 0 }
}

/// 端末から起動された Linux のプロセスは、標準エラー出力を端末から引き継ぐ。そのため何も行わない。
pub fn attach_console() {}

/// エラーのダイアログを zenity または kdialog で表示し、閉じられるまで待機する。どちらも利用できなければログに記録する。
pub fn error_dialog(title: &str, text: &str) {
    let shown = [
        ("zenity", vec!["--error", "--title", title, "--text", text]),
        ("kdialog", vec!["--title", title, "--error", text]),
    ]
    .into_iter()
    .any(|(program, args)| {
        std::process::Command::new(program)
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    });
    if !shown {
        // ダイアログを表示できない場合は、ログ（標準エラー出力とファイル）にのみ記録する。
        logger::error!("cannot show an error dialog", title = title, text = text);
    }
}

/// エラーと、続け方を選ぶボタンのダイアログを zenity または kdialog で表示し、閉じられるまで待機する。`action` のボタンが
/// 押されたら `true`、`close` のボタンか Esc などで閉じられたら `false`。どちらも利用できなければログに記録する。
pub fn error_dialog_with_action(
    title: &str,
    heading: &str,
    text: &str,
    action: &str,
    close: &str,
) -> bool {
    let message = format!("{heading}\n\n{text}");
    let answer = [
        (
            "zenity",
            vec![
                "--question",
                "--title",
                title,
                "--text",
                &message,
                "--ok-label",
                action,
                "--cancel-label",
                close,
            ],
        ),
        (
            "kdialog",
            vec![
                "--title",
                title,
                "--yes-label",
                action,
                "--no-label",
                close,
                "--yesno",
                &message,
            ],
        ),
    ]
    .into_iter()
    .find_map(|(program, args)| {
        let status = std::process::Command::new(program).args(args).status();
        // 0は `action`、1は `close`。それ以外は表示できていない。
        match status.ok()?.code()? {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    });
    answer.unwrap_or_else(|| {
        logger::error!("cannot show an error dialog", title = title, text = message);
        false
    })
}

/// このアプリを次回起動するときに指定するパス。AppImage の実行ファイルは一時的なマウント先にあり、終了すると
/// 参照できなくなるため、AppImage ファイル（`APPIMAGE`）を返す。それ以外は、`PATH` にある起動用のコマンド
/// （[`command_of`]）を返し、無ければ実行ファイルを返す。
pub fn launch_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    Ok(appimage_of(&exe)
        .or_else(|| command_of(&exe, &path))
        .unwrap_or(exe))
}

/// `path`（`PATH` の値）にある、`exe` を起動するコマンド。別のビルドの同名のコマンドを返さないよう、リンク先が `exe` か、
/// 同じ導入先のラッパー（`<導入先>/lib/<名前>/<名前>` を起動する `<導入先>/bin/<名前>`）であるものに限る。
fn command_of(exe: &Path, path: &OsStr) -> Option<PathBuf> {
    let name = exe.file_name()?;
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|command| {
            command.canonicalize().is_ok_and(|real| {
                let prefix = real.parent().and_then(Path::parent);
                real == exe || prefix.is_some_and(|p| p.join("lib").join(name).join(name) == exe)
            })
        })
}

/// 実行中のアプリを収める AppImage ファイル。AppImage から起動していなければ `None`。
pub fn running_appimage() -> Option<PathBuf> {
    appimage_of(&std::env::current_exe().ok()?)
}

fn appimage_of(exe: &Path) -> Option<PathBuf> {
    containing_appimage(exe, env_path("APPIMAGE"), env_path("APPDIR"))
}

/// `exe` を収める AppImage。2つの環境変数は子プロセスにも引き継がれるため、`exe` が `appdir` の下にある場合に限る。
fn containing_appimage(
    exe: &Path,
    appimage: Option<PathBuf>,
    appdir: Option<PathBuf>,
) -> Option<PathBuf> {
    let appdir = appdir?;
    // `current_exe` はシンボリックリンクを解決したパスを返すため、`appdir` も解決して比較する。
    let appdir = appdir.canonicalize().unwrap_or(appdir);
    appimage.filter(|_| exe.starts_with(appdir))
}

/// `file` の URI が指す、このマシンのパス。ホストは空か `localhost` に限り、パーセントエンコードを復号する。
/// それ以外の URI と、復号できないものは `None`。
pub fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut input = path.bytes();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digit = |d: Option<u8>| (d? as char).to_digit(16);
        let (high, low) = (digit(input.next())?, digit(input.next())?);
        bytes.push((high * 16 + low) as u8);
    }
    Some(OsString::from_vec(bytes).into())
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        // XDG Base Directory の仕様に従い、相対パスは無効として扱う。
        .filter(|p| p.is_absolute())
}

fn home() -> Option<PathBuf> {
    env_path("HOME")
}

/// `$XDG_CONFIG_HOME`（既定 `~/.config`）。
fn xdg_config_home() -> Option<PathBuf> {
    env_path("XDG_CONFIG_HOME").or_else(|| Some(home()?.join(".config")))
}

/// `$XDG_DATA_HOME`（既定 `~/.local/share`）。
fn xdg_data_home() -> Option<PathBuf> {
    env_path("XDG_DATA_HOME").or_else(|| Some(home()?.join(".local").join("share")))
}

/// `$XDG_STATE_HOME`（既定 `~/.local/state`）。ログの保存先に使用する。
fn xdg_state_home() -> Option<PathBuf> {
    env_path("XDG_STATE_HOME").or_else(|| Some(home()?.join(".local").join("state")))
}

/// 共有データ（`.desktop` ファイルやアイコン）の検索先。優先度の高い順に、`$XDG_DATA_HOME`、
/// `$XDG_DATA_DIRS`（既定 `/usr/local/share:/usr/share`）を返す。
pub fn data_search_dirs() -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").ok();
    search_dirs(xdg_data_home(), system.as_deref())
}

fn search_dirs(user: Option<PathBuf>, system: Option<&str>) -> Vec<PathBuf> {
    let system = system
        .filter(|v| !v.is_empty())
        .unwrap_or("/usr/local/share:/usr/share");
    user.into_iter()
        .chain(
            system
                .split(':')
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        )
        .collect()
}

/// アプリの設定の保存先: `$XDG_CONFIG_HOME/<識別子>`（開発版は [`crate::AppInfo::config_name`]）。
pub fn config_dir() -> Option<PathBuf> {
    Some(xdg_config_home()?.join(crate::app().config_name()))
}

/// ユーザーのデータの保存先: `$XDG_DATA_HOME/<識別子>`。
pub fn data_dir() -> Option<PathBuf> {
    Some(xdg_data_home()?.join(crate::app().id))
}

/// ログファイルの保存先: `$XDG_STATE_HOME/<識別子>/logs`。
pub fn log_dir() -> Option<PathBuf> {
    Some(xdg_state_home()?.join(crate::app().id).join("logs"))
}

/// SteamVR はインストール時に `$XDG_CONFIG_HOME/openvr/openvrpaths.vrpath` を書き出す。存在すれば OpenVR を利用できる。
pub fn openvr_paths_file() -> Option<PathBuf> {
    Some(xdg_config_home()?.join("openvr").join("openvrpaths.vrpath")).filter(|p| p.exists())
}

/// アクティブな OpenXR ランタイムのマニフェスト（設定されていなければ `None`）。OpenXR ローダーと同じ順序
/// （`XR_RUNTIME_JSON` > `$XDG_CONFIG_HOME` > `$XDG_CONFIG_DIRS`（既定 `/etc/xdg`） > `/etc`）で探索する。
pub fn openxr_runtime_manifest() -> Option<PathBuf> {
    if let Some(p) = env_path("XR_RUNTIME_JSON") {
        return Some(p);
    }
    let config_dirs = std::env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/etc/xdg".into());
    xdg_config_home()
        .into_iter()
        .chain(config_dirs.split(':').map(PathBuf::from))
        .chain([PathBuf::from("/etc")])
        .map(|dir| dir.join("openxr").join("1").join("active_runtime.json"))
        .find(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_of_this_machine_are_decoded() {
        for (uri, path) in [
            ("file:///tmp/a%20b/%E3%81%AB.png", "/tmp/a b/に.png"),
            ("file://localhost/tmp/a", "/tmp/a"),
        ] {
            assert_eq!(file_uri_path(uri), Some(PathBuf::from(path)), "{uri}");
        }
        for other in [
            "file://host/tmp/a",
            "file:relative",
            "file:///tmp/%zz",
            "file:///tmp/a%2",
            "file:///tmp/%+1",
            "https://example.com/a",
            "/tmp/a",
        ] {
            assert_eq!(file_uri_path(other), None, "{other}");
        }
    }

    #[test]
    fn the_users_data_directory_comes_before_the_system_ones() {
        let user = Some(PathBuf::from("/home/u/.local/share"));
        assert_eq!(
            search_dirs(user.clone(), Some("/opt/share:relative::/usr/share")),
            ["/home/u/.local/share", "/opt/share", "/usr/share"].map(PathBuf::from),
            "相対パスと空の要素は無視する"
        );
        for unset in [None, Some("")] {
            assert_eq!(
                search_dirs(user.clone(), unset),
                ["/home/u/.local/share", "/usr/local/share", "/usr/share"].map(PathBuf::from)
            );
        }
    }

    #[test]
    fn an_appimage_is_launched_by_its_own_file() {
        let appimage = Some(PathBuf::from("/home/u/test.AppImage"));
        let appdir = Some(PathBuf::from("/tmp/.mount_testXXXX"));
        let inside = Path::new("/tmp/.mount_testXXXX/usr/bin/test");
        assert_eq!(
            containing_appimage(inside, appimage.clone(), appdir.clone()),
            appimage
        );
        assert_eq!(
            containing_appimage(Path::new("/usr/bin/test"), appimage.clone(), appdir.clone()),
            None,
            "別の AppImage から起動された場合は、引き継いだ環境変数を使わない"
        );
        assert_eq!(containing_appimage(inside, appimage, None), None);
        assert_eq!(containing_appimage(inside, None, appdir), None);
    }

    #[test]
    fn an_installed_app_is_launched_by_its_command() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("os-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = |path: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            // `current_exe` と同じく、シンボリックリンクを解決したパスにする
            path.canonicalize().unwrap()
        };
        let exe = file("v1/lib/test/test");
        let wrapper = file("v1/bin/test");
        let other = file("v2/lib/test/test");
        let (bin, command) = (root.join("bin"), root.join("bin/test"));
        std::fs::create_dir(&bin).unwrap();
        let path = std::env::join_paths([Path::new("relative"), &root.join("none"), &bin]).unwrap();

        assert_eq!(command_of(&exe, &path), None, "コマンドが無い");
        for (target, expected) in [
            (&exe, Some(&command)),
            (&wrapper, Some(&command)),
            (&other, None),
        ] {
            symlink(target, &command).unwrap();
            assert_eq!(command_of(&exe, &path).as_ref(), expected, "{target:?}");
            std::fs::remove_file(&command).unwrap();
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn config_dir_is_namespaced() {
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
}
