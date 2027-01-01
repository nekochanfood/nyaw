# crates/preferences

設定項目を追加・変更するときは [adding-nyaw-setting スキル](../../../../.agents/skills/adding-nyaw-setting/SKILL.md) を読む。

層: 4（アプリの定義）

## 責務

nyaw の設定のうち、`MIT OR Apache-2.0` のクレートが解釈しないもの（画面の見た目と動作の設定）を定義し、読み込み、保存、画面への配信を担う。カーネルが解釈する設定は [`kernel`](../../../../packages/libpanther/kernel/AGENTS.md) の `Setting` と `Settings` が扱う。設定ファイルと、テーブルの決まりは両者で共通である。

nyaw 固有の設定であるため、ライセンスは MPL-2.0 とする。

## 読み込みと反映

現在の値と反映待ちの変更は、GPUI のグローバル（`State`）が保持する。画面は `get` で値を読み、`set` で変更をキューイングする。フレームループは毎フレーム、`ui` の `Shell::sync_settings` から `sync` を呼び、次の順に処理する。

1. 初回に限り、`Kernel::app_config()` のテーブルから値を読み込む。
2. キューの変更を順に反映し、値を範囲に収めて刻みに丸める。
3. <!-- coderabbit-ai-generated:v1 --> <!-- coderabbit-ai-generated-section:v1:cd449015572d7b592e5e9b378d94a9a0a702102605a73f4d18ba036163e77982 --> 変更したキーを `Kernel::config_store()` の共有ワーカーへ渡す。保存は非同期で行い、終了時に未処理の書き込みを待つ。 <!-- /coderabbit-ai-generated:v1 -->

`sync` が `true` を返したとき（初回の読み込み、または値の変化）、`ui::sync_settings` はテーマと言語の GPUI グローバルを更新する。

キーボードの一覧（`Keyboards`）は長さが決まらず、`Preferences` と `Preference` を `Copy` のまま保てないため、`State` が別に持つ。画面は `keyboards` で読み、`edit_keyboards` で変える。変更はすぐに反映し、保存と再描画は次の `sync` が行う。

型が合わないテーブルは、警告を記録したうえで、そのテーブルだけを既定値にする。ほかのテーブルとカーネルの設定は、ファイルの値のまま読み込む。

`i18n.language` が未設定で、設定ファイルを使う起動の場合は、OS の表示言語（`os::ui_locale`）を採用し、未対応の言語では翻訳の元の言語（`"en"`）とする。中国語は `zh-CN`・`zh-SG`・`zh-Hans` を `zh-Hans` に、`zh-TW`・`zh-HK`・`zh-MO`・`zh-Hant` を `zh-Hant` に対応させ、地域も文字体系もない `zh` だけは英語にする。この値は、利用者が言語を選ぶまで書き戻さない。

起動時の判断（初回セットアップの表示、wrist の取り付け位置、`--update` の配信チャンネル）はフレームループより前に行うため、`src/main.rs` が `Preferences::load` で直接読み込む。

## 設定項目一覧

