<!-- coderabbit-ai-generated:v1 -->

# crates/app_shell

層: 6 アプリの組み立て

## 責務

nyaw の常駐パネルと画面のライフサイクルを調停する。wrist を載せ、ダッシュボードと通知を生成し、ショートカットによる開閉、ロックダウンと手首の移動可否を管理する。起動時にプラグインの読み込み（[`plugins::start`](../plugins/AGENT.md)）を始める。各画面の描画は各クレートが担う。

## 主な公開 API

- `spec(settings, preferences, debug, settings_screen)`: 常駐パネルの起動仕様。
- `AppShell::new`: シナリオテストなどでビューを生成する。

## 検証

`cargo test -p app_shell` と `cargo test -p scenarios --test scenarios` で開閉、ロックダウンと画面の連携を確認する。
