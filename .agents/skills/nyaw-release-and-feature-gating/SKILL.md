---
name: nyaw-release-and-feature-gating
description: nyaw のビルド構成（`cargo nyaw` の `--features-include`・`--features-exclude`・`--bundle-plugins`）、リリースに入れる／入れない機能、updater 機能の有効化と通知のみの配布形式、同梱プラグインとインストーラーのスモーク確認、CalVer・タグ・パッケージ版数・`stable`/`nightly` ブランチ・ビルド番号注釈・リリースノート・`release.yml`・`prepare-release.yml`・配布物のファイル名を変更・追加・レビューするときに必ず使う。「リリースに機能を出したい」「feature をリリースから外して」「`updater` が入っていない」「自動更新できない」「`--features-exclude` と `--features` を併用したい」「同梱プラグインが入っていない」「CalVer のタグを検証して」「ビルド番号をリリースノートに入れる」「`stable` や `nightly` ブランチ」「AppImage の更新情報」「配布物のファイル名を変えたい」などの依頼や、`apps/nyaw/Cargo.toml` の `[features]`・`crates/dev/features`・`crates/updater`・`installer/`・`release.yml`・`prepare-release.yml` を編集するときに使う。
---

# nyaw-release-and-feature-gating

ビルド時の機能切り替え（`cargo nyaw`）、配布物への組み込み（更新・プラグイン）、リリースの版管理とタグ・ブランチ運用、配布形式とアセット名の対応を定める。以下のパスはリポジトリルートまたは `apps/nyaw/` 基準。

## 最初に読む正本

- `apps/nyaw/AGENTS.md`（「フィーチャーによる依存の制御」「同梱するプラグイン」「バージョン管理とリリース手順」「Linux の配布」「アプリの識別情報」）
- `apps/nyaw/crates/dev/features/AGENTS.md` と `src/main.rs`（`cargo nyaw` の引数書き換えの実装）
- `apps/nyaw/crates/updater/AGENTS.md`（チャンネル・`enabled` フィーチャー・`notify_only`・更新手順）
- `.github/workflows/prepare-release.yml`・`.github/workflows/release.yml`・`.github/workflows/linux.yml`・`.github/workflows/windows.yml`・`apps/nyaw/installer/linux.sh`・`smoke.ps1`・`smoke.sh`・`nfpm.yaml`

## 1. `cargo nyaw` の 3 つの引数（正確な変換規則）

`cargo nyaw` は `apps/nyaw/.cargo/config.toml` の alias から `crates/dev/features`（層 7・開発専用）のバイナリを呼ぶ。通常の引数はそのまま cargo に渡し、次の 3 つだけを `main.rs` で置き換える。**`--` の後ろは起動するアプリの引数なので、書き換え・抽出の対象外**（`own_len` が最初の `"--"` の位置までを扱う）。値の区切りは `;` で、空白を `trim` して空要素は捨てる。シェルが `;` をコマンド区切りに読むので値は引用符で囲む（`--features-exclude="a;b"`）。

- **`--features-exclude="A;B"`**: nyaw の `default` から A・B を外し、`--no-default-features --features=<残り>` に置き換える（残りが空なら `--no-default-features` のみ）。
  - 指定名が `default` に無い場合は **ビルドせずにエラー**にする（書き間違いで「外したはずの機能が残る」のを防ぐため）。依存のフィーチャー名（`kernel/...`）や存在しない nyaw フィーチャーも拒否する。
  - **`--features`・`-F`（`--features=x` や `-Fx` や分離形 `-F x`）・`--all-features` と一緒には使えない**（cargo は `--no-default-features` があっても明示フィーチャーを有効にするので外したものが戻るため）。分離形の次トークン `"a"` 自体はチェックせず、`--features` トークンを見つける時点で拒否する。`--` の後ろの `--features` はアプリ引数なので拒否しない。
  - 残りの `default` フィーチャーや `--features-include` で足したフィーチャーが **推移的に** 外したフィーチャーを有効にする場合もビルドせずにエラーにする（`select` は `enabled` キューで有効化の閉包をたどり、`{other} is still enabled by {name}` という理由を出す）。`kernel/...` のような依存機能を暗黙に有効にするフィーチャーも同じ検査にかかる。
