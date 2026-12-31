//! 設定の値の型と範囲。

use kernel::SCALE_STEP;
use kernel::config::Range;
use kernel::vr;
use serde::{Deserialize, Serialize};

/// 文字の大きさの倍率（[`crate::DesignTable::text_scale`]）の範囲。刻みは [`kernel::SCALE_STEP`]。画面内のレイアウトは変更しないため、
/// 文字がコンテナに収まる倍率までとする。
pub const TEXT_SCALE_MIN: f32 = 0.8;
pub const TEXT_SCALE_MAX: f32 = 1.5;
pub const TEXT_SCALE_RANGE: Range = Range::new(TEXT_SCALE_MIN, TEXT_SCALE_MAX, SCALE_STEP);
/// 仮想キーボードの大きさの倍率（[`crate::KeyboardTable::scale`]）の範囲。刻みは [`kernel::SCALE_STEP`]。
pub const KEYBOARD_SCALE_MIN: f32 = 0.5;
pub const KEYBOARD_SCALE_MAX: f32 = 2.0;
pub const KEYBOARD_SCALE_RANGE: Range =
    Range::new(KEYBOARD_SCALE_MIN, KEYBOARD_SCALE_MAX, SCALE_STEP);
/// 仮想キーボードのキーの間隔の倍率（[`crate::KeyboardTable::key_gap`]。種類の既定の隙間に掛ける）の範囲。刻みは [`kernel::SCALE_STEP`]。
pub const KEY_GAP_MIN: f32 = 0.0;
pub const KEY_GAP_MAX: f32 = 2.0;
pub const KEY_GAP_RANGE: Range = Range::new(KEY_GAP_MIN, KEY_GAP_MAX, SCALE_STEP);
/// キーを押した音の音量（[`crate::KeyboardTable::key_sound_volume`]）と、振動の強さ（[`crate::UiTable::haptics_strength`]）の範囲と
/// 刻み。
pub const VOLUME_RANGE: Range = Range::new(0.0, 1.0, SCALE_STEP);
/// 6角形の Enter（ISO / JIS）の右側を伸ばす量（1u。[`crate::KeyboardTable::enter_stretch`]）の範囲と刻み。最小（0）が
/// 標準の幅。伸ばすと右端に並ぶキーも同じだけ伸びる。上限は配置（`keyboard::MAX_STRETCH`）と共有する。
pub const ENTER_STRETCH_MAX: f32 = kernel::subsystems::keyboard::MAX_STRETCH;
pub const ENTER_STRETCH_RANGE: Range = Range::new(0.0, ENTER_STRETCH_MAX, 0.25);

/// ダッシュボードの配置（[`crate::DashboardTable::distance`] / [`crate::DashboardTable::height`]）の既定・範囲と刻み（m）。
/// 距離はドッキングしたパネルの中心まで。高さは目の高さの 0.05m 下（ダッシュボードの `HEIGHT_ORIGIN`）を0とする相対（上が +）。
pub const DASHBOARD_DISTANCE: f32 = 1.3;
pub const DASHBOARD_DISTANCE_MIN: f32 = 0.6;
pub const DASHBOARD_DISTANCE_MAX: f32 = 2.0;
pub const DASHBOARD_HEIGHT_MIN: f32 = -0.5;
pub const DASHBOARD_HEIGHT_MAX: f32 = 0.5;
const DASHBOARD_STEP: f32 = 0.05;
pub const DASHBOARD_DISTANCE_RANGE: Range = Range::new(
    DASHBOARD_DISTANCE_MIN,
    DASHBOARD_DISTANCE_MAX,
    DASHBOARD_STEP,
);
pub const DASHBOARD_HEIGHT_RANGE: Range =
    Range::new(DASHBOARD_HEIGHT_MIN, DASHBOARD_HEIGHT_MAX, DASHBOARD_STEP);

/// 自分で作ったパーソナルカラーを保持する数（[`crate::DesignTable::color_history`]）。
pub const COLOR_HISTORY: usize = 8;

