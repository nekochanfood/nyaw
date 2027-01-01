---
name: panther-architecture-boundaries
description: モノレポの配置・クレートの層・依存の方向・ライセンス・OS 抽象化・clippy.toml・サブシステムの再エクスポート・アプリ識別情報・ログ・更新の配布形式境界に関わるコードや Cargo.toml・設定を書く・変える・新規クレートを作るときに必ず使う。「libpanther に置くべきか nyaw に置くべきか」「新しいクレートを追加」「依存を足して」「OS によって処理を分けたい」「Windows だけの処理」「clippy の disallowed を allow して」「subsystems から再エクスポート」「層の境界テストが落ちた」「ライセンス表記」「println でログ」「AppInfo / set_app / launch_path」「bounds check / boundaries.rs」などの話題や、上位層から std::fs・std::process・std::net・windows クレートを使いたくなったときに使う。
---

# panther-architecture-boundaries

nyaw（アプリ）と libpanther（再利用基盤）の境界を守る手順と検査条件を定める。以下のパスはリポジトリルートを基準とする。

## 最初に読む正本

- `apps/nyaw/AGENTS.md`（「アーキテクチャの階層構造」「依存の方向性」「OS 機能の禁止の仕組み」「プラグインテーマの表現を変更するとき」「アプリの識別情報」「ログ設計」「ランタイムの設計思想」「対応 OS」）
- クレートの層・境界テストの実体: `apps/nyaw/tests/boundaries.rs` と `packages/libpanther/starter/tests/boundaries.rs`
- サブシステム内の責務分け: `packages/libpanther/subsystems/AGENTS.md` と対象サブシステムの `AGENTS.md`、パネル操作なら `packages/libpanther/panels/AGENTS.md`

## 1. 置き場所とライセンス（どちらのワークスペースに入れるか）

- **利用者に届けるアプリ固有のもの・見た目や動きの値・nyaw 固有の機能・寸法やアニメーションの定数**: `apps/nyaw/`（ライセンス **MPL-2.0**）。例: nyaw 固有の色の配色値、ダイアログの標準の暗さ、パネル間の押し出しルールに nyaw 固有の値。
- **他のアプリでも使える汎用の機構・基盤**: `packages/libpanther/`（ライセンス **`MIT OR Apache-2.0`**）。
  - 基盤のコード・コメント・`Cargo.toml`・テスト名に **`nyaw` という文字列を書かない**（アプリ名やアプリ固有設定を基盤に埋め込まない）。
  - `packages/libpanther/starter/tests/boundaries.rs` の `the_code_does_not_name_nyaw` は `git grep -inI nyaw -- . :!*.md :!*.lock :!starter/tests/boundaries.rs` を実行し、`github.com/nekochanfood/nyaw` と `apps/nyaw` を除いた行に `nyaw` が残ると失敗する。**Markdown ファイル以外（`.rs` のコメントや doc コメント、`Cargo.toml` のコメント・説明文）に「nyaw のための調整」などと書いても即座に境界テストが落ちる**。
  - 依存方向は **`packages/` から `apps/` へ依存しない**（開発用の dev-dependencies も含む。基盤を利用する側にアプリの MPL-2.0 が及ぶのを防ぐため）。
  - `packages/` 内の各クレートの依存も原則 Panther ワークスペース内に閉じる。ライセンスは各クレートの `Cargo.toml` で `license.workspace = true` を使い、個別に `MPL-2.0` などを直書きしない。`Cargo.toml` には `version.workspace = true`、`edition.workspace = true` もそろえる。
- 基盤にアプリの見た目やアプリ名の既定値を置かず、**アプリ側から注入する**ための差し込み口（`Shell` トレイト、`overlay::Style`、`Gesture`、`StreamGesture`、`AppInfo` など）を使う。例: パネルの見た目 `Style` の基盤の既定値は特徴のない共通値（`Curve::default()` 等）のままにし、nyaw 側は `Shell::style`（`apps/nyaw/crates/ui` の `style()` 等）から `Motion` やデザイン値を組み立てて返す。

## 2. 層（0〜7）と依存の方向

層番号は nyaw と libpanther で共通の **0〜7** で、**層番号の大きい側（上位）から小さい側（下位）へだけ依存できる**。開発用の依存（dev-dependencies）も同じ規則に従う。

