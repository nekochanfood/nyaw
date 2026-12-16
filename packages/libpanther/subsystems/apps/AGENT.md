# libpanther/subsystems/apps

層: 1 Subsystems

インストール済みアプリの解決を担当する。アプリ ID から名前・実行ファイル名・アイコンを引き、一覧を別スレッドで取得する。Windows ではスタートメニュー（`shell:AppsFolder`）から解決し、起動もここが行う。

Linux では `.desktop` ファイルとアイコンテーマの PNG から解決する。起動は行わない。nyaw の中のコンポジタへの接続設定とプロセス管理は [`desktop`](../desktop/AGENT.md) が持ち、起動に必要な項目（`desktop_entry`）の取得だけをここに置く。

画面キャプチャや入力注入は持たない。メディア（`media`）と通知（`notifications`）は、再生中・通知元のアプリ情報をこのクレートから引く。

## 主な公開 API

```rust
Icon;              // アイコンの画像（RGBA）
InstalledApp;      // 解決したアプリ（名前、ID、実行ファイル名、アイコン）
InstalledApp::owns_window;  // ウィンドウがこのアプリのものか（DesktopEntry ではなく app と名前で判定）
InstalledApps;     // 一覧の取得（別スレッド）
installed_apps();  // 一覧をその場で取得する（待機する）
installed_app(id); // 1 件を引く
app_icon(id);      // アイコンだけ引く（Windows のみ。ほかは None）
themed_icon(value);// .desktop の Icon の指す画像（Linux のみ。ほかは None）
app_key(exe);      // 実行ファイル名の照合キー
launch(id);        // 起動する（Windows のみ）
desktop_entry(id); // 起動に使う .desktop の項目（Linux のみ）
```
