---
name: adding-nyaw-setting
description: nyaw や libpanther に設定項目・永続化キー・設定画面の項目を追加・変更・削除するときに必ず使う。「設定を足して」「設定項目を追加して」「トグルやスライダーを設定に追加」「preferences に設定を足して」「config.toml のキー」「設定の検索に出てこない」「設定のリセットで消えてほしい」「プリセットやプレビュー値を保存したくない」「preferences! マクロ」「Setting 列挙子」といった話題や、`tables.rs`・`config.rs`・`search.rs`・`reset.rs`・設定画面（`settings` クレート）の行追加を行う作業で使う。
---

# adding-nyaw-setting

設定の定義・永続化・即時反映・設定画面・検索・リセット・翻訳までを一つの変更としてそろえる手順を定める。以下のパスはリポジトリルートを基準とする。

## 最初に読む正本

- `packages/libpanther/kernel/AGENTS.md` の「設定管理システム」（カーネル設定のテーブル・`Setting`・保存の規則）
- `apps/nyaw/crates/preferences/AGENTS.md`（`preferences!` の書き方と「設定項目一覧」表）
- `apps/nyaw/crates/screens/settings/AGENTS.md`（共通部品・注釈・検索・リセットの規則）
- 設定項目の翻訳を足すなら `localization-and-terms` スキル（`../localization-and-terms/SKILL.md`）、文書に設定経路を書くなら `writing-docs-mdx` スキル（`../writing-docs-mdx/SKILL.md`）

## 1. 置き場所の判断（カーネル設定かアプリ設定か）

- **カーネルが解釈して動作を変える設定**（利き手、UI スケール、明るさなど基盤の挙動に関わるもの）: `kernel` 側の `Setting`・`Settings`・`kernel/src/config.rs` の該当テーブル構造体に追加する。
  - `config.toml` のトップレベルキーはクレート名のテーブルのみにし、値を直置きしない（テスト `every_top_level_key_is_a_crate_table`）。キーにテーブル名の接頭辞を付けない。
  - `Config` のフィールド・`Setting` の列挙子・`Settings` のフィールドは層の順に並べる。旧形式キーとの後方互換は持たせない。
  - コマンドライン引数の方が設定ファイルより優先される。VR ランタイムの選択は CLI 引数のみで指定し設定ファイルに置かない。
- **nyaw 固有の見た目や操作の設定**（カーネルが値の意味を知らずアプリ側が読むもの）: `apps/nyaw/crates/preferences/src/tables.rs` の `preferences!` に足す。
  - `preferences!` のテーブル名（`ui: UiTable` の `ui`）は **その値を受け取って動作を変えるワークスペースのクレート名**で、カーネルの `Config` のテーブル名と重ねてはいけない（テスト `every_table_is_a_crate_table` が実在クレート名かつ非重複を検査する）。既存の消費クレートのテーブル（`ui`・`keyboard`・`wrist`・`dashboard`・`settings`・`updater` 等）に合う項目は、そのテーブル内に足す。新しいテーブルを作るときは層順・クレート順を既存の並びと合わせる。
  - 1 行の書き方: `key => field, Variant(Type) = 既定値;`（例: `tooltips => tooltips, Tooltips(bool) = true;`）。数値は `, in 範囲定数`（読み込みと変更の両方で収めて刻みに丸める）か `, with 丸め関数` を付ける。
  - 読み書きの型と内部値の型が違うものは `+ { ... }` で生のフィールドだけを作り、`special { ... }` で値を組み立て、`changes { ... }` で書き戻し方を定義する。
  - テーブルごとの `Tables` 構造体のフィールドは `Option<T>`（キー欠損・読み取り不可時は既定値にフォールバック）になる。型や列挙型のバリアントを追加したら、`values.rs` 等の定義と `Preference` の生成形を整合させる。

## 2. 読み書きと永続化の経路

- 設定値を手でファイルに書かない。`std::fs::write` で `config.toml` を上書きしたり、独自のスレッドで全ファイルを書き直したりしない。保存は共有の `config_store()`（`kernel::config::Store`）の `write(table, key, value)` ワーカー経由で行われ、テスト用カーネル（`Kernel::with_backend` 由来）では `store` が `None` なので保存しない。
- 変更の発行経路:
  - nyaw の設定は `preferences::set(Preference::..., cx)` または画面の共通入口（`ui::prefs` の部品が使う `ui::prefs::Change` トレイトの `.queue(cx)` や `change(...)` ヘルパー）を使う。現在値の取得は `preferences::get(cx)`。
  - カーネルの設定は `ui::set(Setting::..., cx)`（または `panels::set`）。カーネル設定と nyaw 設定を混ぜる操作も共通の `Change` / `.queue` の仕組みに載せる。
  - 画面や部品から `PanelControl` のコマンド・設定・要求のキュー（`commands`・`setting_changes`・`requests`）へ手で push するコードを新たに書かず、上記の共通ヘルパー関数を使う（なお新しい `PanelSpec` を起動するための `spawns` への追加は既存の画面でも使われる起動経路なので、設定値のキューイングとは区別する）。
