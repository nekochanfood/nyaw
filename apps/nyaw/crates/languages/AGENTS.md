# crates/languages

層: 0 基盤

## 責務

対応する言語（コードと、その言語自身での名前）を型 `Language` にして提供する。一覧はリポジトリのルートの `locales/languages.json` が唯一の情報源で、`build.rs` が取り込む。言語を足すときは、この一覧に足し、`locales/<言語>/` に翻訳を置く。言語ごとの条件分岐コードは変えない。

`languages.json` の各要素は `code` と `name` に加え、任意の項目を持てる。

- `aliases`（文字列の配列）: `Accept-Language` や OS の言語タグをこの言語に解決するときの別名（例: `zh-Hans` なら `["zh-CN", "zh-SG"]`）。`Language::from_locale` が `code` と `aliases` の最長プレフィックス一致（ハイフンの区切り単位）で選ぶため、言語コード自体にない `zh-Hant-TW` のような複合タグも追加設定なしで解決できる。
- `fonts`（文字列の配列）: その言語の表示中に本文で優先するフォントのファミリー名（優先する順）。`design::font` が `ui` からの呼び出しで使う（書体ファイルの埋め込み登録は `design` 側の資産として必要）。

`i18n::Lang` と `preferences::Language` は、どちらもこの型である。設定ファイルでは言語のコード（`"en"`、`"ja"`、`"zh-Hans"`）で保存する。

## 主な公開 API

```rust
Language::ALL;                // 対応する全言語（一覧の順）
Language::SOURCE;             // 翻訳の元の言語（一覧の `source`）
Language::from_code("ja");    // コードから
Language::from_locale("zh-TW"); // ロケール・Accept-Language タグから（code・aliases の最長一致）
l.code(); l.native_name();    // コード、言語自身での名前
l.aliases(); l.font_families(); // 別名タグ、優先フォントのファミリー名（任意項目）
l.next();                     // 一覧の順の次の言語
Language::EN; Language::JA; Language::ZH_HANS; // コードから生成する定数
```
