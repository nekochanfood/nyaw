//! 設定ファイルのうち、このクレートが読むテーブルの定義。

use kernel::subsystems;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{
    DashboardStyle, FontChoice, Language, NotificationAnchor, PersonalColor, PointerTuning,
    ThemeChoice, UpdateChannel, WristChoice, WristOffset,
};

/// `config.toml` のうち、このクレートが読むテーブル。フィールドの名前がテーブルの名前で、その値を受け取って動作を変える
/// クレートの名前にする（テスト `every_table_is_a_crate_table`）。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tables {
    pub keyboard: KeyboardTable,
    pub ui: UiTable,
    pub design: DesignTable,
    pub i18n: I18nTable,
    pub wrist: WristTable,
    pub toast: ToastTable,
    pub dashboard: DashboardTable,
    pub settings: SettingsTable,
    pub setup: SetupTable,
    pub updater: UpdaterTable,
}

impl Tables {
    /// カーネルが解釈しないテーブル（[`kernel::config::Config::app`]）から読み取る。読み取れないテーブルは、警告を記録して
    /// そのテーブルだけを既定値にする。
    pub fn read(app: &toml::Table) -> Self {
        fn table<T: Default + DeserializeOwned>(app: &toml::Table, name: &str) -> T {
            let Some(value) = app.get(name) else {
                return T::default();
            };
            value.clone().try_into().unwrap_or_else(|e| {
                logger::warn!(
                    "invalid settings table, using defaults",
                    table = name,
                    error = e
                );
                T::default()
            })
        }
        Self {
            keyboard: table(app, "keyboard"),
            ui: table(app, "ui"),
            design: table(app, "design"),
            i18n: table(app, "i18n"),
            wrist: table(app, "wrist"),
            toast: table(app, "toast"),
            dashboard: table(app, "dashboard"),
            settings: table(app, "settings"),
            setup: table(app, "setup"),
            updater: table(app, "updater"),
        }
    }
}

/// `[keyboard]`: 仮想キーボード。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardTable {
    /// 種類（`full` / `tenkeyless` / `compact`）。省略で `tenkeyless`。画面での切り替えはここへ書き戻される。
    pub kind: subsystems::keyboard::KeyboardType,
    /// 大きさの倍率（[`crate::KEYBOARD_SCALE_MIN`]〜[`crate::KEYBOARD_SCALE_MAX`]）。省略で等倍。画面での切り替えはここへ書き戻される。
    pub scale: Option<f32>,
    /// キーの間隔の倍率（[`crate::KEY_GAP_MIN`]〜[`crate::KEY_GAP_MAX`]）。省略で等倍。画面での切り替えはここへ書き戻される。
    pub key_gap: Option<f32>,
    /// 6 角形の Enter の右側を伸ばす量（1u。0〜[`crate::ENTER_STRETCH_MAX`]、[`crate::ENTER_STRETCH_STEP`] の刻み）。
    /// 省略で 0（標準の幅）。長方形の Enter の配列では効かない。画面での切り替えはここへ書き戻される。
    pub enter_stretch: Option<f32>,
    /// キーを押した音を鳴らすか。省略で `true`。画面での切り替えはここへ書き戻される。
    pub key_sound: Option<bool>,
    /// キーを押した音の音量（0〜1。[`kernel::SCALE_STEP`] の刻み）。省略で 1。画面での切り替えはここへ書き戻される。
    pub key_sound_volume: Option<f32>,
    /// OS キーボードでも、OS の設定に合わせずに nyaw のキーボード（`list` の `selected`）を使うか。地球儀のキーでの選択は
    /// ここへ書き戻される。
    pub os_own_keyboards: bool,
    /// nyaw のキーボードの一覧（[`crate::LanguageKeyboard`] の配列）。省略で、初めて使うときに OS の配列と画面の言語から作る。
    /// 読み取れない項目があってもほかの項目を使えるよう、項目ごとに読み取る。画面での変更はここへ書き戻される。
    pub list: Vec<toml::Value>,
    /// 選んでいるキーボードの、`list` の中の位置。省略で先頭。画面での切り替えはここへ書き戻される。
    pub selected: usize,
}

/// `[ui]`: ツールチップと操作音。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTable {
    /// 指している要素の説明（ツールチップ）を表示するか。省略で `true`。画面での切り替えはここへ書き戻される。
    pub tooltips: Option<bool>,
    /// タップ時・ホバー時の効果音を再生するか。省略で `true`。画面での切り替えはここへ書き戻される。
    pub tap_sound: Option<bool>,
    pub hover_sound: Option<bool>,
}

