//! リセット（一般 → リセット）: 辞書データ、手首の時計の配置、すべてのデータを、確認してから初期状態に戻す。
//!
//! すべてのデータは、動いている nyaw の終了処理で書き戻されるものがあるため、再起動してから消す。再起動の前にファイル
//! （[`REQUEST`]）を作り、起動した nyaw が設定を読む前に、そのファイルがあればデータを消す（[`erase_if_requested`]）。
//! 起動オプションでは要求しない。オプションは更新後の再起動にも引き継がれるため、もう一度消すおそれがある。

use std::path::PathBuf;
use std::rc::Rc;

use design::components::{self, Variant};
use design::{Icon, Theme, icons, spacing};
use gpui::{App, Context, Div, Window, div, prelude::*, px, rgba};
use kernel::PanelId;
use kernel::subsystems::{desktop, ime, os};
use preferences::Preference;
use ui::keyboard::{forget_failed, reset_dictionaries};

use crate::{Settings, confirm::Confirm};

/// すべてのデータのリセットを要求するファイルの名前（設定の保存先に置く）。
const REQUEST: &str = "reset-requested";

/// 画面に並べる行の `debug_selector`・アイコン・名前の i18n キー。
pub(crate) const ROWS: [(&str, &Icon, &str); 3] = [
    (
        "reset-dictionary",
        &icons::BOOK_BOOKMARK,
        "settings.reset.dictionary",
    ),
    ("reset-wrist", &icons::WATCH, "settings.reset.wrist"),
    ("reset-all", &icons::TRASH, "settings.reset.all"),
];

/// 確認のダイアログを、設定画面のパネルの子として開く関数。
type Ask = fn(PanelId, &mut Window, &mut App);

/// 再起動できず、すべてのデータのリセットを始められなかった。
struct RestartFailed;

impl gpui::Global for RestartFailed {}

pub(crate) fn page(theme: &Theme, cx: &mut Context<Settings>) -> Vec<Div> {
    let asks: [Ask; 3] = [ask_dictionary, ask_wrist, ask_all];
    let failed = [
        forget_failed(cx),
        false,
        cx.try_global::<RestartFailed>().is_some(),
    ];
    let failed = ROWS.iter().zip(failed).filter(|(_, failed)| *failed);
    let failed: Vec<_> = failed
        .map(|(&(id, _, key), _)| {
            div()
                .debug_selector(move || format!("{id}-failed"))
                .px(px(spacing::LG))
                .pb(px(spacing::MD))
                .text_color(rgba(theme.danger_text))
                .child(i18n::t(cx, &format!("{key}_failed")))
        })
        .collect();
    let rows = ROWS.into_iter().zip(asks).map(|((id, glyph, key), ask)| {
        components::menu_item(theme, id, glyph, i18n::t(cx, key))
            .on_click(cx.listener(move |this, _, window, cx| ask(this.panel, window, cx)))
    });
    vec![components::list(theme, rows).children(failed)]
}

fn ask_dictionary(panel: PanelId, window: &mut Window, cx: &mut App) {
    let confirm = Confirm {
        icon: &icons::BOOK_BOOKMARK,
        title: i18n::t(cx, "settings.reset.dictionary_title"),
        body: i18n::t(cx, "settings.reset.dictionary_body"),
        ok: i18n::t(cx, "settings.reset.ok"),
        variant: Variant::Danger,
        action: Rc::new(|_, cx| reset_dictionaries(cx)),
    };
    confirm.open(panel, window, cx);
}

fn ask_wrist(panel: PanelId, window: &mut Window, cx: &mut App) {
    let confirm = Confirm {
        icon: &icons::WATCH,
        title: i18n::t(cx, "settings.reset.wrist_title"),
        body: i18n::t(cx, "settings.reset.wrist_body"),
        ok: i18n::t(cx, "settings.reset.ok"),
        variant: Variant::Danger,
        action: Rc::new(|_, cx| {
            preferences::set(Preference::WristOffset(None), cx);
            preferences::set(Preference::WristScale(1.0), cx);
        }),
    };
    confirm.open(panel, window, cx);
}

/// すべてのデータを消す前に、2回確認する。
fn ask_all(panel: PanelId, window: &mut Window, cx: &mut App) {
    let confirm = Confirm {
        icon: &icons::TRASH,
        title: i18n::t(cx, "settings.reset.all_title"),
        body: i18n::t(cx, "settings.reset.all_body"),
        ok: i18n::t(cx, "settings.reset.ok"),
        variant: Variant::Danger,
        action: Rc::new(move |window, cx| ask_all_again(panel, window, cx)),
    };
    confirm.open(panel, window, cx);
}

