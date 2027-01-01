# crates/identity

層: 4（アプリの定義）

## 責務

nyaw の識別情報（`os::AppInfo`）を 1 か所で定義する。ブート（`src/main.rs`）と、実際の VR ランタイムを使う `scenarios` の入口（`cargo runtimes`、`tests/runtimes.rs`）が、起動の最初に `os::set_app` へ渡す。識別情報の使い道は [`../../../../packages/libpanther/subsystems/os/AGENTS.md`](../../../../packages/libpanther/subsystems/os/AGENTS.md) を参照する。

nyaw 固有の値であるため、ライセンスは MPL-2.0 とする。

## 主な公開 API

```rust
NYAW;  // nyaw の識別情報
```

## 値を変える場合の影響

公開済みの版と同じ値を保つ。変えると、次のものが引き継がれない。

- 利用者の設定、ログ、データの保存先
- SteamVR のアプリの登録、自動起動、コントローラのバインド
- 導入済みの GNOME Shell の拡張機能（ID と D-Bus の名前）
- 利用者向けの文書に載せた環境変数の名前（`NYAW_CAPTURE` など）
- 更新の対象（リリースのアセット名とビルド番号の注釈。`installer/` と `.github/workflows/release.yml` も同じ名前を使う）
