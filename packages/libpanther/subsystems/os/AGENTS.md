# libpanther/subsystems/os

層: 1 Subsystems

データ保存先ディレクトリ、VR ランタイム検出、高精度タイマー設定、GPU プロセス優先度制御など、オペレーティングシステム固有の機能差を吸収する。あわせて、保存先などの名前の元になるアプリの識別情報を保持する。

OS 固有の条件付きコンパイル（`#[cfg(windows)]` 等）は、その処理を担当する各サブシステムの中に閉じる（たとえば画面キャプチャは `desktop`、描画ホスト固有の処理は `rendering`）。各サブシステムは OS ごとの実装を `src/windows.rs` のような別ファイルに置く。本クレートが受け持つのは、保存先パスやタイマーのように特定のサブシステムに属さない OS 差異である。

## 主な責務と仕様

- **パス管理**: アプリケーション設定（`config_dir`）、ログファイル（`log_dir`）、およびユーザーデータ（`data_dir`）の配置先パスを提供する。ディレクトリ名はアプリの識別子とする。開発ビルド（debug）では、設定のディレクトリ名に `-dev` を付けて分離し、リリース版の設定との衝突を防止する。
- **起動用のパス (`launch_path`)**: アプリを次回起動するときに指定するパスを返す（SteamVR の自動起動の登録に使う）。通常は実行ファイルである。Linux では、`PATH` にそのアプリを起動するコマンド（`/usr/bin` のシンボリックリンクや、同じ導入先のラッパー）があれば、コマンドのパスを返す。版ごとに別のディレクトリへ導入する環境では、実行ファイルのパスが更新で変わり、登録したパスから新しい版を起動できなくなるためである。Linux の AppImage では実行ファイルが一時的なマウント先にあり、終了すると参照できなくなるため、AppImage ファイルを返す。ランタイムが設定する `APPIMAGE` と `APPDIR` は子プロセスにも引き継がれるため、実行ファイルが `APPDIR` の下にある場合に限って採用する。
- **高精度タイマー (`precise_timers`)**: Windows 環境においてスリープ精度の低下を防ぐため、OS のタイマー分解能を 1ms に引き上げる。
- **システム言語検出 (`ui_language`・`ui_locale`)**: OS の表示言語を取得し、`ui_language` は言語のコード（`"ja"`、`"fr"` など。地域は含まない）を、`ui_locale` は文字体系・地域を含む言語タグ（`"zh-CN"`、`"zh-Hant-TW"` など。区切りは `-`）を返す（決まっていなければ `None`）。`C`・`POSIX` はどちらも `None`。対応する言語への対応付けは上位層が決める。
- **昇格の検出 (`elevated`)**: 管理者に昇格した権限（Linux では root）で動いているかを返す。調べられなければ、昇格しているものとして扱う。
- **ランタイム検出**: システムにインストールされている OpenVR パス定義ファイルや OpenXR ランタイムマニフェストの位置を探索する。

## アプリの識別情報

`AppInfo` は、表示名（`name`）、識別子（`id`）、ランタイムに登録するキー（`key`）、バージョン（`version`）、更新を取得するリポジトリ（`repository`）の組である。サブシステム、オーバーレイ層、カーネルは、アプリの名前をコードに固定せず、この値から作成する。

| 使い道 | 値 |
|---|---|
| 保存先のディレクトリ、更新の作業用のディレクトリとプロセスの名前 | `id` |
| 実行ファイル名、リリースのアセット名の接頭辞、ビルド番号の注釈（`<!-- <id>-build: <番号> -->`） | `id` |
| オーバーレイのキー、OpenVR と OpenXR のアクションセット | `id` |
| ランタイムの画面、エミュレーターの題名、テスト通知の送信元 | `name` |
| SteamVR のアプリキー | `key`（開発版は `.dev` を付ける） |
| HTTP の User-Agent | `<id>/<version>` |
| D-Bus で名乗る名前、GNOME Shell の拡張機能の ID | `bus`（拡張機能の ID には `id` も使う） |
| 動作中に読む環境変数の接頭辞（`<ID>_CAPTURE` など） | `id` を大文字にし、`-` を `_` に替えたもの |

アプリは起動の最初（ロガーと設定の読み込みより前）に `set_app` で一度だけ指定する。指定せずに参照すると `AppInfo::UNNAMED`（識別子は `app`）に確定し、その後の `set_app` はパニックする。指定前の値を使用した処理と、指定後の処理とで、保存先などが食い違うためである。テストは指定せずに `UNNAMED` で動作する。識別情報はプロセスに 1 つのため、引数で受け渡さずグローバルに保持する。

nyaw の値は `identity` クレート（[`../../../../apps/nyaw/crates/identity/AGENTS.md`](../../../../apps/nyaw/crates/identity/AGENTS.md)）が持つ。

## 主な公開 API

