# crates/foundation/languages

層: 0 基盤

## 責務

対応する言語（コードと、その言語自身での名前）を型 `Language` にして提供する。一覧はリポジトリのルートの `locales/languages.json` が唯一の情報源で、`build.rs` が取り込む。言語を足すときは、この一覧に足し、`locales/<言語>/` に翻訳を置く。コードは変えない。

`i18n::Lang` と `preferences::Language` は、どちらもこの型である。設定ファイルでは言語のコード（`"en"`、`"ja"`）で保存する。

## 主な公開 API

```rust
Language::ALL;                // 対応する全言語（一覧の順）
Language::SOURCE;             // 翻訳の元の言語（一覧の `source`）
Language::from_code("ja");    // コードから
l.code(); l.native_name();    // コード、言語自身での名前
l.next();                     // 一覧の順の次の言語
Language::EN; Language::JA;   // コードから生成する定数（テストなどで言語を指すとき）
```