/// wrist の大きさの倍率（[`crate::WristTable::scale`]）の範囲。掴んで変えた大きさなので刻みには丸めない。
pub const WRIST_SCALE_MIN: f32 = 0.5;
pub const WRIST_SCALE_MAX: f32 = 3.0;

/// 設定画面のポインターの動きの調整方式。シンプルは1本のスライダー（手ブレ抑えの強さと緩和角度を連動して変更する）、
/// 詳細はそれぞれのスライダー。解釈は設定画面が行う。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerTuning {
    #[default]
    Simple,
    Detailed,
}

/// 画面の言語。対応する言語は `locales/languages.json` にあり、`i18n::Lang` と同じ型である。
pub use languages::Language;

/// パーソナルカラー: ボタンなどの塗りに使用するユーザー定義の色（OKLCH）。`design::Accent` に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PersonalColor {
    /// 明るさ（0〜1）。
    pub lightness: f32,
    /// 鮮やかさ（0〜0.4。画面に表示可能な範囲を超える分は、描画時にクリッピングする）。
    pub chroma: f32,
    /// 色相（度。0〜360）。
    pub hue: f32,
}

impl PersonalColor {
    /// 範囲に収める（色相は0〜360にラップする。非数値は0）。
    pub fn clamped(self) -> Self {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        Self {
            lightness: finite(self.lightness).clamp(0.0, 1.0),
            chroma: finite(self.chroma).clamp(0.0, 0.4),
            hue: finite(self.hue).rem_euclid(360.0),
        }
    }
}

/// `wrist` をグラブして再配置した姿勢（[`crate::WristTable::offset`]）。アタッチ先のコントローラーの tip から見た、左手首での値
/// （右手首には wrist が鏡写しにして付ける）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WristOffset {
    /// 位置（m。`[x, y, z]`）。
    pub position: [f32; 3],
    /// 向き（四元数。`[x, y, z, w]`）。
    pub orientation: [f32; 4],
}

impl WristOffset {
    /// 再配置していないことを表す値（既定に戻したときに書く。[`Self::pose`] は `None` を返す）。
    pub const UNSET: Self = Self {
        position: [0.0; 3],
        orientation: [0.0; 4],
    };

    /// 姿勢にする。[`Self::UNSET`] と、壊れている値（数でない値・長さ0の向き）は `None`。向きは長さ1に直す。
    pub fn pose(self) -> Option<vr::Pose> {
        let position = vr::Vec3::from_array(self.position);
        let orientation = vr::Quat::from_array(self.orientation);
        let ok = position.is_finite() && orientation.is_finite() && orientation.length() > 1e-6;
        ok.then(|| vr::Pose::new(position, orientation.normalize()))
    }
}

impl From<vr::Pose> for WristOffset {
    fn from(p: vr::Pose) -> Self {
        Self {
            position: p.position.to_array(),
            orientation: p.orientation.to_array(),
        }
    }
}

/// `wrist`（手首の時計）の文字盤の種類と、種類ごとのデザインの定義表。ここに1行追加すると、選択画面の一覧にも表示される
/// （描画は `wrist` クレート。追加方法は `crates/screens/wrist/AGENT.md`）。名前は設定ファイルの値と文言のキーに使用する。
macro_rules! wrist_designs {
    ($($face:ident = $face_key:literal { $($design:ident = $key:literal),+ $(,)? })+) => {
        /// wrist の文字盤の種類。
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum WristFace { $($face),+ }

        /// `wrist` の文字盤のデザイン（`wrist_design`）。どれも1つの種類（[`WristDesign::face`]）に属する。
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum WristDesign { $($($design),+),+ }

        impl WristFace {
            pub const ALL: &[WristFace] = &[$(Self::$face),+];

            /// 文言のキーに使う名前（`watch.face.<名前>`）。
            pub const fn key(self) -> &'static str {
                match self { $(Self::$face => $face_key),+ }
            }

            /// この種類のデザイン（先頭がこの種類の既定）。
            pub const fn designs(self) -> &'static [WristDesign] {
                match self { $(Self::$face => &[$(WristDesign::$design),+]),+ }
            }
        }

        impl WristDesign {
            /// 文言のキーに使う名前（`watch.design.<名前>`）。
            pub const fn key(self) -> &'static str {
                match self { $($(Self::$design => $key),+),+ }
            }

            /// 設定ファイルの値。プラグインの文字盤と同じ形にし、どの文字盤とも重ならないようにする（`net.chanfoo.nyaw` の下は
            /// nyaw が予約した ID で、ユーザーのプラグインには使えない）。
            pub const fn id(self) -> &'static str {
                match self { $($(Self::$design => concat!("net.chanfoo.nyaw.watch/", $key)),+),+ }
            }

            pub const fn face(self) -> WristFace {
                match self { $($(Self::$design => WristFace::$face),+),+ }
            }
        }
    };
}