```rust
set_app(info);              // アプリの識別情報の指定（起動の最初に一度だけ）
app();                      // アプリの識別情報の取得
env(name);                  // アプリの接頭辞を付けた環境変数の取得
config_dir();               // 設定保存先ディレクトリの取得
log_dir();                  // ログ保存先ディレクトリの取得
data_dir();                 // ユーザーデータ保存先ディレクトリの取得
launch_path();              // 次回の起動に指定するパスの取得
running_appimage();         // 実行中の AppImage ファイルの取得（Linux のみ）
data_search_dirs();         // 共有データの検索先の取得（Linux のみ）
file_uri_path(uri);         // file の URI が指すパスの取得（Linux のみ）
precise_timers();           // 高精度タイマーの有効化
high_gpu_priority();        // GPU プロセス優先度の引き上げ
ui_language();              // OS 表示言語の取得（言語コード）
ui_locale();                // OS 表示言語の取得（文字体系・地域付きの言語タグ）
elevated();                 // 管理者（Linux では root）の権限で動いているか
openvr_paths_file();        // OpenVR 設定ファイルのパス取得
openxr_runtime_manifest();  // OpenXR アクティブランタイムマニフェストのパス取得
attach_console();           // 親コンソールへのアタッチ（--console 指定時）
error_dialog(title, msg);   // 致命的エラー時のネイティブダイアログ表示
error_dialog_with_action(title, heading, msg, action, close); // 続け方を選ぶボタンのあるエラーのダイアログ（action が押されたら true）
write_file(path, contents);  // ファイルの書き込み（内容が同じなら書かない）
read_text(path);            // テキストファイルの読み込み
create_dir(dir);            // ディレクトリを親ごと作る
remove_tree(dir);           // ディレクトリを中身ごと消す（リンクはたどらない）
open_folder(dir);           // ディレクトリをファイルマネージャーで開く（エクスプローラー、xdg-open）
read_tree(dir, limit);      // フォルダーの下のファイルを相対パスと中身で読む（合計の大きさと項目の数に上限。リンクはたどらず、調べた後にリンクへ差し替えられたファイルも開かない）
tree_stamp(dir);            // フォルダーの下の更新時刻と大きさから作る値（変更の検知に使う）
subdirs(dir);               // 直下のディレクトリ
```

## OS ごとの実装

バックエンドは Windows（`src/windows.rs`）と Linux（`src/linux.rs`）の 2 つである。それ以外の OS ではコンパイルエラーとする。Linux の保存先は XDG Base Directory に従う。

| 項目 | Windows | Linux |
|---|---|---|
| 設定（`config_dir`） | `%LOCALAPPDATA%\<id>` | `$XDG_CONFIG_HOME/<id>`（既定 `~/.config/<id>`） |
| データ（`data_dir`） | `%LOCALAPPDATA%\<id>` | `$XDG_DATA_HOME/<id>`（既定 `~/.local/share/<id>`） |
| ログ（`log_dir`） | `%LOCALAPPDATA%\<id>\logs` | `$XDG_STATE_HOME/<id>/logs`（既定 `~/.local/state/<id>/logs`） |
| 共有データの検索先（`data_search_dirs`） | なし | `$XDG_DATA_HOME`、`$XDG_DATA_DIRS`（既定 `/usr/local/share:/usr/share`） |
| OpenVR のパス定義 | `%LOCALAPPDATA%\openvr\openvrpaths.vrpath` | `$XDG_CONFIG_HOME/openvr/openvrpaths.vrpath` |
| OpenXR のランタイム | `XR_RUNTIME_JSON`、レジストリの `ActiveRuntime` | `XR_RUNTIME_JSON`、`openxr/1/active_runtime.json`（OpenXR ローダーと同じ探索順） |
| 表示言語 | `GetUserDefaultUILanguage` | 環境変数 `LC_ALL` > `LC_MESSAGES` > `LANG` |
| タイマーの精度 | 1ms に引き上げる | 変更しない（`sleep` は hrtimer により高精度） |
| GPU の優先度 | HIGH に引き上げる | 汎用の API がないため引き上げない（常に `false`） |
| エラーのダイアログ | `MessageBoxW`。ボタンの名前を指定するもの（`error_dialog_with_action`）は `TaskDialogIndirect` | zenity または kdialog。どちらもなければログに記録する |

`TaskDialogIndirect` は comctl32 のバージョン 6 にだけある。`error_dialog_with_action` を呼ぶ実行ファイルには、バージョン 6 を指定するマニフェストを埋め込む（`gpui` の `windows-manifest` フィーチャーが埋め込む）。

キーボード（`keyboard`）の Linux 側は、システムの設定が示すキー配列の検出（`keyboard::detect_layout`）だけを持つ。配列は `XKB_DEFAULT_LAYOUT` > `setxkbmap -query` > `localectl status` の順に探索する。OS への入力送信（Windows の `SendInput` に相当）には表示サーバーとの接続が要るため、Linux では `desktop` が `Host` を実装し、接続、配列の選択、送信を担う（[`../desktop/AGENTS.md`](../desktop/AGENTS.md)）。OS の API を直接使う監視役（`Watcher::new`）は Windows にだけある。

Linux には、XKB の配列（テキスト）の読み取りと加工（`keyboard::xkb`。文字から keysym、配列での文字のキーと段、文字の無いキーへの文字の追加、段を押すキー列）もある。表示サーバーへの接続を持たない純粋な処理で、OS キーボードの送信（`desktop`）と、内蔵コンポジタ（`desktop/compositor`）が共有する。