/// `[design]`: テーマ、パーソナルカラー、文字。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignTable {
    /// テーマ（[`ThemeChoice::key`]。`dark`、`light`、`midnight` か、プラグインのテーマの
    /// `<プラグインの ID>/<テーマの ID>`）。省略で `dark`。画面での切り替えはここへ書き戻される。
    pub theme: ThemeChoice,
    /// パーソナルカラー（`lightness` / `chroma` / `hue` の表）。省略で既定の色。画面での切り替えはここへ書き戻される。
    pub personal_color: Option<PersonalColor>,
    /// 自分で作ったパーソナルカラーの履歴（色の表の配列。新しい順で [`crate::COLOR_HISTORY`] 個まで）。省略で空。作るたびにここへ書き戻される。
    pub color_history: Vec<PersonalColor>,
    /// 文字の大きさの倍率（[`crate::TEXT_SCALE_MIN`]〜[`crate::TEXT_SCALE_MAX`]）。省略で等倍。画面での切り替えはここへ書き戻される。
    pub text_scale: Option<f32>,
    /// すべての文字を太字にするか。省略で `false`。画面での切り替えはここへ書き戻される。
    pub bold_text: bool,
    /// 画面の動きを止めるか。省略で `false`。画面での切り替えはここへ書き戻される。
    pub reduce_motion: bool,
    /// 以前の版がプラグインのテーマを書いていたキー。読むだけに使う（[`DesignTable::theme`]）。テーマを選び直すと
    /// `standard` を書き、次の起動から `theme` を使わせる。
    pub plugin_theme: FontChoice,
    /// 画面の本文の書体（`standard` か、プラグインの書体の `<プラグインの ID>/<書体の ID>`）。省略で `standard`。
    /// 画面での切り替えはここへ書き戻される。
    pub plugin_font: FontChoice,
}

impl DesignTable {
    /// 選んだテーマ。以前の版が `plugin_theme` に書いたテーマがあれば、それを引き継ぐ。以前のテーマは 1 つのファイルに
    /// ダークとライトを持ち、明暗は `theme` で決まっていたので、ライトなら、そのライトの色を読み込んだテーマ
    /// （ID の末尾が `-light`。`plugins` の `theme.rs`）を選ぶ。
    pub(crate) fn chosen_theme(&self) -> ThemeChoice {
        let FontChoice::Plugin(name) = self.plugin_theme else {
            return self.theme;
        };
        let light = self.theme == ThemeChoice::Light;
        let name = format!("{name}{}", if light { "-light" } else { "" });
        ThemeChoice::plugin(&name).unwrap_or(self.theme)
    }
}

/// `[i18n]`: 画面の言語。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct I18nTable {
    /// 画面の言語（`en` / `ja`）。省略で OS の表示言語（対応していなければ `en`）。画面での切り替えはここへ書き戻される。
    pub language: Option<Language>,
}

/// `[wrist]`: 腕時計パネル。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WristTable {
    /// 文字盤のデザイン（[`WristChoice::key`]。組み込みの `chronometer` など、またはプラグインの文字盤の
    /// `<プラグインの ID>/<文字盤の ID>`）。省略で `chronometer`。画面での切り替えはここへ書き戻される。
    pub design: WristChoice,
    /// 時の数字を 12 時間で出すか。省略で `false`（24 時間）。画面での切り替えはここへ書き戻される。
    pub hour12: bool,
    /// 掴んで置き直した姿勢（`position` / `orientation` の表。[`WristOffset`]）。省略で手首の既定の位置。
    /// 掴んで離すとここへ書き戻される。
    pub offset: Option<WristOffset>,
    /// 大きさの倍率（[`crate::WRIST_SCALE_MIN`]〜[`crate::WRIST_SCALE_MAX`]）。省略で等倍。掴んで大きさを変えるとここへ書き戻される。
    pub scale: Option<f32>,
}

/// `[toast]`: 通知のトースト表示。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToastTable {
    /// 通知を視界の端に出す位置（[`NotificationAnchor`]）。省略で `bottom`。画面での切り替えはここへ書き戻される。
    pub anchor: NotificationAnchor,
}

/// `[dashboard]`: ダッシュボードのスタイルと置き場所。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardTable {
    /// スタイル（[`DashboardStyle`]）。省略で `immersive`。画面での切り替えはここへ書き戻される。
    pub style: DashboardStyle,
    /// 距離（m。[`crate::DASHBOARD_DISTANCE_MIN`]〜[`crate::DASHBOARD_DISTANCE_MAX`]）。省略で [`crate::DASHBOARD_DISTANCE`]。
    pub distance: Option<f32>,
    /// 高さ（m。[`crate::DASHBOARD_HEIGHT_MIN`]〜[`crate::DASHBOARD_HEIGHT_MAX`]）。目の高さの 0.05m 下を 0 とし、上を正とする。省略で 0。
    pub height: Option<f32>,
}

/// `[settings]`: 設定画面の表示。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsTable {
    /// ポインタの動きの調整のしかた（`simple` / `detailed`）。省略で `simple`。画面での切り替えはここへ書き戻される。
    pub pointer_tuning: PointerTuning,
}

/// `[setup]`: セットアップウィザード。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupTable {
    /// ウィザードを終えたか。省略で `false`（初回起動でウィザードを出す）。終えるとここへ書き戻される。
    pub done: bool,
}

/// `[updater]`: アップデートの確認。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdaterTable {
    /// アップデートのチャンネル（`stable` / `nightly`）。省略で `stable`。画面での切り替えはここへ書き戻される。
    pub channel: UpdateChannel,
}