| 層 | 名前・責務 | 例（Panther / nyaw） |
|---|---|---|
| 0 | 基盤（共有の基礎部品） | Panther: `logger`, `animation`, `appinfo`, `metrics`, `pixels` ／ nyaw: `languages`, `lottie` |
| 1 | Subsystems（OS・VR・入力・描画の差異吸収） | Panther: `os`, `vr`, `input`, `rendering`, `desktop`, `media`, `update`, `net`, `diagnostics` 等（nyaw 側のクレートは層 1 に置かない） |
| 2 | オーバーレイ（空間配置・当たり判定） | `overlay`（場所は `kernel/overlay` だが層は 2 で、`kernel` の内部部品） |
| 3 | カーネル（設定・フレーム進行・パネル操作の統括） | `kernel` |
| 4 | UI・共通部品 | Panther: `panels`, `requests`, `profiler` ／ nyaw: `ui`, `design`, `gestures`, `i18n`, `preferences`, `plugins`, `updater` 等 |
| 5 | 画面（個別機能画面） | nyaw: `settings`, `dashboard`, `wrist`, `toast`, `setup` 等（Panther 側に画面クレートは置かない） |
| 6 | ブート（起動・組み立て・イベントループ開始） | `starter`, `nyaw`（`apps/nyaw` 本体）, `app_shell` |
| 7 | テスト・開発専用（本番バイナリに含めない） | `testkit` / `scenarios`, `studio`, `features` |

特殊な依存制限（層の大小だけでは分からないので重要）:

- `logger`（層 0）は**どの層からも直接参照できる唯一の横断クレートの例外**。層 0 どうしの依存は原則許可されない（`logger` は自前で他クレートに依存しない）。
- `overlay`（`kernel/overlay`）と `subsystems`（集約クレート）は **`kernel` からだけ依存できる内部構成要素**（`overlay` に `kernel` 以外から依存させない）。画面や UI 層から `overlay` や `kernel::overlay` の内部部品へ直接依存しない。
- `compositor`（内蔵 Wayland コンポジタ）に依存できるのは **`desktop` のみ**（実際は `[target.'cfg(target_os = "linux")'.dependencies]` に `compositor.workspace = true`）。nyaw 側のどのクレートからも `compositor` へ直接依存できない。上位層は `desktop` の公開 API を使う。
- `monado` は `vr` からのみ、`openxr_scene` は `vr` または `monado` からのみ依存可。nyaw 側のクレートから `monado`・`openxr_scene` への直接依存も禁止（`apps/nyaw/tests/boundaries.rs` の `allowed` が拒否）。
- **`subsystems` 集約クレートは `net`・`update`・`diagnostics` に依存せず、再エクスポート（`pub use`）もしない**。理由はこれらを上位の集約に入れると、カーネルが直接使わないのに上位すべての再ビルドが引き起こされるため。`net`・`update`・`diagnostics` を使いたいクレートは、**自分の `Cargo.toml` に直接依存を書く**（既存例: `apps/nyaw/crates/plugins/Cargo.toml` の `net.workspace = true`、`crates/updater` の `update.workspace = true`、ルート `nyaw` パッケージの `diagnostics.workspace = true`）。依存を `subsystems/Cargo.toml` や `subsystems/src/lib.rs` の `pub use` に足して手短に済ませない。
- 型や共通語彙の参照: UI・画面・testkit が使う下位の型は原則 `kernel` の再エクスポート経由で取る（ただし上記の再エクスポートしない 3 クレートの型は直接依存先から取る）。

## 3. 新規クレートを追加するときのチェックリスト

1. ワークスペースの `Cargo.toml` の `[workspace.members]` への追加:
   - Panther は `foundation/*` や `panels` 等の一部が glob だが、**`subsystems/*` は glob ではなく各サブシステムを個別列挙**しているので明示追加が必要。nyaw も `crates/screens/*`・`crates/dev/*` は glob だが、直下の `crates/<name>` は個別列挙を確認する。依存元で `foo.workspace = true` として参照するなら `[workspace.dependencies]` にも `foo = { path = ... }` を追加する。
