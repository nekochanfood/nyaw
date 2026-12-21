//! nyaw の設定: カーネルが解釈しない設定（画面の見た目と動作）の定義、読み込み、保存、画面への配信。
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
use kernel::Pose;
use kernel::config::{self, clamp_scale, snap};
use kernel::subsystems::{keyboard::KeyboardType, os};

/// 設定の現在の値（範囲に収め、刻みに丸めたもの）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preferences {
    // `[keyboard]`
    pub keyboard: KeyboardType,
    /// 仮想キーボードの大きさの倍率（等倍 = 1）。
    pub keyboard_scale: f32,
    /// 仮想キーボードのキーの間隔の倍率（等倍 = 1。0 でキーが接する）。
    pub key_gap: f32,
    /// 6 角形の Enter（ISO / JIS）の右側を伸ばす量（1u。0 で標準の幅）。右端に並ぶキーも同じだけ伸びる。
    pub enter_stretch: f32,
    /// 仮想キーボードのキーを押した音を鳴らす。
    pub key_sound: bool,
    /// キーを押した音の音量（0〜1）。
    pub key_sound_volume: f32,
    /// OS キーボードでも、OS の設定に合わせずに nyaw のキーボードを使う。
    pub os_own_keyboards: bool,
    // `[ui]`
    pub tooltips: bool,
    pub tap_sound: bool,
    pub hover_sound: bool,
    // `[design]`
    pub theme: ThemeChoice,
    /// パーソナルカラー。選んでいなければ `None`（既定の色味）。
    pub personal_color: Option<PersonalColor>,
    /// 自分で作ったパーソナルカラーの履歴（新しい順。空きは `None`）。
    pub color_history: [Option<PersonalColor>; COLOR_HISTORY],
    /// 文字の大きさの倍率（等倍 = 1）。
    pub text_scale: f32,
    /// すべての文字を太字にする。
    pub bold_text: bool,
    /// 画面の動き（遷移・フェード・波紋・パネルの出入り）を止め、終わりの状態へ即座に切り替える。
    pub reduce_motion: bool,
    /// 画面の本文の書体（組み込みか、プラグインの書体）。
    pub plugin_font: FontChoice,
    // `[i18n]`
    pub language: Language,
    // `[wrist]`
    pub wrist_design: WristChoice,
    /// 時計の時の数字を 12 時間で出す（`false` は 24 時間）。
    pub wrist_hour12: bool,
    /// wrist を掴んで置き直した姿勢（左手首での値）。置き直していない・設定ファイルの値が壊れていれば `None`。
    pub wrist_offset: Option<Pose>,
    /// wrist の大きさの倍率（等倍 = 1）。
    pub wrist_scale: f32,
    // `[toast]`
    pub notification_anchor: NotificationAnchor,
    // `[dashboard]`
    pub dashboard_style: DashboardStyle,
    /// ダッシュボードの距離（m。はめた画面の中心まで）。
    pub dashboard_distance: f32,
    /// ダッシュボードの高さ（m。上が +。0 で画面の中心が目の高さの 0.05m 下）。
    pub dashboard_height: f32,
    // `[settings]`
    pub pointer_tuning: PointerTuning,
    // `[setup]`
    pub setup_done: bool,
    // `[updater]`
    pub update_channel: UpdateChannel,
}

impl Default for Preferences {
    fn default() -> Self {
        Self::from_tables(Tables::default())
    }
}