- **プレビュー値と確定値を分ける**:
  - ドラッグ中に見た目だけ試す値は保存ファイルへ書き戻さない。カーネルの `Setting::BrightnessPreview` や `Setting::PointerMode` は `Kernel::set` が `store.write` の前に早期 return するためファイルへ保存されない。これらを保存用の `Setting`（例: `Brightness`）に置き換えると、スライダーを動かすたびに保存が走るので混ぜない。
  - 設定行のスライダー部品 `ui::prefs::StepRow` には 2 つの使い分けがある: 刻みを跨ぐたびに即座に変えたい設定は `.live(theme, set)`、動かすたびに画面の位置や大きさが動く設定は `.on_release(theme, window, cx, set)`（ドラッグ中は draft 値だけを見せ、離したときに 1 回 `.queue(cx)` する）。

## 3. 設定画面・注釈・検索・リセットの登録

設定の永続化だけで終わらせず、UI 側の手書き一覧を必ず一緒に更新する。

1. **設定画面の行**: カテゴリ・詳細ページの対応ファイル（`settings/AGENTS.md` のファイル表を参照）に行を追加し、行の `id`（`debug_selector`）と画面の表示を一致させる。変更は共通の `change` ヘルパー経由にする。セットアップ画面と共通の部品がある領域では `ui::prefs` を再利用し、同じ見た目を手で作り直さない。
2. **注釈の統一**: 項目の補足説明や現在値の説明を付けるときは、カードの下に出る共通部品 `components::noted` を使う。項目の中に独自の小さい文字列ラベルを勝手に作って並べない（注釈デザインが画面ごとに崩れるため）。
3. **検索 `search.rs` の `items()` への登録（漏らすと CI 失敗）**: 検索の対象は手書きの `fn items(s: &Settings, cx: &mut App)` である。**設定画面に項目を足したら `items()` にも足す**。逆も重要で、`items()` に `at(...)` を足すだけでは**画面本体に行は出ない**（`search.rs` は検索結果の索引であって画面の行を描く場所ではない）。設定ページの `.rs` や依頼された機能モジュール側の描画関数で行コンポーネントを実装して初めて、`every_item_leads_to_its_row` が `reveal` 後に `debug_bounds(item.id)` を画面上で見つけられる。
   - 追加方法: 既存の `at(category, &pages, &[(id, glyph, i18n_key)])` クロージャに渡すか、詳細画面への遷移行なら `Page::...row()` を使う。`id` には画面上の行の `debug_selector` と完全に同じ文字列（`"setting-..."`）、`i18n_key` には実在する翻訳キー（`settings.*` 等）を入れる。グリフは `&design::icons::...`。
   - 表示条件の一致: 環境や設定によって画面で隠す項目（`if now.auto_launch.is_some()` や `if updater::supported(cx)` の内側にある行など）は、`items()` でも**同じ条件**で除外・追加する。条件を外すと、隠れている設定への検索結果を選んで画面に辿り着けず、テスト `every_item_leads_to_its_row` が落ちる。
   - 画面下部の項目: 下のほうにあって初期表示では隠れることのある項目を追加・変更したときは、`search.rs` 先頭の `const LOW`（検索から選んだときに一番下までスクロールして開く対象の `debug_selector` 配列）への追加も検討する。`LOW` は長さ固定の配列 `[&str; N]` なので要素数を変えたら型の N も合わせる。
4. **リセット `reset.rs` の `user_data()`**: アプリが**新しいユーザーデータのファイルやフォルダーを保存するようになったら**、`reset.rs` の `fn user_data() -> Vec<PathBuf>` にその保存先パスも追加する。追加しないと「すべてのデータのリセット」で残ってしまう。ログや起動時に再生成するマニフェストは残す決まりなので追加しない。開発ビルドがリリース版と共有する保存先（インストール済みプラグイン等）を消さない既存の `cfg!(debug_assertions)` 分けを壊さない。

## 4. 翻訳と文書の同期

- 設定画面のラベルと説明は `locales/<言語>/app.toml` の `settings.<カテゴリ>` 配下に置き、全言語でキーとプレースホルダーを一致させる（`app.toml` と `testing.toml` の重複禁止。詳細は `localization-and-terms` スキル）。テーブル名に対応するトップレベル表がなくても、画面のカテゴリの i18n キー体系（例: ポインタ画面なら `settings.pointer.*`）に合わせる。
- 公開ドキュメントに設定の使い方や経路を書く・更新するなら `docs/GUIDELINES.md` に従い、各言語の `app.toml` の実ラベルと一致させる。新しい設定経路を文書に書いたら `apps/web/src/i18n/dictionary.test.ts` の `settingsPaths` への登録が要るか既存キー列を確認する（詳細は `writing-docs-mdx` スキル）。

## 5. 検証コマンド（実行ディレクトリに注意）

```bash
# apps/nyaw/ で実行
cargo test -p preferences        # every_table_is_a_crate_table、読み込み・範囲丸め・変更の検査
cargo test -p settings           # every_item_leads_to_its_row（検索の全項目が画面上に行を持ち翻訳が存在するか）
cargo test -p scenarios --test scenarios prefs   # 設定のシナリオ E2E（画面と連携した変更の確認）

# packages/libpanther/ で実行（kernel の設定を変えたとき）
cargo test -p kernel

# リポジトリルートで実行（翻訳キーを足したとき）
pnpm run locales:check
cd apps/nyaw && cargo test -p i18n
```

全体の clippy・fmt は各ワークスペース（`apps/nyaw` と `packages/libpanther`）で実行する。テストを実行していない場合やサンドボックスで実行できない場合は、変更したファイル間の対応（定義・`app.toml`・画面セレクタ・`search.rs`・`preferences/AGENTS.md` の表）を自分で照合し、未実行の検証を明示して報告する。