2. 各 `boundaries.rs` の層マップと許可リスト:
   - Panther クレートなら `packages/libpanther/starter/tests/boundaries.rs` の `fn layer(name: &str) -> Option<u8>` にクレート名→層番号を追加する。同層どうしの依存を許すなら `allowed` の同層マッチ腕にも `(from, to)` を足す（層が違う上位→下位は `a > b` で通るが、特殊制限の対象は `match to` の先頭で個別判定される）。
   - nyaw クレートなら `apps/nyaw/tests/boundaries.rs` の `layer()` に追加する（Panther 側のパスは第 1 ディレクトリ `foundation`・`subsystems`・`kernel`・`panels|requests|profiler`・`testkit` から自動判定するが、`kernel/overlay` は `kernel` に引かれるため `to` の内部部品拒否リストで弾かれる）。新しい許可・拒否の意図を固定するなら `rejects_reverse_and_internal_dependencies` 等に負例アサーションも足す。
3. `apps/nyaw/AGENTS.md` の「クレート一覧」表と「アーキテクチャの階層構造」関連箇所、および新クレート自身の `AGENTS.md` を作成する。新クレートの `AGENTS.md` は冒頭に「層」と「責務」、次に「主な公開 API」の順にそろえる。自動生成マーカーで囲まれた既存の区間の外側に書く。
4. **clippy 設定の継承関係**（次節）を確認し、OS 機能を許す親ディレクトリの下に制限対象クレートを作る場合はそのクレート用の制限版 `clippy.toml` を置く。
5. 設定テーブルを持つクレートなら `kernel/src/config.rs` の `Config` 等への追加と層順を確認する。CI の変更判定（`.github/scripts/changes.sh`）は現状 `apps/nyaw/`・`packages/` 配下を広く正規表現で拾っているが、ワークスペース外や特別な読み込み資産を足した場合は `changes.sh` と `changes.test.sh` に足す。

## 4. `clippy.toml` と OS API の禁止の仕組み

- **clippy は設定ファイルを継承・結合せず、クレートのディレクトリから親方向へ見つけた最初の 1 つだけを使う**。
  - OS 機能（ファイル・プロセス・通信）を使ってよい親ディレクトリ（`libpanther/kernel`、`libpanther/foundation/logger`、`libpanther/subsystems`、`libpanther/testkit`、`apps/nyaw/crates/dev/{scenarios,studio,features}`）には、ルートの `clippy.toml` のうち OS 以外の URL 制限（`gpui::App::open_url`）だけを写した短い `clippy.toml` が置いてある。
  - その下の `libpanther/kernel/overlay` は上位層相当で OS 機能を禁止する必要があるため、親の `kernel/clippy.toml` を打ち消すように**ルートの `clippy.toml` を全文複製**したものを置いている（テスト `packages/libpanther/kernel/overlay/tests/clippy_config.rs` が `include_str!` でバイト単位の完全一致を検査する）。
  - ルート `clippy.toml` を変更したら、`kernel/overlay/clippy.toml` も完全に一致させる（変更後にコピーして一致確認する）。`gpui::App::open_url` の制限を変えたときは OS 許可側の複製（上記 7 か所）も揃える。
- ルート `clippy.toml` が禁止するもの（正確なパス）:
  - `disallowed-types`: `std::process::Command`、`std::fs::File`、`std::fs::OpenOptions`、`std::net::TcpStream`、`std::net::TcpListener`、`std::net::UdpSocket`、`ureq::Agent`。
  - `disallowed-methods`: `std::fs` の特定関数（`read`・`read_to_string`・`read_dir`・`write`・`create_dir`・`create_dir_all`・`remove_file`・`remove_dir`・`remove_dir_all`・`rename`・`copy`・`metadata`。`Path::exists` などの参照は対象外）、`ureq::get`・`ureq::post`、および `gpui::App::open_url`・`gpui::App::reveal_path`・`gpui::App::open_with_system`。
  - Windows の `windows` クレート API は「上位層の `Cargo.toml` に `windows` 依存が無いのでコンパイルできない」ことで防いでいる。上位層の `Cargo.toml` に `windows` や `std` OS 操作の代替クレートを足して回避しない。