- **`--features-include="A;B"`**: `default` に無い、明示指定したビルドにだけ入るフィーチャーを足す。**`--features-exclude` が無い単独指定では `--no-default-features` を付けず `--features=A,B` だけ**を足し、既定フィーチャーは残る。`--features-exclude` と一緒に指定したときは、残った `default` と足す分を `,` で結んだ `--features=` を一つ作る。
  - 足す名前は **nyaw の `[features]` に存在する名前だけ**を受け付ける（`features[name]` が存在しない名前や `kernel/desktop-ime` のような依存のフィーチャーは拒否）。同じ名前を include と exclude の両方に指定するとエラー、include 経由で exclude が復活する場合もエラー。複数の `--features-include=` 指定はまとめられる（`take` が `extract_if` で全件集める）。
- **置き場所のルール**: 変換した `--no-default-features`・`--features=` は `own_len` の位置（`--` の直前）へ `splice` して差し込むので、後ろの `--` とアプリ引数の位置関係を壊さない。
- **`--bundle-plugins="A;B"`**: パス（`plugin.toml` のあるフォルダー、またはプラグインフォルダーを並べたフォルダー。リポジトリ外でもよい）を `cargo nyaw` を実行した場所 `here` からの絶対パスに直し、環境変数 **`NYAW_BUNDLED_PLUGINS`**（`;` 区切り）で `plugins` の `build.rs` に渡し、cargo のコマンドライン引数からは取り除く。
  - フォルダーが存在しない場合はビルド開始前にエラーにする（`is_dir()`）。指定しないビルドには何も同梱されない。`--bundle-plugins=""` を明示した場合は空文字の `Some("")`（何も同梱しない指定）を環境変数に渡し、未指定（`None`）とは区別される。

## 2. リリースに出さない機能・配布物だけに入れる機能の追加手順

### リリースに含めない機能（`--features-exclude`）

`main` には入れるが一般向けリリースには出さない機能は、`apps/nyaw/Cargo.toml` の `[features]` に定義して **`default` に並べる**（ソースビルドや CI の clippy/test では有効）。外す OS の配布物ビルド（Windows なら `release.yml` と `windows.yml`、Linux なら `linux.yml`）の `cargo nyaw build` に `--features-exclude` で名前を足す。機能が下の層にあるなら `kernel`・`subsystems` へ同名フィーチャーで転送する。

- いま Windows のリリースで外しているのは **`desktop-ime`** だけ（PC 全体に登録する DLL にコード署名が付くまで。Linux のリリースには含める）。Linux のワークフローに `desktop-ime` の `--features-exclude` を足してはいけない。
- **外れたビルドの UI はフィーチャーの `cfg` ではなく「機能が使えるか」のカーネル判定**で出し入れする（下の層が使えないと答える）。配布物に残ると困るファイルや PC への登録が無いことは **`installer/smoke.ps1`（Windows）・`installer/smoke.sh`（Linux）** で確かめる（`desktop-ime` のテキストサービスやアドオンが入っていないことをスモークで検査している）。
- 正式にリリースへ出すときは、ワークフローの `--features-exclude` から名前を消し、スモークの「入っていないことの確認」も消す。確認は `cargo nyaw check --features-exclude="..."` で外した構成がコンパイルできることを確かめる（CI の通常 clippy は外した構成を検査しないので忘れやすい）。

### 明示したビルドにだけ含める機能（`--features-include` の `updater`）

`updater` は **`default` に並べない**（ソースビルドした nyaw が公式リリースで勝手に置き換えられないようにするため）。配布物を作るワークフロー（`release.yml`・`windows.yml`・`linux.yml`）のビルドに **`--features-include="updater"` を必ず付ける**。