fn ask_all_again(panel: PanelId, window: &mut Window, cx: &mut App) {
    let confirm = Confirm {
        icon: &icons::WARNING,
        title: i18n::t(cx, "settings.reset.all_again_title"),
        body: i18n::t(cx, "settings.reset.all_again_body"),
        ok: i18n::t(cx, "settings.reset.all_again_ok"),
        variant: Variant::Danger,
        action: Rc::new(move |window, cx| updater::after_apps_quit(panel, restart, window, cx)),
    };
    confirm.open(panel, window, cx);
}

/// すべてのデータのリセットを要求して、再起動する。再起動できなければ要求を取り消す。
fn restart(cx: &mut App) {
    if let Err(e) = request_and_restart(cx) {
        logger::error!("cannot restart to reset all data", error = e);
        cx.set_global(RestartFailed);
        cx.refresh_windows();
    }
}

fn request_and_restart(cx: &mut App) -> Result<(), String> {
    let exe = os::launch_path().map_err(|e| e.to_string())?;
    let request = os::config_dir().ok_or("no configuration directory")?;
    let request = request.join(REQUEST);
    os::write_file(&request, "").map_err(|e| e.to_string())?;
    updater::relaunch(&exe, cx).inspect_err(|_| {
        let _ = os::remove_file(&request);
    })
}

/// 起動の最初に、設定を読む前に呼ぶ。前の nyaw がすべてのデータのリセットを要求していれば（[`restart`]）、データを消して
/// 結果を返す。要求が無ければ `None`。`alone` は、ほかの nyaw が動いていないか。動いていれば、使用中のデータを消さずに `Err` を返す。
pub fn erase_if_requested(alone: bool) -> Option<Result<(), String>> {
    let request = os::config_dir()?.join(REQUEST);
    if !os::is_file(&request) {
        return None;
    }
    // 要求を先に取り消す。残すと、次に起動したときに、新しく保存したデータまで消す。
    let taken = os::remove_file(&request).map_err(|e| format!("{}: {e}", request.display()));
    Some(taken.and_then(|()| match alone {
        true => erase(&user_data()),
        false => Err("another nyaw is running".into()),
    }))
}

/// すべてのデータのリセットで消すもの。ログと、起動時に再生成するファイル（SteamVR に登録するマニフェストなど）は残す。
fn user_data() -> Vec<PathBuf> {
    let mut paths = plugins::saved_paths();
    paths.extend(kernel::config::path());
    paths.extend(ime::data_dir());
    // 開発版は、データの保存先（[`os::data_dir`]）をリリース版と共有する。リリース版のプラグインなどは消さない。
    if !cfg!(debug_assertions) {
        paths.extend(plugins::installed_dir());
        paths.extend(desktop::screencast_token_path());
    }
    paths
}

/// `paths` をすべて消す。消せないものがあっても残りは消し、消せなかったものをまとめて返す。
fn erase(paths: &[PathBuf]) -> Result<(), String> {
    let failed = paths.iter().filter_map(|path| {
        let e = os::remove_path(path).err()?;
        Some(format!("{}: {e}", path.display()))
    });
    let failed: Vec<_> = failed.collect();
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("\n")),
    }
}

#[cfg(test)]
mod tests {
    // 消すファイルを一時ディレクトリーに用意するため、ファイル操作の制限（`clippy.toml`）を外す。
    #![allow(clippy::disallowed_methods)]

    use super::*;

    /// ファイルもフォルダーも消し、無いものは飛ばす。指定していないものは残す。
    #[test]
    fn erase_removes_only_the_listed_paths() {
        let dir = std::env::temp_dir().join(format!("nyaw-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ime/mozc")).unwrap();
        for file in ["config.toml", "ime/mozc/history", "nyaw.log"] {
            std::fs::write(dir.join(file), "x").unwrap();
        }
        let paths = ["config.toml", "ime", "missing"].map(|name| dir.join(name));
        assert_eq!(erase(&paths), Ok(()));
        assert!(paths.iter().all(|path| !path.exists()));
        assert!(dir.join("nyaw.log").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 消すのは設定の保存先の中のものだけで、保存先そのものは消さない。テストは開発版なので、リリース版と共有する場所は含まない。
    #[test]
    fn only_data_of_this_build_is_erased() {
        let config = os::config_dir().unwrap();
        let paths = user_data();
        assert!(paths.contains(&config.join("config.toml")));
        assert!(paths.contains(&config.join("ime")));
        for path in paths {
            assert_eq!(path.parent(), Some(config.as_path()), "{}", path.display());
        }
    }
}