- テストやビルドスクリプトでファイル・プロセスを使う必要がある場合のみ、ファイルまたは関数の先頭に理由コメントを添えて `#![allow(clippy::disallowed_methods, clippy::disallowed_types)]` を書ける。**アプリ本体や通常のライブラリコードに付けて禁止を回避してはいけない**（既存のテストでも「ファイル操作の制限を外すため」の理由コメントが付いている）。なお `clippy.toml` の記述形式に合わせ、`disallowed-methods` の `allow-invalid` など既存の書き方を確認して編集する。

## 5. OS 抽象・ランタイム非依存・サブシステムの境界

- OS の差異は担当のサブシステム内に閉じ込め、OS 別のコードは `src/windows.rs`・`src/linux.rs`（大きければ `src/linux/...` 等のサブディレクトリ）に置く。`lib.rs` では共通のトレイト・型・関数シグネチャを定義し、`#[cfg(windows)] mod windows;`・`#[cfg(target_os = "linux")] mod linux;` と `pub use` で OS バックエンドを振り分ける（`subsystems/os/src/lib.rs` の実例に倣う）。
- OS 固有の外部依存は `Cargo.toml` の `[target.'cfg(target_os = "linux")'.dependencies]` や `[target.'cfg(windows)'.dependencies]` に入れ、無条件の `[dependencies]` に入れない。
- **UI 層以上（層 4・5・6 の UI コード）で `cfg!(windows)`・`#[cfg(target_os = ...)]` や OS 名の判定によって処理を分岐させない**。分岐したい処理はサブシステム側の共通関数にして上位層からはその関数を呼ぶ。
- **UI 層以上で VR ランタイムの種類（OpenVR / OpenXR / novr）によって処理を分岐させない**。`novr` はテスト用の暫定物ではなく正式なランタイムなので対等に扱う。機能差（6DoF トラッキングや直接掴み移動が novr でできない等）はサブシステム側の能力値・カーネルが返す可否として表現し、基本操作と画面遷移は全ランタイム共通にする。コントローラの機種名での直接判定も上位層では書かず、入力層の `PROFILES` / `MODELS` の情報を使う。
- サブシステムの公開する設定や型で `compositor` 固有の型を上位に漏らさず、`desktop` の型変換で吸収する。

## 6. パネル・設定・システムへのアクセスと `os` の関数

- パネル操作・全体設定・システム要求の発行は共通ヘルパーを使う:
  - `panels::command(panel: PanelId, command: PanelCommand, cx: &mut App)` / `panels::commands(...)`
  - `panels::set(setting: Setting, cx: &mut App)`、`panels::request(request: Request, cx: &mut App)`（nyaw では `ui::command`・`ui::set`・`ui::request`・`preferences::set` が使われる）。
  - 型のパス: `PanelId`・`PanelCommand`・`Setting`・`Request` は `kernel::...`（`panels` ルートは型を再エクスポートしない）。OS サブシステムへの公開パスは `kernel::subsystems::os`（`kernel` 内の `use subsystems::os;` は private なので `kernel::os` というパスは外から見えない）。
- `os` の便利関数を正しく使い、アプリ名を直書きしない:
  - `os::set_app(info: AppInfo)` は**ロガー初期化・設定読み込み・その他の os 関数の前に一度だけ**呼ぶ（`os::app()` で参照すると `UNNAMED` が確定し、後から `set_app` すると panic する）。起動の順序は `os::set_app(...)` → （Windows の `updater::redirect` による side-by-side 処理が `Ok(true)` ならここで終了）→ `logger::init(...)` → `Kernel::boot(...)` → `panels::run_shell(...)`。アプリ名・ID・保存先名を下位クレートに直書きせず `AppInfo`（`os::app()` や引数で受け取る `AppInfo`）から導出する。
  - 環境変数は `os::env(name)` に**接頭辞を付けない名前**を渡す（`os::env` が内部で `app().env_name(name)` を呼び、`<id の大文字・'-'→'_'>_` を自動で付けるため。例: `id = "my-app"` なら `MY_APP_LOG` に対して `os::env("LOG")` と呼ぶ）。
  - 保存先パスは `os::config_dir()`（debug では設定名に `-dev` が付く）・`os::data_dir()`・`os::log_dir()` から取り、固定の絶対パスや `%APPDATA%` を書かない。
  - 自動起動・ショートカットなど外部に登録する起動パスは `os::launch_path()` を使う。AppImage のマウント内実行ファイルを直接登録しないため、Linux では AppImage ファイル本体（`APPIMAGE`）→ `PATH` 上の対応する起動コマンド（リンク先やラッパーが一致するもの）→ 実行ファイルの順で選ばれる。