- チェーンは `apps/nyaw/Cargo.toml` の `updater = ["updater/enabled"]` で、`crates/updater` 内では `cfg!(feature = "enabled")` を参照する（外から `feature = "updater"` をクレート内で直接見るのではない）。指定を忘れても **ビルド自体は成功する**が、その版の利用者はアプリから更新できなくなる。
- **コードは無効なビルドでもコンパイルさせ、`cfg!(feature = ...)` で動作だけを止める**（`#[cfg(feature = ...)]` で関数ごと消すと無効ビルドのコードが検査されず、CI の clippy/test で検出できなくなる）。`updater` の `installed()`・`redirect`・`cleanup` も `cfg!(feature = "enabled")` で分岐し、`enabled` が無い `redirect` は自分を起動し直す（`update::wait_previous()` を呼んで `false` を返し）・`cleanup` は何もしない。OS の通信・ファイル・プロセス API を `updater` クレートから直接呼ばず、すべて `update` サブシステムに任せる（`clippy.toml` でも禁止）。
- `installer/smoke.ps1` と `installer/smoke.sh` は配布物で更新機能の有効さを確かめる（`updater` 節の検査を消したり、`--features-include` 忘れを許すようにしない）。同梱プラグイン（`--bundle-plugins="plugins/extras"`）もビルド引数で指定されて初めて同梱され、同じく smoke の両方で `net.chanfoo.nyaw.extras.*`（now-playing, qr-reader, watch, theme, key-sound）が読み込まれていることを確かめる。同梱物を増やしたら smoke の両方の一覧にも足す。
- 同梱プラグインを使うテストはビルド引数に左右されないよう `plugins::load_extras` でフォルダーから読み込む（ビルドに同梱されたものを前提にしない）。同梱が無いビルドでは文字盤はナンバーとリング、テーマは本体の 3 つ、打鍵音は標準音に戻る（設定にプラグインの ID が残っていても本体のもので描く）。

## 3. `updater` クレートの新旧判定・チャンネル・UI ゲーティング

- **新旧はバージョン文字列ではなくビルド番号（`u32`）で比べる**: ビルド番号は `git rev-list --count HEAD`（リポジトリ全体のコミット数なので他パッケージのコミットでも増えるが、線形履歴上の大小比較は単調増加で正しい）。チャンネル名の並び順に規則がない（`patch` のように正式版より後に出す名前もある）ので semver や文字列比較は使わない。
- **`newest(releases, build, channel)`**: `r.build > build`（**同じビルド番号は対象外**。`>=` ではない）を満たし、かつ `channel == UpdateChannel::Nightly` ならプレリリースも含み、`Stable` では `!r.prerelease` のものだけを対象にして、**`r.build` の最大（`max_by_key(|r| r.build)`）**を返す。`updater` はリリース一覧をチャンネル不問で `found` に保持し、選ぶのは表示時の現在チャンネルで行うのでチャンネルを切り替えても再取得せず即座に変わる（再確認間隔 `RECHECK` は 6 時間）。
- **確認・更新できるビルドの条件**: `updater` の `enabled` フィーチャー（nyaw の `updater` 経由）かつ配布物からの起動（`Feed::installed()` が `Some`）。Windows は配布物判別をせず `enabled` があれば確認対象。`supported(cx)` が真のビルドだけが更新確認を行い、偽なら取得元が無くダッシュボードの定期確認を始めず、設定画面・設定検索にも更新チャンネル・自動アップデート・確認ボタンを出さず、`check_now` と `--update` は「このビルドは更新に対応していない」旨のエラーにする。**画面の出し入れは Cargo フィーチャー名ではなく `supported` や `notify_only` の判定関数で行う**。
- **通知のみのビルド（`notify_only`）**: Linux の `tar.gz`・`deb`・`rpm`・`pkg.tar.zst` は新しいリリースの確認だけ行い、ダウンロードも適用もしない（パッケージマネージャーや再梱包者と管理が食い違うため。ただし公式リポジトリを持たないので `apt upgrade` 等では気付けず通知は残す）。`download` は何もせず戻り、設定画面ではダウンロードボタンの代わりにリリースページを開くボタン（`design::link::open` 経由）を出し、「自動アップデート」の項目は画面にも設定検索にも出さず、`--update` はリリースページ URL を含むエラーにする。
- **更新の適用と再起動**: サイズと SHA-256 をダウンロード時と適用直前に照合し、適用前に対象ビルドの中断記録を残して失敗・次回起動時に処理する。インストーラーの呼び出しや `update::install` は別スレッド。再起動はダッシュボードや完了通知のボタンから設定のアップデート画面を開き、ユーザーの操作で `after_apps_quit`（起動中アプリの終了確認）と `relaunch` を経由する（設定リセットの再起動と共用し、更新用の 1 回限りの起動オプションは次回に引き継がない）。単体テストは通信先に `update::fake`（ループバックの模擬 GitHub）を使い、フィーチャーの有無や OS に依らず状態遷移を検証できるようにする。