wrist_designs! {
    Analog = "analog" { Numbers = "numbers" }
    Digital = "digital" { Ring = "ring" }
}

/// 文字盤を足す同梱プラグインの ID。
pub const WATCH_FACES: &str = "net.chanfoo.nyaw.extras.watch";
/// 選んでいないときの文字盤（[`WATCH_FACES`] のクロノメーター）。
const DEFAULT_FACE: &str = "net.chanfoo.nyaw.extras.watch/chronometer";

impl Default for WristDesign {
    /// 先頭の種類の先頭のデザイン。選んだプラグインの文字盤を描けないときに、代わりに出す。
    fn default() -> Self {
        WristFace::ALL[0].designs()[0]
    }
}

/// wrist の文字盤に選んだもの（`wrist.design`）: 組み込みのデザインか、プラグインの文字盤（`<プラグインの ID>/<文字盤の ID>`）。
/// 設定ファイルには、どちらも `<ID>/<名前>` の形で書く（組み込みのデザインは [`WristDesign::id`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WristChoice {
    Builtin(WristDesign),
    /// プラグインの文字盤。プラグインを無効にしたり消したりしても、選んだまま残す（wrist は既定のデザインで代わりに描く）。
    Plugin(&'static str),
}

impl Default for WristChoice {
    fn default() -> Self {
        Self::Plugin(DEFAULT_FACE)
    }
}

impl From<WristDesign> for WristChoice {
    fn from(d: WristDesign) -> Self {
        Self::Builtin(d)
    }
}

impl PartialEq<WristDesign> for WristChoice {
    fn eq(&self, d: &WristDesign) -> bool {
        *self == Self::Builtin(*d)
    }
}

impl WristChoice {
    /// プラグインの文字盤 `name`（`<プラグインの ID>/<文字盤の ID>`）。名前の形でなければ `None`。
    pub fn plugin(name: &str) -> Option<Self> {
        plugin_item(name).map(Self::Plugin)
    }

    /// 同梱プラグイン [`WATCH_FACES`] の文字盤 `id`。
    pub fn bundled(id: &str) -> Self {
        Self::plugin(&format!("{WATCH_FACES}/{id}")).unwrap_or_default()
    }

    /// 設定ファイルの値。
    pub fn key(self) -> &'static str {
        match self {
            Self::Builtin(d) => d.id(),
            Self::Plugin(name) => name,
        }
    }

    /// 組み込みのデザイン（プラグインの文字盤なら `None`）。
    pub fn builtin(self) -> Option<WristDesign> {
        match self {
            Self::Builtin(d) => Some(d),
            Self::Plugin(_) => None,
        }
    }
}

/// プラグインが出すもの（文字盤やテーマ）の名前の長さの上限（プラグインの ID の128文字と、中の ID の64文字）。
const MAX_ITEM_NAME: usize = 128 + 1 + 64;

