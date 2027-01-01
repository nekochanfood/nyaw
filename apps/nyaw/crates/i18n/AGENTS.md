# crates/i18n

層: 4 UI（横断部品）

アプリケーション画面に表示される文言の国際化（多言語対応）を提供する。対応する言語は、リポジトリのルートの `locales/languages.json` が一覧を持つ（[`languages`](../languages/AGENTS.md)）。

言語ごとのリソースファイル（ルートの `locales/<言語>/app.toml` と `testing.toml`）を、一覧の順にコンパイル時にバイナリへ埋め込み（`build.rs`）、GPUI のグローバルリソースを通じて動的に文字列を解決する。言語を足すときは、一覧とリソースファイルを置くだけで、コードは変えない。翻訳の方針は [`locales/GUIDELINES.md`](../../../../locales/GUIDELINES.md) に従う。

文言・言語・辞書の追加手順は [localization-and-terms スキル](../../../../.agents/skills/localization-and-terms/SKILL.md) を読む。

## 文言解決とフォールバック規則

- **ファイル分け**: `testing.toml` には、テスト画面（`crates/screens/testing`）だけが使う文言を置く。製品のコードも使う文言は `app.toml` に置く。2つのファイルは1つの表にまとめるため、同じキーを両方に書くとパニックになる。
- **名前の表**: 言語の名前（`language-names.toml`、Unicode CLDR から `locales/language-names.mjs` で作る）と、キーボードの配列の名前（`keyboard-names.toml`、xkeyboard-config の翻訳から `locales/keyboard-names.mjs` で作る）は、`name(lang, table, key)` で引く。生成したファイルで、手では書き換えない。表示言語を足したら、両方のスクリプトを実行し直す。言語ごとに元のデータにある訳だけを書くので、文言の表と違ってキーは揃わず、キーの検査の対象にもしない。訳の無い名前は、呼び出し側が英語の名前で出す。
- **キーの形式**: ドット区切りの階層構造（例: `settings.general.title`）を用い、変数展開には波括弧 `{name}` を使用する。
- **テーブルの分け方**: 画面や機能を単位にする（`mirroring`、`panel.dock`、`watch.face` など）。設定画面の文言は `settings.<カテゴリ>`、テスト画面の文言は `testing.<画面>` に置く。
- **フォールバック**: 現在の選択言語に指定キーが存在しない場合は翻訳の元の言語（`languages.json` の `source`）のリソースを参照し、そこにも存在しない場合はキー文字列そのものをフォールバックとして返す。
- **日付・曜日書式**: `date(cx, now)` を通じて言語に応じた日付フォーマット（`common.date`）および曜日表記（`weekday.*`）を提供する。
- **整合性テスト**: CI テストにおいて、すべての言語間でキーセットおよび変数プレースホルダーが完全に一致していること、およびソースコード内の `i18n::t` 呼び出しキーがリソース内に実在することを静的に検証する。

## 主な公開 API

```rust
t(cx, key);                             // 単純な翻訳文字列の取得
tf(cx, key, &[(name, &value)]);         // 変数展開付きの翻訳文字列の取得
date(cx, now);                          // 現在言語に応じた日付文字列のフォーマット
date_short(cx, now);                    // 曜日の無い短い日付（文字盤用）
Lang::{                                 // languages::Language の別名
    ALL, SOURCE,                        // 対応する全言語、翻訳の元の言語
    code, native_name,                  // 言語のコード、言語自身での名前（例: "English", "日本語"）
};
current(cx);                            // 現在の言語の取得
set_current(cx, lang);                  // 現在の言語の切り替え
```