## 4. CalVer・タグ検証・ビルド番号注釈・ブランチ進行

- **版形式**: `apps/nyaw/Cargo.toml` の `[workspace.package]` `version` が正本（`YYYY.MINOR.MICRO[-dev.PATCH]`）。`prepare-release.yml` の入力検証は `^[0-9]{4}\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+\.[0-9]+)?$`（年は 4 桁、ラベルは英数字のみで `.番号` 付き）。`release.yml` のタグ検査は `^v?[0-9]{4}\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+\.[0-9]+)?$` とし、**パッケージの Cargo `version` がタグ（`v` を外したもの）全体または `base`（ラベル部分を外した CalVer 部分）のどちらかと一致する**ことを `cargo metadata` の全パッケージで確かめる。チャネル名の英数字制限は deb/rpm/pacman の版数に非 ASCII や `-`（区切り）を入れられないためで、nfpm は壊れた版数でもエラーにせず作ってしまうので先に拒否する。Linux のパッケージ版表記は deb/rpm で `2026.0.4~beta.1`、pacman で `2026.0.4beta.1`（正式版より古い扱い）となり、`patch` のような正式版より後に出すチャネルもパッケージマネージャー上は正式版より古いので手動入れ直しにはダウングレード指定が要る（アプリの更新はビルド番号で判断するためこの影響を受けない）。
- **`prepare-release.yml` の流れ**: `main` 上で `workflow_dispatch` で実行。`-dev.<番号>` を指定した場合はリリースを出さず `chore: start <版>` の PR を作って **即座に rebase 自動マージ**（ブランチ削除）して main の版だけを進める。正式版・通常プレリリースなら `release/v<版>` ブランチと `chore(release): <版>` の PR を作り、`gh workflow run release.yml --ref release/v<版>` で先行ビルド・テストを起動する（PR 本文に Release 実行へのリンクと変更履歴を載せ、リリース PR の間は `ci.yml`・`linux.yml`・`windows.yml` が省かれる旨を書く）。既存タグ・ブランチの重複や現在と同じ版はエラー。`cargo update --workspace` でロックも更新する。
- **先行ビルドの再利用**: `release.yml` はリリース PR ブランチで配布物のビルドとテストを並行して行い、マージ後は **同じコミット・ツリーの内容であれば** 再ビルド・再テストせずその成果物（バージョン入りのアーティファクト名なので別版のものは選ばれない）を添付して公開する。公開は全形式（Windows インストーラー・AppImage・zsync 索引・tar.gz・deb・rpm・pkg.tar.zst）が揃ったときだけ行う。`release.yml` の `paths` は `apps/nyaw/`・`assets/`・`.github/workflows/release.yml` と Markdown の扱いを揃えている（`changes.sh` の規則を変えたらここも確認）。
- **ビルド番号注釈**: リリース作成・更新の後、末尾の既存注釈行（`<!-- nyaw-build: ... -->`）を一度削除してから `<!-- nyaw-build: $build -->`（`build=$(git rev-list --count HEAD)`）をリリースノート末尾に付け直す（複数行残らないように冪等にする）。アプリの `notes_build` と Web の `releases.ts` の `buildOf` はこの HTML コメントを読む。
- **タグ発行の後の main 版進行**: `push`（タグ）での公開後は `prepare-release.yml` を `-dev.0` 付きの次版で自動起動する（タグが `-beta.1` 等のプレリリースならそのベースの `2026.0.3-dev.0`、正式版 `2026.0.3` なら MICRO を 1 増やした `2026.0.4-dev.0`）。
- **`stable` と `nightly` ブランチ**: 公開の最後に更新する。条件は **`git merge-base --is-ancestor "$GITHUB_SHA" origin/main` で `main` の祖先であること**（`main` にないコミットから発行した版では進めず `notice` を出して終了）。安定版（タグに `-` が無い）なら `stable` と `nightly` の両方、プレリリース（`-` あり）なら `nightly` だけを進める（`branches=(stable nightly)` か `branches=(nightly)`）。更新は `gh api -X PATCH ... -f sha=...` で **`force` を付けない早送りのみ**（初回は作成。古い版の再実行でブランチを戻さない）。書き込みはルールセットで bot に限定されている。