/// プラグインが出すもの（文字盤やテーマ）の名前 `<プラグインの ID>/<中の ID>` を `'static` にする。名前の形でなければ `None`。
fn plugin_item(name: &str) -> Option<&'static str> {
    let (id, item) = name.split_once('/')?;
    let part = |s: &str| {
        !s.is_empty()
            && (s.bytes())
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b))
    };
    (name.len() <= MAX_ITEM_NAME && part(id) && part(item) && !item.contains('.'))
        .then(|| intern(name))
        .flatten()
}

/// 選んだテーマ（`design.theme`）: 組み込みの3つか、プラグインのテーマ（`<プラグインの ID>/<テーマの ID>`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    /// 背景が真っ黒の、暗いテーマ。
    Midnight,
    /// プラグインのテーマ。プラグインがエラーで止まったりリロードしたりしている間は、選んだまま残す（組み込みのテーマで
    /// 代わりに描画する）。ユーザーがプラグインを無効にしたり消したりしたら、組み込みのテーマに戻す（`plugins`）。
    Plugin(&'static str),
}

impl ThemeChoice {
    /// プラグインのテーマ `name`（`<プラグインの ID>/<テーマの ID>`）。名前の形でなければ `None`。
    pub fn plugin(name: &str) -> Option<Self> {
        plugin_item(name).map(Self::Plugin)
    }

    /// 設定ファイルの値。組み込みのテーマも、プラグインのテーマと同じ形で書く。
    pub fn key(self) -> &'static str {
        match self {
            Self::Dark => "net.chanfoo.nyaw.theme/dark",
            Self::Light => "net.chanfoo.nyaw.theme/light",
            Self::Midnight => "net.chanfoo.nyaw.theme/midnight",
            Self::Plugin(name) => name,
        }
    }
}

impl Serialize for ThemeChoice {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for ThemeChoice {
    /// 読めない名前は、既定のテーマにする。エラーにすると、同じ `[design]` の表にある文字の大きさや太字まで既定に戻ってしまう。
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        let builtin = [Self::Dark, Self::Light, Self::Midnight];
        let found = builtin.into_iter().find(|t| t.key() == name);
        Ok(found.or_else(|| Self::plugin(&name)).unwrap_or_else(|| {
            logger::warn!("unknown theme in settings, using the default", theme = name);
            Self::default()
        }))
    }
}

/// 画面の本文のフォント（`design.plugin_font`）: 組み込み（`standard`）か、プラグインのフォント（`<プラグインの ID>/<フォントの ID>`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    #[default]
    Standard,
    /// プラグインのフォント。プラグインが無い間も選んだまま残す（組み込みのフォントで代わりに描画する）。
    Plugin(&'static str),
}

impl FontChoice {
    /// プラグインのフォント `name`（`<プラグインの ID>/<フォントの ID>`）。名前の形でなければ `None`。
    pub fn plugin(name: &str) -> Option<Self> {
        plugin_item(name).map(Self::Plugin)
    }

    /// 設定ファイルの値。
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Plugin(name) => name,
        }
    }
}

impl Serialize for FontChoice {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for FontChoice {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        if name == "standard" {
            return Ok(Self::Standard);
        }
        Self::plugin(&name).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "`{name}` is neither `standard` nor `<plugin id>/<id>`"
            ))
        })
    }
}

/// キーを押した音の種類（`keyboard.key_sound_kind`）: 標準の音か、プラグインの音（`<プラグインの ID>/<音の ID>`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum KeySoundChoice {
    #[default]
    Standard,
    /// プラグインの音。プラグインが無い間も選んだまま残す（標準の音で代わりに鳴らす）。
    Plugin(&'static str),
}

impl KeySoundChoice {
    /// プラグインの音 `name`（`<プラグインの ID>/<音の ID>`）。名前の形でなければ `None`。
    pub fn plugin(name: &str) -> Option<Self> {
        plugin_item(name).map(Self::Plugin)
    }

    /// 設定ファイルの値。標準の音も、プラグインの音と同じ形で書く。
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "net.chanfoo.nyaw.key-sound/standard",
            Self::Plugin(name) => name,
        }
    }
}