/// 設定の変更（[`set`]）。設定ファイルの、コメントに示すキーへ書き戻す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Preference {
    /// 仮想キーボードの種類（`keyboard.kind`）。
    Keyboard(KeyboardType),
    /// 仮想キーボードの大きさの倍率（`keyboard.scale`。範囲に収め、刻みに丸める）。
    KeyboardScale(f32),
    /// 仮想キーボードのキーの間隔の倍率（`keyboard.key_gap`。範囲に収め、刻みに丸める）。
    KeyGap(f32),
    /// 6 角形の Enter の右側を伸ばす量（1u。`keyboard.enter_stretch`。範囲に収め、刻みに丸める）。
    EnterStretch(f32),
    /// 仮想キーボードのキー押下音を再生するか（`keyboard.key_sound`）。
    KeySound(bool),
    /// キー押下音の音量（`keyboard.key_sound_volume`。0〜1 に収め、刻みに丸める）。
    KeySoundVolume(f32),
    /// OS キーボードでも nyaw のキーボードを使う（`keyboard.os_own_keyboards`）。
    OsOwnKeyboards(bool),
    /// ツールチップを表示するか（`ui.tooltips`）。
    Tooltips(bool),
    /// タップ時（`ui.tap_sound`）・ホバー時（`ui.hover_sound`）の効果音を再生するか。
    TapSound(bool),
    HoverSound(bool),
    /// テーマ（`design.theme`）。
    Theme(ThemeChoice),
    /// パーソナルカラー（`design.personal_color`）。範囲の外の値は範囲に収める。
    PersonalColor(PersonalColor),
    /// 自作の色をパーソナルカラーに設定し、履歴（`design.color_history`）の先頭に記録する。同じ色は 1 つだけ残し、古いものから削除する。
    CustomColor(PersonalColor),
    /// 文字の大きさの倍率（`design.text_scale`。範囲に収め、刻みに丸める）。
    TextScale(f32),
    /// すべての文字を太字にするか（`design.bold_text`）。
    BoldText(bool),
    /// 画面の動きを止めるか（`design.reduce_motion`）。
    ReduceMotion(bool),
    /// 画面の言語（`i18n.language`）。
    Language(Language),
    /// 画面の本文の書体（`design.plugin_font`）。
    PluginFont(FontChoice),
    /// wrist の文字盤のデザイン（`wrist.design`）。
    WristDesign(WristChoice),
    /// 時計の時の数字を 12 時間で出すか（`wrist.hour12`）。
    WristHour12(bool),
    /// wrist を掴んで再配置した姿勢（`wrist.offset`。左手首での値）。取り付けは wrist が行う。
    WristOffset(Pose),
    /// wrist の大きさの倍率（`wrist.scale`。範囲に収める）。
    WristScale(f32),
    /// 通知を視界の端に表示する位置（`toast.anchor`）。
    NotificationAnchor(NotificationAnchor),
    /// ダッシュボードのスタイル（`dashboard.style`）。
    DashboardStyle(DashboardStyle),
    /// ダッシュボードの距離（m。`dashboard.distance`。範囲に収め、刻みに丸める）。
    DashboardDistance(f32),
    /// ダッシュボードの高さ（m。目の高さの 0.05m 下からの相対で上が +。`dashboard.height`。範囲に収め、刻みに丸める）。
    DashboardHeight(f32),
    /// 設定画面のポインタの動きの調整方式（`settings.pointer_tuning`）。
    PointerTuning(PointerTuning),
    /// セットアップウィザードを完了したか（`setup.done`）。
    SetupDone(bool),
    /// アップデートのチャンネル（`updater.channel`）。
    UpdateChannel(UpdateChannel),
}

/// 設定ファイルに書き込む 1 件（テーブル、キー、値）。
type Write = (&'static str, &'static str, toml::Value);

fn dashboard_distance(v: f32) -> f32 {
    let (min, max) = (DASHBOARD_DISTANCE_MIN, DASHBOARD_DISTANCE_MAX);
    snap(v, min, max, DASHBOARD_STEP, DASHBOARD_DISTANCE)
}

fn dashboard_height(v: f32) -> f32 {
    let (min, max) = (DASHBOARD_HEIGHT_MIN, DASHBOARD_HEIGHT_MAX);
    snap(v, min, max, DASHBOARD_STEP, 0.0)
}

/// 掴んで変えた大きさのため、刻みには丸めない。数でない値は等倍。
fn wrist_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(WRIST_SCALE_MIN, WRIST_SCALE_MAX)
    } else {
        1.0
    }
}

fn keyboard_scale(v: f32) -> f32 {
    clamp_scale(v, KEYBOARD_SCALE_MIN, KEYBOARD_SCALE_MAX)
}

fn key_gap(v: f32) -> f32 {
    clamp_scale(v, KEY_GAP_MIN, KEY_GAP_MAX)
}

fn enter_stretch(v: f32) -> f32 {
    snap(v, 0.0, ENTER_STRETCH_MAX, ENTER_STRETCH_STEP, 0.0)
}