| テーブル | キー | 型 / 設定列挙型 | 既定値 | 内容 |
|---|---|---|---|---|
| `[keyboard]` | `kind` | `"full" \| "tenkeyless" \| "compact"`<br>`Preference::Keyboard` | `"tenkeyless"` | 仮想キーボードの種類。 |
| `[keyboard]` | `scale` | 浮動小数点数 (`0.5`〜`2.0`)<br>`Preference::KeyboardScale` | `1.0` | 仮想キーボードの表示倍率（0.1 刻み）。 |
| `[keyboard]` | `key_gap` | 浮動小数点数 (`0.0`〜`2.0`)<br>`Preference::KeyGap` | `1.0` | キー間の間隔倍率（0.1 刻み）。 |
| `[keyboard]` | `enter_stretch` | 浮動小数点数 (`0.0`〜`1.0`)<br>`Preference::EnterStretch` | `0.0` | 6 角形の Enter（ISO / JIS）の右側を伸ばす量（1u。0.25 刻み）。右端に並ぶキー（Backspace・右 Shift・右 Ctrl）も同じだけ伸び、その右のキーはずれる。長方形の Enter（ANSI）では効かない。 |
| `[keyboard]` | `key_sound` | 真偽値<br>`Preference::KeySound` | `true` | キー押下時の打鍵音の有効化。 |
| `[keyboard]` | `key_sound_kind` | 文字列（`KeySoundChoice`）<br>`Preference::KeySoundKind` | `"net.chanfoo.nyaw.key-sound/standard"` | 打鍵音の種類。プラグインの音は `<プラグインの ID>/<音の ID>` で書く。この形でない値は標準の音として読む（同じテーブルのほかの値は残す）。 |
| `[keyboard]` | `key_sound_volume` | 浮動小数点数 (`0.0`〜`1.0`)<br>`Preference::KeySoundVolume` | `1.0` | 打鍵音の音量（0.1 刻み）。 |
| `[keyboard]` | `os_own_keyboards` | 真偽値<br>`Preference::OsOwnKeyboards` | `false` | OS キーボードでも、OS の設定に合わせずに nyaw のキーボード（`list` の `selected`）を使う。地球儀のキーの一覧で選ぶと変わる。 |
| `[keyboard]` | `list` | `{ language, form, … }` の配列<br>`edit_keyboards` | 未設定 (空) | nyaw の入力欄に出すキーボードの一覧。1 項目は言語（`ja`、`zh-Hans`）と種類（`form`）の組で、文字を変換するなら変換エンジンの ID（`engine`。OS ごとに異なる）も持つ。`form = "xkb"` は配列（`layout` / `variant`）を持つ。未設定なら、初めて使うときに OS の配列と画面の言語から作る。読み取れない項目（新しい版の種類など）は使わず、書き戻すときに残す。 |
| `[keyboard]` | `selected` | 整数<br>`edit_keyboards` | `0` | 選んでいるキーボードの、`list` の中の位置。 |
| `[ui]` | `tooltips` | 真偽値<br>`Preference::Tooltips` | `true` | UI 要素に対するツールチップ表示の有効化。 |
| `[ui]` | `tap_sound` | 真偽値<br>`Preference::TapSound` | `true` | ボタン押下時の効果音の有効化。 |
| `[ui]` | `hover_sound` | 真偽値<br>`Preference::HoverSound` | `true` | ボタンにホバーした際の効果音の有効化。 |
| `[ui]` | `haptics` | `"off" \| "minimal" \| "on"`<br>`Preference::Haptics` | `"on"` | コントローラを振動させる場面。`minimal` はホバー、クリック、つかむ・離すだけで、スライダーの刻みとパネルの着脱では振動させない。効果音の設定には左右されない。 |
| `[ui]` | `haptics_strength` | 浮動小数点数 (`0.0`〜`1.0`)<br>`Preference::HapticsStrength` | `0.5` | 振動の強さ（0.1 刻み）。 |
| `[design]` | `theme` | 文字列（`ThemeChoice`）<br>`Preference::Theme` | `"net.chanfoo.nyaw.theme/dark"` | 色のテーマ。どのテーマとも重ならないよう、必ず `<プラグインの ID>/<テーマの ID>` の形で書く。本体のテーマは `net.chanfoo.nyaw.theme/dark`、`/light`、`/midnight`。この形でない値は既定のテーマとして読む（同じテーブルのほかの値は残す）。 |
| `[design]` | `personal_color` | `{ lightness, chroma, hue }`<br>`Preference::PersonalColor` | 未設定 (`None`) | ボタンや強調表示に使用するアクセントカラー。未設定時はテーマの既定色を用いる。 |
| `[design]` | `color_history` | 色の配列（最大 8 件）<br>`Preference::CustomColor` | 空 | ユーザーが作成したカスタムカラーの履歴。新規作成時に先頭へ追加され、重複は除外される。 |
| `[design]` | `text_scale` | 浮動小数点数 (`0.8`〜`1.5`)<br>`Preference::TextScale` | `1.0` | 文字の大きさの倍率（[アクセシビリティ設定](../../../../packages/libpanther/kernel/AGENTS.md#アクセシビリティ設定)）。 |
| `[design]` | `bold_text` | 真偽値<br>`Preference::BoldText` | `false` | すべての文字を太字にするかどうか（[アクセシビリティ設定](../../../../packages/libpanther/kernel/AGENTS.md#アクセシビリティ設定)）。 |
| `[design]` | `reduce_motion` | 真偽値<br>`Preference::ReduceMotion` | `false` | 画面の動き（遷移・フェード・波紋・パネルの出入り・暗転の幕・マグネット）を止め、終わりの状態へ即座に切り替えるかどうか。`ui::sync_settings` を通じて `design::set_reduce_motion` とパネルの `PanelCommand::Animated` に反映される。 |
| `[i18n]` | `language` | 言語のコード（`locales/languages.json`）<br>`Preference::Language` | 自動検出 | 表示言語。未設定時は `os::ui_locale` から取得し、未対応言語の場合は翻訳の元の言語とする。 |
| `[wrist]` | `design` | 文字列（`WristChoice`）<br>`Preference::WristDesign` | `"net.chanfoo.nyaw.extras.watch/chronometer"` | 腕時計パネルの文字盤。どの文字盤とも重ならないよう、必ず `<プラグインの ID>/<文字盤の ID>` の形で書く。本体のデザインは `net.chanfoo.nyaw.watch/numbers` と `net.chanfoo.nyaw.watch/ring`。この形でない値は既定の文字盤として読む（同じテーブルの位置と大きさは残す）。 |
| `[wrist]` | `hour12` | 真偽値<br>`Preference::WristHour12` | `false` | 腕時計の時の数字を 12 時間で出すか（`false` は 24 時間）。 |
| `[wrist]` | `offset` | `{ position, orientation }`<br>`Preference::WristOffset` | 未設定 (`None`) | 左手コントローラ先端から見た腕時計パネルの相対姿勢。掴み操作で調整された値が保存される。 |
| `[wrist]` | `scale` | 浮動小数点数 (`0.5`〜`3.0`)<br>`Preference::WristScale` | `1.0` | 腕時計パネルの表示倍率。 |
| `[toast]` | `anchor` | 文字列（`NotificationAnchor`）<br>`Preference::NotificationAnchor` | `"bottom"` | トースト通知の視界内固定位置（上下左右・四隅の計 8 か所）。 |
| `[dashboard]` | `distance` | 浮動小数点数 (`0.6`〜`2.0` m)<br>`Preference::DashboardDistance` | `1.3` | ダッシュボードの出現距離（0.05m 刻み）。 |
| `[dashboard]` | `height` | 浮動小数点数 (`-0.5`〜`0.5` m)<br>`Preference::DashboardHeight` | `0.0` | ダッシュボードの出現基準高さからのオフセット（0.05m 刻み）。 |
| `[dashboard]` | `style` | 文字列 (`immersive` / `compact`)<br>`Preference::DashboardStyle` | `immersive` | ショートカットの二回押しで正面にダッシュボードを出すか（イマーシブ）、手首の周りにボタンを出すか（コンパクト）。 |
| `[settings]` | `pointer_tuning` | `"simple" \| "detailed"`<br>`Preference::PointerTuning` | `"simple"` | 設定画面におけるポインタ調整項目の表示モード。 |
| `[setup]` | `done` | 真偽値<br>`Preference::SetupDone` | `false` | 初期セットアップウィザードが完了しているかどうか。 |
| `[updater]` | `auto_download` | `bool` | `true` | 更新のダウンロードと適用を自動で行う。 |
| `[updater]` | `channel` | `"stable" \| "nightly"`<br>`Preference::UpdateChannel` | `"stable"` | アプリケーションの更新確認チャンネル。 |

並び順は、ルート [`AGENTS.md`](../../AGENTS.md) のクレート一覧の層の順とする。`tables.rs` の定義表も同じ順に並べる。テーブルの名前がワークスペースのクレート名であることは、テスト `every_table_is_a_crate_table` が検査する。

## 設定の追加

設定は `tables.rs` の定義表（`preferences!`）に 1 か所だけ書く。1 行から、`Preferences` のフィールド、`Preference` の列挙子、設定ファイルのテーブル、読み込み、反映ができる。

- 値をそのまま読み書きする設定: `キー => フィールド, 列挙子(型) = 既定値;`。数の設定は、続けて `in 範囲`（`values.rs` の `Range`。画面のスライダーも同じ定義を使う）を書く。
- 読み込みと書き込みの形が値と違う設定: テーブルのキーを `+ { … }`、値の作り方を `special`、変更の反映と書き込む内容を `changes` に書く。

足したら、上の一覧にも 1 行足す。

## 主な公開 API

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:86ea9f3140b1f0bd560d3ffab87310fb604524974628c4ed2ac1db13cc00d601 -->

```rust
Preferences;      // 現在の値（Preferences::load で設定ファイルのテーブルから読み込む）
Preference;       // 設定の変更
Tables;           // このクレートが読むテーブルの定義
State;            // 現在の値と反映待ちの変更（GPUI のグローバル）
get(cx);          // 現在の値の取得
set(change, cx);  // 変更のキューイング
keyboards(cx);    // キーボードの一覧の取得
edit_keyboards(cx, edit); // キーボードの一覧の変更
sync(app, store, cx); // 読み込み、反映、保存の依頼（ui::sync_settings が呼ぶ）
startup_language(app); // 画面を起動する前に出すダイアログの言語
```

<!-- /coderabbit-ai-generated:v1 -->