## 5. 配布形式とアセット名の契約（変えたら関係箇所をすべて合わせる）

- **アセットのファイル名の末尾は形式判別の鍵**: Windows は `<id>-<版>-setup.exe`、Linux は `nyaw-<版>-x86_64.AppImage`・`.tar.gz`・`-amd64.deb`・`-x86_64.rpm`・`-x86_64.pkg.tar.zst`（正確な接尾辞は `libpanther/subsystems/update/src/package.rs` の `Package::suffix` で確認）。**`release.yml` の公開ファイル名を変えたら、`update::Package` の `suffix`・`installer/linux.sh` の命名・スモークテスト・`apps/web/src/download/releases.ts` の `windowsInstaller` と `LINUX_PACKAGES` も一緒に合わせる**（Web は `-setup.exe` で Windows を見分ける）。
- **`update-info` と AppImage 更新情報の書式の違いに注意**:
  - AppImage はランタイムの `.upd_info` セクションに `gh-releases-zsync|<owner>|<repo>|<channel>|<id>-*-x86_64.AppImage.zsync` を埋め込み、差分更新索引の `.AppImage.zsync` をリリースに添付する。実行時の範囲は安定版 `latest`・プレリリース `latest-all`（ただしアプリが選ぶリリースは設定の更新チャンネルで決まる）。
  - 他の Linux 形式（tar.gz・deb・rpm・pacman）は実行ファイルの隣に `update-info` という 1 行ファイル（`gh-releases|<owner>|<repo>|<channel>|<アセットパターン>`）を置く（`UpdateInfo` と同じ `|` 区切りだが 4 項目目の名前は `gh-releases-zsync` ではなく `gh-releases`）。配置先は `/usr/lib/nyaw/` 等でパッケージごとの約束に従う。
- **Linux パッケージの制約**: AppImage と tar.gz は最も古い対象（Debian 12、glibc 2.36）でビルドする（新しい glibc で作ると古い環境で起動しない。rpm は Fedora、pacman は Arch で形式別コンテナ）。PipeWire バインディング用に `bookworm-backports` の開発パッケージを使うが実行時は標準 PipeWire を使う。実行ファイルの隣に同梱する共有ライブラリは **Steam Audio（`libphonon.so`）だけ**で、Vulkan ローダー・EGL・ALSA・PipeWire・X11/Wayland ライブラリは実行環境のものを使い依存関係として宣言する（`readelf` 等に出ない実行時ロードのものも `nfpm.yaml` の依存に入れる）。AppImage は静的 type2-runtime で `libfuse2` 不要（マウントには FUSE が要る）。`AppRun` は実行ファイルへのシンボリックリンクで、`LD_LIBRARY_PATH` を外へ設定すると子プロセスへ漏れるので設定しない。
- **外部登録パスと更新範囲**: AppImage はマウント先パスが起動ごとに変わるので自動起動など外部に登録するパスは `os::launch_path()` から取る（マウント内のバイナリパスを直接登録しない）。Linux で自分を置き換えるのは AppImage だけで、他の形式は通知のみ。AppImage をそのまま再梱包すると更新機能が残るため再梱包には他形式を使い、リポジトリ用に再梱包する際に `update-info` を外すと更新通知も出なくなることを理解して扱う。type2-runtime と nfpm はバージョンと SHA-256 を `installer/linux.sh` で固定する。`installer/linux.sh` 等を変えたら該当形式の `installer/smoke.sh`（各形式を導入して VR ランタイムなしでの終了、仮想ディスプレイでのエミュレーター動作と panic なし、Steam Audio 読み込み、更新機能の有無を確認する）と `installer/smoke.ps1` を意識して確認対象を報告する。
