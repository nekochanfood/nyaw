//! nyaw の設定: カーネルが解釈しない設定（画面の見た目と動作）の定義、読み込み、保存、画面への通知。
//!
//! 画面は [`get`] で現在の値を読み、[`set`] で変更をキューイングする。フレームループ（`ui::sync_settings`）が [`sync`] で
//! 反映し、設定ファイルへ書き戻す。カーネルが解釈する設定は `kernel::Settings` と `kernel::Setting` が扱う。

mod keyboards;
mod tables;
mod values;

pub use keyboards::*;
pub use tables::*;
pub use values::*;

use gpui::App;
use kernel::config;
use kernel::subsystems::os;

/// 設定の現在の値と、反映待ちの変更（GPUI のグローバル）。
#[derive(Default)]
pub struct State {
    pub current: Preferences,
    /// 画面がキューイングした変更。フレームループが [`sync`] で反映する。
    pub changes: Vec<Preference>,
    /// キーボードの一覧。長さが決まらず [`Preferences`] を `Copy` のまま保てないため、分けて持つ。
    keyboards: Keyboards,
    /// 一覧を変えて、まだ保存していない。
    keyboards_changed: bool,
    loaded: bool,
}

impl gpui::Global for State {}

/// 現在の値（未読み込みであれば既定値）。
pub fn get(cx: &App) -> Preferences {
    cx.try_global::<State>()
        .map(|s| s.current)
        .unwrap_or_default()
}

/// 画面を起動する前に出すダイアログの言語。設定で決めていなければ、[`sync`] と同じく OS の表示言語にする。
pub fn startup_language(app: &toml::Table) -> Language {
    Tables::read(app)
        .i18n
        .language
        .unwrap_or_else(system_language)
}

/// OS の表示言語（対応していなければ翻訳の元の言語）。
fn system_language() -> Language {
    os::ui_locale()
        .and_then(|locale| Language::from_locale(&locale))
        .unwrap_or_default()
}

/// 変更をキューイングする（フレームループが次の [`sync`] で反映する）。
pub fn set(change: Preference, cx: &mut App) {
    cx.default_global::<State>().changes.push(change);
}

/// 初回は `app`（`kernel::Kernel::app_config`）から読み込み、キューの変更を反映して `store` に保存を要求する。
/// `store` が `None` のテスト用のカーネルでは書き込まない。初回の読み込みか、値が変わった場合は `true`。
pub fn sync(app: &toml::Table, store: Option<&config::Store>, cx: &mut App) -> bool {
    let state = cx.default_global::<State>();
    let first = !state.loaded;
    if first {
        state.loaded = true;
        let tables = Tables::read(app);
        let undecided = tables.i18n.language.is_none();
        if !state.keyboards_changed {
            let keyboard = &tables.keyboard;
            state.keyboards = Keyboards::read(keyboard.list.clone(), keyboard.selected);
        }
        let mut current = Preferences::from_tables(&tables);
        // 言語を決めていなければ、OS の表示言語で始める（決めるまで設定ファイルには書かない）。設定ファイルを使う起動に限り、
        // テストは実行環境の言語に左右されないようにする。
        if store.is_some() && undecided {
            current.language = system_language();
        }
        state.current = current;
    }
    let before = state.current;
    for change in std::mem::take(&mut state.changes) {
        for (table, key, value) in state.current.apply(change) {
            if let Some(store) = store {
                store.write(table, key, value);
            }
        }
    }
    let keyboards = std::mem::take(&mut state.keyboards_changed);
    if let Some(store) = store.filter(|_| keyboards) {
        for (table, key, value) in state.keyboards.writes() {
            store.write(table, key, value);
        }
    }
    first || keyboards || state.current != before
}

#[cfg(test)]
mod tests;
