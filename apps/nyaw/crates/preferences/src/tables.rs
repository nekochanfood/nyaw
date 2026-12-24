//! 設定の定義表。1 つの設定を 1 か所に書くと、現在の値（[`Preferences`]）、変更（[`Preference`]）、設定ファイルのテーブル
//! （[`Tables`]）、読み込み、反映がそろう。

use kernel::Pose;
use kernel::config;
use kernel::subsystems::keyboard::KeyboardType;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::*;

/// 設定ファイルに書き込む 1 件（テーブル、キー、値）。
pub(crate) type Write = (&'static str, &'static str, toml::Value);

/// 掴んで変えた大きさのため、刻みには丸めない。数でない値は等倍。
fn wrist_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(WRIST_SCALE_MIN, WRIST_SCALE_MAX)
    } else {
        1.0
    }
}

/// 定義表の書き方:
///
/// - `tables` には、テーブルごとに、`キー => Preferences のフィールド, Preference の列挙子(型) = 既定値;` を並べる。数の設定は、続けて
///   `in 範囲`（収めて刻みに丸める）か `with 関数` を書く。読み込みと変更の両方に効く。
/// - `+ { … }` は、読み込みと書き込みの形が値と違うキー。テーブルのフィールドだけを作る。
/// - `special` は、それらのキーから作る値。`changes` は、それらのキーへ書き込む変更。
macro_rules! preferences {
    (
        tables {
            $(
                $(#[$table_doc:meta])*
                $table:ident: $Table:ident {
                    $(
                        $(#[$doc:meta])*
                        $key:ident => $field:ident, $Variant:ident($ty:ty) = $default:expr
                            $(, in $range:expr)? $(, with $fit:path)?;
                    )*
                }
                $(+ { $( $(#[$raw_doc:meta])* $raw:ident: $Raw:ty; )* })?
            )*
        }
        special { $( $(#[$special_doc:meta])* $special:ident: $Special:ty = $read:expr; )* }
        changes { $( $(#[$change_doc:meta])* $Change:ident($Value:ty) => $apply:expr; )* }
    ) => {
        $(
            $(#[$table_doc])*
            #[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $Table {
                $( $(#[$doc])* pub $key: Option<$ty>, )*
                $( $( $(#[$raw_doc])* pub $raw: $Raw, )* )?
            }
        )*

        /// `config.toml` のうち、このクレートが読むテーブル。フィールドの名前がテーブルの名前で、その値を受け取って動作を変える
        /// クレートの名前にする（テスト `every_table_is_a_crate_table`）。
        #[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Tables {
            $( pub $table: $Table, )*
        }

        impl Tables {
            /// カーネルが解釈しないテーブル（[`kernel::config::Config::app`]）から読み取る。読み取れないテーブルは、警告を記録して
            /// そのテーブルだけを既定値にする。
            pub fn read(app: &toml::Table) -> Self {
                Self { $( $table: table(app, stringify!($table)), )* }
            }
        }

        /// 設定の現在の値（範囲に収め、刻みに丸めたもの）。
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Preferences {
            $( $( $(#[$doc])* pub $field: $ty, )* )*
            $( $(#[$special_doc])* pub $special: $Special, )*
        }

        /// 設定の変更（[`set`]）。範囲に収め、刻みに丸めて、設定ファイルへ書き戻す。
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub enum Preference {
            $( $( $(#[$doc])* $Variant($ty), )* )*
            $( $(#[$change_doc])* $Change($Value), )*
        }

        impl Preferences {
            pub(crate) fn from_tables(tables: &Tables) -> Self {
                Self {
                    $( $( $field: {
                        let v: $ty = tables.$table.$key.unwrap_or($default);
                        $( let v = $range.snap(v, $default); )?
                        $( let v = $fit(v); )?
                        v
                    }, )* )*
                    $( $special: {
                        let read: fn(&Tables) -> $Special = $read;
                        read(tables)
                    }, )*
                }
            }

            /// 変更を反映し、設定ファイルに書き込む内容を返す。
            pub(crate) fn apply(&mut self, change: Preference) -> Vec<Write> {
                match change {
                    $( $( Preference::$Variant(v) => {
                        $( let v = $range.snap(v, $default); )?
                        $( let v = $fit(v); )?
                        self.$field = v;
                        vec![(stringify!($table), stringify!($key), config::value(v))]
                    } )* )*
                    $( Preference::$Change(v) => {
                        let apply: fn(&mut Self, $Value) -> Vec<Write> = $apply;
                        apply(self, v)
                    } )*
                }
            }
        }
    };
}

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

preferences! {
    tables {
        /// `[keyboard]`: 仮想キーボード。
        keyboard: KeyboardTable {
            /// 仮想キーボードの種類（`full` / `tenkeyless` / `compact`）。省略で `tenkeyless`。
            kind => keyboard, Keyboard(KeyboardType) = KeyboardType::default();
            /// 仮想キーボードの大きさの倍率。省略で等倍。
            scale => keyboard_scale, KeyboardScale(f32) = 1.0, in KEYBOARD_SCALE_RANGE;
            /// 仮想キーボードのキーの間隔の倍率（0 でキーが接する）。省略で等倍。
            key_gap => key_gap, KeyGap(f32) = 1.0, in KEY_GAP_RANGE;
            /// 6 角形の Enter（ISO / JIS）の右側を伸ばす量（1u）。右端に並ぶキーも同じだけ伸びる。長方形の Enter の配列では
            /// 効かない。省略で 0（標準の幅）。
            enter_stretch => enter_stretch, EnterStretch(f32) = 0.0, in ENTER_STRETCH_RANGE;
            /// 仮想キーボードのキーを押した音を鳴らすか。省略で `true`。
            key_sound => key_sound, KeySound(bool) = true;
            /// キーを押した音の音量（0〜1）。省略で 1。
            key_sound_volume => key_sound_volume, KeySoundVolume(f32) = 1.0, in VOLUME_RANGE;
            /// OS キーボードでも、OS の設定に合わせずに nyaw のキーボード（`list` の `selected`）を使うか。地球儀のキーでの選択は
            /// ここへ書き戻される。省略で `false`。
            os_own_keyboards => os_own_keyboards, OsOwnKeyboards(bool) = false;
        } + {
            /// nyaw のキーボードの一覧（[`LanguageKeyboard`] の配列）。省略で、初めて使うときに OS の配列と画面の言語から作る。
            /// 読み取れない項目があってもほかの項目を使えるよう、項目ごとに読み取る（[`Keyboards`]）。
            list: Vec<toml::Value>;
            /// 選んでいるキーボードの、`list` の中の位置。省略で先頭。
            selected: usize;
        }

        /// `[ui]`: ツールチップと操作音。
        ui: UiTable {
            /// 指している要素の説明（ツールチップ）を表示するか。省略で `true`。
            tooltips => tooltips, Tooltips(bool) = true;
            /// タップ時の効果音を再生するか。省略で `true`。
            tap_sound => tap_sound, TapSound(bool) = true;
            /// ホバー時の効果音を再生するか。省略で `true`。
            hover_sound => hover_sound, HoverSound(bool) = true;
        }

        /// `[design]`: テーマ、パーソナルカラー、文字。
        design: DesignTable {
            /// 文字の大きさの倍率。省略で等倍。
            text_scale => text_scale, TextScale(f32) = 1.0, in TEXT_SCALE_RANGE;
            /// すべての文字を太字にするか。省略で `false`。
            bold_text => bold_text, BoldText(bool) = false;
            /// 画面の動き（遷移・フェード・波紋・パネルの出入り）を止め、終わりの状態へ即座に切り替えるか。省略で `false`。
            reduce_motion => reduce_motion, ReduceMotion(bool) = false;
            /// 画面の本文の書体（`standard` か、プラグインの書体の `<プラグインの ID>/<書体の ID>`）。省略で `standard`。
            plugin_font => plugin_font, PluginFont(FontChoice) = FontChoice::Standard;
        } + {
            /// テーマ（[`ThemeChoice::key`]。`dark`、`light`、`midnight` か、プラグインのテーマの
            /// `<プラグインの ID>/<テーマの ID>`）。省略で `dark`。
            theme: ThemeChoice;
            /// 以前の版がプラグインのテーマを書いていたキー。読むだけに使う（[`DesignTable::theme`]）。テーマを選び直すと
            /// `standard` を書き、次の起動から `theme` を使わせる。
            plugin_theme: FontChoice;
            /// パーソナルカラー（`lightness` / `chroma` / `hue` の表）。省略で既定の色。
            personal_color: Option<PersonalColor>;
            /// 自分で作ったパーソナルカラーの履歴（色の表の配列。新しい順で [`COLOR_HISTORY`] 個まで）。省略で空。
            color_history: Vec<PersonalColor>;
        }

        /// `[i18n]`: 画面の言語。
        i18n: I18nTable {
            /// 画面の言語（`en` / `ja`）。省略で OS の表示言語（対応していなければ `en`。[`sync`]）。
            language => language, Language(Language) = Language::default();
        }

        /// `[wrist]`: 腕時計パネル。
        wrist: WristTable {
            /// 文字盤のデザイン（[`WristChoice::key`]。組み込みの `chronometer` など、またはプラグインの文字盤の
            /// `<プラグインの ID>/<文字盤の ID>`）。省略で `chronometer`。
            design => wrist_design, WristDesign(WristChoice) = WristChoice::default();
            /// 時計の時の数字を 12 時間で出すか。省略で `false`（24 時間）。
            hour12 => wrist_hour12, WristHour12(bool) = false;
            /// wrist の大きさの倍率（[`WRIST_SCALE_MIN`]〜[`WRIST_SCALE_MAX`]）。省略で等倍。掴んで大きさを変えると書き戻される。
            scale => wrist_scale, WristScale(f32) = 1.0, with wrist_scale;
        } + {
            /// 掴んで置き直した姿勢（`position` / `orientation` の表。[`WristOffset`]）。省略で手首の既定の位置。
            offset: Option<WristOffset>;
        }

        /// `[toast]`: 通知のトースト表示。
        toast: ToastTable {
            /// 通知を視界の端に出す位置。省略で `bottom`。
            anchor => notification_anchor, NotificationAnchor(NotificationAnchor) = NotificationAnchor::default();
        }

        /// `[dashboard]`: ダッシュボードのスタイルと置き場所。
        dashboard: DashboardTable {
            /// ダッシュボードのスタイル（`immersive` / `compact`）。省略で `immersive`。
            style => dashboard_style, DashboardStyle(DashboardStyle) = DashboardStyle::default();
            /// ダッシュボードの距離（m。はめた画面の中心まで）。省略で [`DASHBOARD_DISTANCE`]。
            distance => dashboard_distance, DashboardDistance(f32) = DASHBOARD_DISTANCE, in DASHBOARD_DISTANCE_RANGE;
            /// ダッシュボードの高さ（m。目の高さの 0.05m 下を 0 とし、上を正とする）。省略で 0。
            height => dashboard_height, DashboardHeight(f32) = 0.0, in DASHBOARD_HEIGHT_RANGE;
        }

        /// `[settings]`: 設定画面の表示。
        settings: SettingsTable {
            /// ポインタの動きの調整のしかた（`simple` / `detailed`）。省略で `simple`。
            pointer_tuning => pointer_tuning, PointerTuning(PointerTuning) = PointerTuning::default();
        }

        /// `[setup]`: セットアップウィザード。
        setup: SetupTable {
            /// セットアップウィザードを終えたか。省略で `false`（初回起動でウィザードを出す）。
            done => setup_done, SetupDone(bool) = false;
        }

        /// `[updater]`: アップデートの確認。
        updater: UpdaterTable {
            /// アップデートのチャンネル（`stable` / `nightly`）。省略で `stable`。
            channel => update_channel, UpdateChannel(UpdateChannel) = UpdateChannel::default();
        }
    }
    special {
        /// テーマ。
        theme: ThemeChoice = |t| t.design.chosen_theme();
        /// パーソナルカラー。選んでいなければ `None`（既定の色味）。
        personal_color: Option<PersonalColor> = |t| t.design.personal_color.map(PersonalColor::clamped);
        /// 自分で作ったパーソナルカラーの履歴（新しい順。空きは `None`）。
        color_history: [Option<PersonalColor>; COLOR_HISTORY] = |t| std::array::from_fn(|i| {
            let color = t.design.color_history.get(i);
            color.copied().map(PersonalColor::clamped)
        });
        /// wrist を掴んで置き直した姿勢（左手首での値）。置き直していない・設定ファイルの値が壊れていれば `None`。
        wrist_offset: Option<Pose> = |t| t.wrist.offset.and_then(WristOffset::pose);
    }
    changes {
        /// テーマ（`design.theme`）。
        Theme(ThemeChoice) => |p, t| {
            p.theme = t;
            // 以前の版が書いた `plugin_theme` が残っていると、次の起動でそちらが優先されるので、打ち消す。
            vec![
                ("design", "theme", config::value(t)),
                ("design", "plugin_theme", config::value(FontChoice::Standard)),
            ]
        };
        /// パーソナルカラー（`design.personal_color`）。範囲の外の値は範囲に収める。
        PersonalColor(PersonalColor) => |p, c| {
            let c = c.clamped();
            p.personal_color = Some(c);
            vec![("design", "personal_color", config::value(c))]
        };
        /// 自作の色をパーソナルカラーに設定し、履歴（`design.color_history`）の先頭に記録する。同じ色は 1 つだけ残し、古いものから削除する。
        CustomColor(PersonalColor) => |p, c| {
            // 選択の反映は `PersonalColor` と同じ（先に書き戻す）。続けて履歴を書き戻す。
            let mut writes = p.apply(Preference::PersonalColor(c));
            let c = c.clamped();
            let mut history: Vec<_> = p.color_history.into_iter().flatten().collect();
            history.retain(|&h| h != c);
            history.insert(0, c);
            history.truncate(COLOR_HISTORY);
            p.color_history = std::array::from_fn(|i| history.get(i).copied());
            writes.push(("design", "color_history", config::value(history)));
            writes
        };
        /// wrist を掴んで再配置した姿勢（`wrist.offset`。左手首での値）。取り付けは wrist が行う。
        WristOffset(Pose) => |p, pose| {
            let o = WristOffset::from(pose);
            p.wrist_offset = o.pose();
            vec![("wrist", "offset", config::value(o))]
        };
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self::from_tables(&Tables::default())
    }
}

impl Preferences {
    /// カーネルが解釈しないテーブル（`kernel::Kernel::app_config`）から読み込む。
    pub fn load(app: &toml::Table) -> Self {
        Self::from_tables(&Tables::read(app))
    }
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