## 7. ログとファイル・スレッドの作法

- ログは `logger::trace!` / `debug!` / `info!` / `warn!` / `error!` を使い、**1 行 1 件の logfmt** にする（先頭の `ts`・`level`・`target`・`msg` の後に `key=value` を並べる）。書き方は `logger::info!("runtime selected", runtime = runtime, fallback = true)` や `logger::warn!("...", error = e, panel = ?panel)` で、`=` は Display、`?expr` は Debug 整形。キー名は snake_case。
  - **`println!` / `eprintln!` は使わない**（clippy 設定ではなく規約による禁止で、テストハーネスの出力のみ例外）。テストの失敗メッセージや通常のエラー報告もパニック・戻り値と構造化ログに分ける。
- 日本語を含むメモや文書ファイルを書くときは、シェルのリダイレクト（`>`）や PowerShell の既定の `Set-Content` に頼らず、エディタ用のファイル書き込み・編集ツールを使う（Windows のシェルリダイレクトでは文字コードが壊れて文字化けすることがある）。
- UI のメインスレッドでファイル I/O・重い計算・通信待機を行わない。ファイル読み書き・パッケージ読み込みを上位層に書くときも、サブシステムの関数か非同期の読み込み経路に乗せる。

## 8. 更新パッケージの検証と配布形式の境界（更新まわりを触るとき）

- アプリが自分でダウンロード・適用してよい配布形式は `update::Package::self_updating()` が真を返す **`WindowsSetup` と `AppImage` のみ**（`Package` は `update` クレートの再エクスポート `update::Package`）。`Tar`（tar.gz）・`Deb`・`Rpm`・`Pacman` は自己更新せず、新しい版の通知とリリースページを開くボタン（`link` 経由）にする。Linux の `cargo build` 成果物など `update-info` を持たない実行ファイルは更新確認自体を行わない（`Package::current()` が `None` を返すケース）。
- アセット名の照合（`Package::matches`）は `<os::app().id>-` 接頭辞と形式別接尾辞の間のバージョン部分が空でなく、**`/` や `\` を含まない**ことを要求する（パス区切りを含むファイル名や `..` によるディレクトリ脱出を拒否）。配布物のアセット名を変えたら `Package::suffix` や Web 側の対応箇所（`apps/web/src/download/releases.ts`）も確認する。
- ダウンロードはブロッキング関数なので別スレッドで呼び、保存先は共有の `/tmp` ではなく `os::data_dir()` 配下の `update` 等の専用ディレクトリにする。サイズ上限と宣言サイズの一致、`sha256:` プレフィックス付き digest の検証（`SHA-256` をストリーミング計算して大小文字無視の 16 進比較）を通し、検証失敗・不一致のときは部分ファイルを削除する。既存キャッシュも使用前に再検証し、保存後のパスのファイル名が要求の名前と一致するかも確かめる。

## 9. 検証コマンド

```bash
# packages/libpanther/ で実行
cargo test -p starter --test boundaries    # 層・ライセンス・nyaw 名非含有・依存方向
cargo test -p overlay --test clippy_config # kernel/overlay/clippy.toml の全文一致
cargo test -p kernel                       # 設定テーブル・config_store 等

# apps/nyaw/ で実行
cargo test -p nyaw --test boundaries       # nyaw 側の層・MPL ライセンス・画面間依存

# 両ワークスペースで（OS 禁止 API の clippy 検査は --all-targets で走る）
cargo clippy --workspace --all-targets -- -D warnings
```

`clippy.toml` を変えたらキャッシュされた lint 結果を使わないよう注意する（必要に応じて対象を clean してから clippy を実行する）。Linux 専用の依存・コードを触った場合は Linux 側のコンパイル・clippy・テスト結果（CI または利用可能な Linux 環境）も確認し、未確認の環境は報告に明記する。
