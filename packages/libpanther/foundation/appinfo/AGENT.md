# libpanther/foundation/appinfo

層: 0 基盤

アプリの識別情報（`AppInfo`: 名前、識別子、ランタイム登録キー、D-Bus の名前、バージョン、更新の取得元）の定義だけを持つ。保存先の名前、ランタイムへの登録、更新の取得元などは、この値から作成する。

値をプロセスに 1 つだけ保持する側は `os` サブシステム（`set_app` / `app`）であり、本クレートは値の保持を持たない。アプリ固有の値を定義するクレート（`identity`、`starter`）が、下位層の型を得るためだけに上位層へ依存せずに済むよう、定義を基盤層に置く。`os` はこの型を再エクスポートする。

## 主な公開 API

```rust
AppInfo;        // アプリの識別情報
AppInfo::UNNAMED;
AppInfo::config_name;  // 保存先のディレクトリ名（debug ビルドは -dev 分離）
AppInfo::user_agent;   // HTTP の User-Agent
AppInfo::env_name;     // 動作中に読む環境変数の名前（接頭辞を付ける）
AppInfo::is_valid;     // 保存先や登録に使える形か
```