impl Serialize for KeySoundChoice {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for KeySoundChoice {
    /// 読めない名前は、標準の音にする。エラーにすると、同じ `[keyboard]` の表にある種類や大きさまで既定に戻ってしまう。
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        if name == Self::Standard.key() {
            return Ok(Self::Standard);
        }
        Ok(Self::plugin(&name).unwrap_or_else(|| {
            logger::warn!(
                "unknown key sound in settings, using the default",
                sound = name
            );
            Self::default()
        }))
    }
}

/// 名前を `'static` にする（[`WristChoice`]、[`ThemeChoice`]、[`FontChoice`]、[`KeySoundChoice`] を `Copy` のまま設定に置くため）。同じ名前は1回だけ
/// 確保する。確保した名前が [`MAX_INTERNED`] に達したら、新しい名前は確保せずに `None` を返す（選ぶ画面には出さない）。
// ponytail: 確保した名前は終了まで解放しない。上限までの量（1つ193バイトまで）に抑える。
fn intern(name: &str) -> Option<&'static str> {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&found) = names.iter().find(|&&n| n == name) {
        return Some(found);
    }
    if names.len() >= MAX_INTERNED {
        return None;
    }
    let leaked: &'static str = Box::leak(name.into());
    names.push(leaked);
    Some(leaked)
}

/// [`intern`] で確保する名前の数の上限（プラグインを何度もリロードして、違う名前の文字盤やテーマが出続けても増え続けない）。
const MAX_INTERNED: usize = 4096;

impl Serialize for WristChoice {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for WristChoice {
    /// 読めない名前は、既定の文字盤にする。エラーにすると、同じ `[wrist]` の表にある位置と大きさまで既定に戻ってしまう。
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        let mut builtin = WristFace::ALL.iter().flat_map(|f| f.designs());
        if let Some(&design) = builtin.find(|d| d.id() == name) {
            return Ok(Self::Builtin(design));
        }
        Ok(Self::plugin(&name).unwrap_or_else(|| {
            logger::warn!(
                "unknown watch face in settings, using the default",
                face = name
            );
            Self::default()
        }))
    }
}

/// コントローラーを振動させる場面（`off` / `minimal` / `on`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Haptics {
    Off,
    /// ホバー、クリック、つかむ・離すだけ。スライダーの刻みやパネルの着脱では振動させない。
    Minimal,
    #[default]
    On,
}

/// ダッシュボードのスタイル（`immersive` / `compact`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DashboardStyle {
    /// ショートカットの二回押しで、正面にダッシュボードのバーを出す。
    #[default]
    Immersive,
    /// ショートカットの二回押しで、手首の文字盤の周りにボタンを出す（コンポーズモード）。画面は、はめずに独立して開く。
    Compact,
}

impl DashboardStyle {
    /// 選ぶ画面に並べる順。
    pub const ALL: [Self; 2] = [Self::Immersive, Self::Compact];
}

/// 通知を視界の端に表示する位置（HUD。`top_left` / `top` / `top_right` / `left` / `right` / `bottom_left` / `bottom` /
/// `bottom_right`）。視界の上下左右の端と四隅の8か所。配置は通知画面が行う。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    #[default]
    Bottom,
    BottomRight,
}

impl NotificationAnchor {
    /// 選択画面に並べる順（左上から右下へ、中央を除いた3×3のグリッド）。
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    /// 視界の中での向き（左 -1・中0・右1、下 -1・中0・上1）。
    pub fn side(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (-1.0, 1.0),
            Self::Top => (0.0, 1.0),
            Self::TopRight => (1.0, 1.0),
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
            Self::BottomLeft => (-1.0, -1.0),
            Self::Bottom => (0.0, -1.0),
            Self::BottomRight => (1.0, -1.0),
        }
    }
}

/// アップデートのチャンネル（安定版 `stable` / ナイトリー `nightly`）。安定版は正式リリースのみ、ナイトリーはプレリリース
/// （alpha・beta など。GitHub でプレリリースとしてマークされたもの）も通知する。解釈は `updater` が行う。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Nightly,
}