fn volume(v: f32) -> f32 {
    clamp_scale(v, 0.0, 1.0)
}

fn text_scale(v: f32) -> f32 {
    clamp_scale(v, TEXT_SCALE_MIN, TEXT_SCALE_MAX)
}

impl Preferences {
    /// カーネルが解釈しないテーブル（`kernel::Kernel::app_config`）から読み込む。
    pub fn load(app: &toml::Table) -> Self {
        Self::from_tables(Tables::read(app))
    }

    fn from_tables(t: Tables) -> Self {
        Self {
            keyboard: t.keyboard.kind,
            keyboard_scale: t.keyboard.scale.map_or(1.0, keyboard_scale),
            key_gap: t.keyboard.key_gap.map_or(1.0, key_gap),
            enter_stretch: t.keyboard.enter_stretch.map_or(0.0, enter_stretch),
            key_sound: t.keyboard.key_sound.unwrap_or(true),
            key_sound_volume: t.keyboard.key_sound_volume.map_or(1.0, volume),
            os_own_keyboards: t.keyboard.os_own_keyboards,
            tooltips: t.ui.tooltips.unwrap_or(true),
            tap_sound: t.ui.tap_sound.unwrap_or(true),
            hover_sound: t.ui.hover_sound.unwrap_or(true),
            theme: t.design.chosen_theme(),
            personal_color: t.design.personal_color.map(PersonalColor::clamped),
            color_history: std::array::from_fn(|i| {
                let color = t.design.color_history.get(i);
                color.copied().map(PersonalColor::clamped)
            }),
            text_scale: t.design.text_scale.map_or(1.0, text_scale),
            bold_text: t.design.bold_text,
            reduce_motion: t.design.reduce_motion,
            plugin_font: t.design.plugin_font,
            language: t.i18n.language.unwrap_or_default(),
            wrist_design: t.wrist.design,
            wrist_hour12: t.wrist.hour12,
            wrist_offset: t.wrist.offset.and_then(WristOffset::pose),
            wrist_scale: wrist_scale(t.wrist.scale.unwrap_or(1.0)),
            notification_anchor: t.toast.anchor,
            dashboard_style: t.dashboard.style,
            dashboard_distance: dashboard_distance(
                t.dashboard.distance.unwrap_or(DASHBOARD_DISTANCE),
            ),
            dashboard_height: dashboard_height(t.dashboard.height.unwrap_or(0.0)),
            pointer_tuning: t.settings.pointer_tuning,
            setup_done: t.setup.done,
            update_channel: t.updater.channel,
        }
    }

