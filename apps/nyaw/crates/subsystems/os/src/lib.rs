//! OS サブシステム。保存先・ランタイム検出・タイマー精度・GPU 優先度を提供する（Windows / Linux）。
//! OS 固有の実装はバックエンドに閉じ、上位層へ公開しない。

use std::{fs, io, path::Path};

mod app;
pub use app::{AppInfo, app, set_app};
pub mod keyboard;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    attach_console, config_dir, data_dir, error_dialog, high_gpu_priority, launch_path, log_dir,
    openvr_paths_file, openxr_runtime_manifest, precise_timers, ui_language,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{
    attach_console, config_dir, data_dir, data_search_dirs, error_dialog, file_uri_path,
    high_gpu_priority, launch_path, log_dir, openvr_paths_file, openxr_runtime_manifest,
    precise_timers, running_appimage, ui_language,
};

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("no OS backend is implemented for this target");

/// ロケール名（`ja_JP.UTF-8`、`fr-FR` など）の言語部分（`ja`、`fr`。小文字）。地域と文字コードは参照しない。
/// 言語を指さない名前（`C`、`POSIX`）や空は `None`。
fn primary_language(locale: &str) -> Option<String> {
    let language = locale
        .split(['_', '.', '@', '-'])
        .next()?
        .to_ascii_lowercase();
    (!language.is_empty() && language != "c" && language != "posix").then_some(language)
}

/// `path` に `contents` を書き込む（親ディレクトリが存在しなければ作成する）。内容が同一であれば書き込まない。
pub fn write_file(path: &Path, contents: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_name_gives_its_language() {
        assert_eq!(primary_language("ja_JP.UTF-8").as_deref(), Some("ja"));
        assert_eq!(
            primary_language("en-GB").as_deref(),
            Some("en"),
            "地域は参照しない"
        );
        assert_eq!(primary_language("FR").as_deref(), Some("fr"));
        assert_eq!(primary_language("C"), None);
        assert_eq!(primary_language("C.UTF-8"), None);
        assert_eq!(primary_language(""), None);
    }

    /// WiVRn は、`Categories` に `X-WiVRn-VR` を含む `.desktop` だけをアプリの一覧に載せる。
    #[test]
    fn the_desktop_entry_is_listed_by_wivrn() {
        let entry = include_str!("../../../../installer/nyaw.desktop");
        let categories = entry
            .lines()
            .find_map(|l| l.strip_prefix("Categories="))
            .expect("Categories is missing");
        assert!(
            categories.split(';').any(|c| c == "X-WiVRn-VR"),
            "{categories}"
        );
    }
}