    /// 変更を反映し、設定ファイルに書き込む内容を返す。
    fn apply(&mut self, change: Preference) -> Vec<Write> {
        let (table, key, value) = match change {
            Preference::Keyboard(k) => {
                self.keyboard = k;
                ("keyboard", "kind", config::value(k))
            }
            Preference::KeyboardScale(s) => {
                self.keyboard_scale = keyboard_scale(s);
                ("keyboard", "scale", config::value(self.keyboard_scale))
            }
            Preference::KeyGap(g) => {
                self.key_gap = key_gap(g);
                ("keyboard", "key_gap", config::value(self.key_gap))
            }
            Preference::EnterStretch(e) => {
                self.enter_stretch = enter_stretch(e);
                let e = config::value(self.enter_stretch);
                ("keyboard", "enter_stretch", e)
            }
            Preference::KeySound(b) => {
                self.key_sound = b;
                ("keyboard", "key_sound", config::value(b))
            }
            Preference::KeySoundVolume(v) => {
                self.key_sound_volume = volume(v);
                let v = config::value(self.key_sound_volume);
                ("keyboard", "key_sound_volume", v)
            }
            Preference::OsOwnKeyboards(b) => {
                self.os_own_keyboards = b;
                ("keyboard", "os_own_keyboards", config::value(b))
            }
            Preference::Tooltips(b) => {
                self.tooltips = b;
                ("ui", "tooltips", config::value(b))
            }
            Preference::TapSound(b) => {
                self.tap_sound = b;
                ("ui", "tap_sound", config::value(b))
            }
            Preference::HoverSound(b) => {
                self.hover_sound = b;
                ("ui", "hover_sound", config::value(b))
            }
            Preference::Theme(t) => {
                self.theme = t;
                // 以前の版が書いた `plugin_theme` が残っていると、次の起動でそちらが優先されるので、打ち消す。
                return vec![
                    ("design", "theme", config::value(t)),
                    (
                        "design",
                        "plugin_theme",
                        config::value(FontChoice::Standard),
                    ),
                ];
            }
            Preference::PluginFont(f) => {
                self.plugin_font = f;
                ("design", "plugin_font", config::value(f))
            }
            Preference::PersonalColor(c) => {
                let c = c.clamped();
                self.personal_color = Some(c);
                ("design", "personal_color", config::value(c))
            }
            Preference::CustomColor(c) => {
                // 選択の反映は `PersonalColor` と同じ（先に書き戻す）。続けて履歴を書き戻す。
                let mut writes = self.apply(Preference::PersonalColor(c));
                let c = c.clamped();
                let mut history: Vec<_> = self.color_history.into_iter().flatten().collect();
                history.retain(|&h| h != c);
                history.insert(0, c);
                history.truncate(COLOR_HISTORY);
                self.color_history = std::array::from_fn(|i| history.get(i).copied());
                writes.push(("design", "color_history", config::value(history)));
                return writes;
            }
            Preference::TextScale(s) => {
                self.text_scale = text_scale(s);
                ("design", "text_scale", config::value(self.text_scale))
            }
            Preference::BoldText(b) => {
                self.bold_text = b;
                ("design", "bold_text", config::value(b))
            }
            Preference::ReduceMotion(b) => {
                self.reduce_motion = b;
                ("design", "reduce_motion", config::value(b))
            }
            Preference::Language(l) => {
                self.language = l;
                ("i18n", "language", config::value(l))
            }
            Preference::WristDesign(d) => {
                self.wrist_design = d;
                ("wrist", "design", config::value(d))
            }
            Preference::WristOffset(p) => {
                let o = WristOffset::from(p);
                self.wrist_offset = o.pose();
                ("wrist", "offset", config::value(o))
            }
            Preference::WristHour12(b) => {
                self.wrist_hour12 = b;
                ("wrist", "hour12", config::value(b))
            }
            Preference::WristScale(s) => {
                self.wrist_scale = wrist_scale(s);
                ("wrist", "scale", config::value(self.wrist_scale))
            }
            Preference::NotificationAnchor(a) => {
                self.notification_anchor = a;
                ("toast", "anchor", config::value(a))
            }
            Preference::DashboardStyle(s) => {
                self.dashboard_style = s;
                ("dashboard", "style", config::value(s))
            }
            Preference::DashboardDistance(d) => {
                self.dashboard_distance = dashboard_distance(d);
                let d = config::value(self.dashboard_distance);
                ("dashboard", "distance", d)
            }
            Preference::DashboardHeight(h) => {
                self.dashboard_height = dashboard_height(h);
                let h = config::value(self.dashboard_height);
                ("dashboard", "height", h)
            }
            Preference::PointerTuning(t) => {
                self.pointer_tuning = t;
                ("settings", "pointer_tuning", config::value(t))
            }
            Preference::SetupDone(b) => {
                self.setup_done = b;
                ("setup", "done", config::value(b))
            }
            Preference::UpdateChannel(c) => {
                self.update_channel = c;
                ("updater", "channel", config::value(c))
            }
        };
        vec![(table, key, value)]
    }
}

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

/// 変更をキューイングする（フレームループが次の [`sync`] で反映する）。
pub fn set(change: Preference, cx: &mut App) {
    cx.default_global::<State>().changes.push(change);
}

/// 初回は `app`（`kernel::Kernel::app_config`）から読み込み、キューの変更を反映して `store` に保存を頼む。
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
        let mut current = Preferences::from_tables(tables);
        // 言語を決めていなければ、OS の表示言語で始める（決めるまで設定ファイルには書かない）。設定ファイルを使う起動に限り、
        // テストは実行環境の言語に左右されないようにする。
        if store.is_some() && undecided {
            current.language = os::ui_language()
                .and_then(|code| Language::from_code(&code))
                .unwrap_or_default();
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
