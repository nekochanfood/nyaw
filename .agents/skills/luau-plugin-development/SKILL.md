---
name: luau-plugin-development
description: Luau プラグイン（init.luau、plugin.toml、worker の .luau、テーマや文字盤プラグイン）の作成・修正・レビュー、またはホスト側のプラグイン API（nyaw.*、描画木、権限、許可、キルスイッチ）の追加・変更を行うときに必ず使う。「プラグインを作って」「init.luau を直して」「plugin.toml」「Luau の API を追加」「nyaw.d.luau」「プラグインの権限・許可」「render の中で副作用」「プラグインが動かない」「文字盤をプラグインで作って」「同梱プラグイン」などの依頼や、`crates/plugins`・`plugins/examples`・`plugins/extras`・`plugins/tests` を触る作業で使う。プラグインで実現できないか検討すべき新機能の相談でも使う。
---

# luau-plugin-development

プラグインの実行モデル・権限・許可・ライフサイクル・ホスト拡張の規則を定める。以下のパスはリポジトリルートを基準とし、Luau の実行ディレクトリは特記がなければ `apps/nyaw/` である。

## 最初に読む正本

- `apps/nyaw/crates/plugins/AGENTS.md`（実行モデル・権限・描画木・操作・通信・許可・ファイル構成・検証の正本）
- 型定義の実物: `apps/nyaw/plugins/nyaw.d.luau`（`nyaw.d.luau` はプラグイン作者と MIT で共有する契約ファイル）
- 実例: `apps/nyaw/plugins/examples/counter/init.luau`（`nyaw.page` と `nyaw.ui` の DSL の実物の形）

## 1. 設計の第一歩：プラグイン優先と汎用 API

- 新しい利用者向け機能は、まず**プラグインとして実現できるか**検討する。本体（Rust）側にはアプリ全体に効く汎用の仕組み・上限の緩和・公開 API を用意し、特定の機能や特定のプラグインのために Rust で専用画面・専用 API・テーマ ID 分岐を作り込まない。
- 本体 API を拡張するときは「特定プラグイン専用の関数名・引数」ではなく、他のプラグインにも使える一般の機能へ分解する。両手の枠・HUD の面の形と追従・パネル管理などの共通の仕組みは nyaw の部品としてホスト側が持ち、プラグインには内容や操作の意図を渡させる（プラグイン側に空間の枠や追従ロジックを再実装させない）。
- ホストの共通状態（例: 再生中メディアの位置や選択状態など）をプラグインに通知する API は、**変化したときだけでなく、読み込み・購読・適用の直後にもすでに確定している現在値を通知する**（`nyaw.media.on_change` が読み込み直後にも呼ばれるのと同じ考え方）。起動約 1 秒後にプラグインが読み込まれたときに初期値が届かない不具合を防ぐ。

## 2. パッケージ構成と `plugin.toml`

- 構成はフォルダーか `.nyawplugin`（zip パッケージ）。`plugin.toml` に `id`・`name`・`version`・`api = 1`・`permissions` を書く。`init.luau` が実行されるコード（コードを持たないテーマ専用などのプラグインは無くてもよい）。任意で `locales/<言語>.toml` や `key_sounds/<ID>/` を置ける。
- **`require` は無い**。モジュール分割に Lua の `require` を使わない。通常のロジックは `init.luau` に書き、別スレッドの計算だけは worker 用の別 `.luau` ファイル（`init.luau` とは別の、**関数を返す `.luau` ファイル**）を置いて `nyaw.worker.run` からパスで呼ぶ。
- 実行はバイトコードを拒否する（ソーステキストのみ、`ChunkMode::Text`）。`io` や `os.execute` は標準ライブラリに存在せず、`Lua::sandbox(true)` でグローバルとライブラリは読み取り専用、ファイルシステムを読む既定の `require` も外してある。パッケージ読み込み時は zip を展開せずメモリーで読み、`..`・絶対パス・リンクを拒否して合計サイズを `SIZE_LIMIT` で制限する。
- `id` の決まり: 逆ドメイン形式でドット区切り **3 部分以上**、各部分は英小文字・数字・ハイフンのみ（各部分の先頭と末尾にハイフンを置かない）、全体 128 バイト以内。Windows のファイル名を考慮して大文字は使わない。
  - `net.chanfoo.nyaw` とその配下は同梱プラグイン専用の予約名前空間。ただし同梱しない例（`net.chanfoo.nyaw.example.*`）とテスト用（`net.chanfoo.nyaw.test.*`）は例外として使える（`manifest::SAMPLES`）。利用者の外部プラグイン例に `net.chanfoo.nyaw.foo` を付けない。
- 権限（`permissions`）:
  - 宣言できるのは `PERMISSIONS` にある名前だけ（現状は `media`（`nyaw.media` と `ui.image` の `media:` 画像）と `capture`（`nyaw.frame`））と、`connect` や `[oscquery]` から自動生成される権限。知らない権限名を書くとマニフェストの読み込み自体に失敗する。
  - 通信先は `plugin.toml` の `connect` に**オリジンのみ**（例: `"https://api.example.com"`, `"ws://localhost:4455"`）を書く。パスを含む URL や任意ホストのワイルドカードは書かない。読み込み時にオリジンへ正規化され、`connect:<オリジン>` という権限が `permissions` に加わるため、利用者の許可画面に接続先が出て、オリジンが増えると再許可が必要になる。
  - `[oscquery]` を書いたプラグインには `oscquery` 権限と `send` のサービス名ごとの `oscquery:<名前>`（末尾のみ `*` 可）が権限として加わる。
  - 宣言した権限のある API だけが VM の `nyaw` テーブルに公開される。権限が無い API を使うコードは存在しない関数を呼んで実行時エラーになる。

## 3. 実行モデル・上限・`render` の副作用禁止

VM はプラグインごとに 1 つ作られ、メインスレッドで動く。`render` は GPUI の `render` の中から同期で呼ばれる。主な上限と超過時の挙動は正本の表どおり:

- 読み込み（`init.luau` 実行）: 200ms（`LOAD_BUDGET`）で読み込み失敗。呼び出し 1 回（`render`・ハンドラ・タイマー）: 50ms（`CALL_BUDGET`）でプラグイン停止。4ms（`SLOW_CALL`）を超えた呼び出しは止めず記録に残す。
- メモリー: 128 MiB（`MEMORY_LIMIT`）。JIT はメインスレッドの VM では無効。ヒープが大きいと GC・破棄がメインスレッドを止めるため、重い処理は worker に逃がす。
- エラーや上限超過で止まったプラグインは VM を捨て、ファイルと行を含む理由をページに表示する。自動読み直しは 2 秒・10 秒・60 秒後で、10 分に 4 回止まったら諦める（`Dev` プラグインは作者がエラーを読めるよう自動再開しない）。

**`render` の中では状態変更や副作用の要求を一切行わない**。`render` は何度でも再実行されるためである。ただし区別が要るのは、部品のテーブルにインラインで書いた `on_press = function() ... end` や `on_change = function(v) ... end` の**クロージャの本体は `render` の実行時には走らず、後のイベント発生時に走る**こと。実例の `counter` もボタンを `render` 内で作りながら `on_press` の中で `count` を変えている。これらのハンドラ内の状態変更や許可された操作は正当なので、`render` のトップレベルで即座に実行される副作用と混同しない。

- `render` 中に禁止・失敗するもの:
  - 状態・設定系: `nyaw.storage.set` や `nyaw.bar.visible` は `render` 中に呼ぶとエラーになる（変更後の保存や再描画は呼び出し終了後のホスト処理で行う）。`render` が状態を変えると描画のたびに状態が変わる無限の書き換えになるため、状態は外のハンドラで変更し、`render` は現在値を読んで部品の木を組み立てるだけにする。
  - 要求キュー系（`actions.rs` の `State::push` 経由の API）: `render` 中や読み込み中（`init.luau`）の呼び出しをエラーにする。1 回の呼び出しで積める要求は 16 件（`MAX_ACTIONS`）までで、関数がエラーで終わったときに積んだ要求は実行しない。要求はキューに積み、**呼び終えてからホストの `dispatch` が実行する**。
  - その他: `nyaw.worker.run` は `render` 内から頼めない。`nyaw.http.request` の `render` 内の要求は送らない。`nyaw.media` の操作（再生・シーク等）は `render`・タイマー・読み込み・`nyaw.media.on_change` の中からの操作要求は捨てられる。
- **利用者の押下ハンドラ内でのみ呼べる操作**（他で呼ぶとエラー）: 次の 5 つは利用者がボタンなどを押したときのハンドラ内だけで頼める。
  `nyaw.hud.open`、`nyaw.frame.start`、`nyaw.dashboard.hide`、`nyaw.clipboard.copy`、`nyaw.open_url`
  逆に、閉じる・やめる・音を鳴らす（`nyaw.sound.play`）は worker 結果のコールバック等からも頼める。
- `nyaw.bar.visible` の意味: `true` は固定していなくてもバーの固定アイテムの前に出し、`false` は固定していても出さず、`nil` は通常の固定設定に従う。ページを開かず処理だけ走らせるバーのボタンは `nyaw.bar.button` で登録し、押下は `press` ハンドラで受ける。

## 4. 別スレッド計算（`nyaw.worker`）と残す値（`nyaw.storage`）

- **`nyaw.worker.run(file, input, callback)`** の引数は 3 つ: worker の `.luau` ファイルのパス（`init.luau` 以外）、入力値、結果を受け取る `callback`。指定した `.luau` ファイルは**関数を `return` するファイル**で、その関数が別スレッドの VM で `input` を受け取って実行される。
  - worker の VM は外の nyaw API に触れられない（だから `permissions` は要らない）。worker の中から `nyaw.*` のホスト機能を呼ぼうとしない。結果は `callback` 経由で受け取り、UI の状態更新はホスト側のスレッド処理として行う。
  - `nyaw.worker.cancel` で中止でき、読み直し・停止・`freeze` でも実行中の計算に割り込んで打ち切られる。大きい画像（`frame::Image`）はメイン VM に複製せず参照で渡し、worker VM 内で `{ width, height, pixels }` として受け取る。
- `nyaw.storage` は文字列のキー・値を残す（`get`/`set`）。キーは 1〜128 バイト、キーと値を合わせて 64 KiB まで。保存先は `os::config_dir()/plugin-data/<ID>.json` で、読み書きは別スレッド（`storage.rs` と `save.rs`）が行う。プラグインのコードや `init.luau` から直接ファイルを開かない。
  - 保存は「未書き込みの最新の頼みだけを 1 つずつ書く」方式なので、連続した `set` でも古い要求が新しい値を上書きしない。書き込みに失敗したときはホストが最大 5 回まで書き直す（関数がエラーで止まった後も値を持っているため）。
  - **読めなかった保存ファイルを空の初期値で上書きしない**: 起動時に `plugin-data/<ID>.json` が読めない・壊れている場合は、その起動の間は書き込みを行わない（ホスト側の `storage` 実装や読み込み経路を触るときもこのルールを壊さない）。

## 5. 描画木（`nyaw.ui`）のルール

Luau の構文と型の書き方に注意する。**Luau の式中の条件式 `if cond then a else b` にも末尾の `end` が必要**（`copy_status = if ok then "..." else "..." end` の形。末尾の `end` を書き忘れると、直後の `end)` や `end,` が `if` 式の終端に使われて外側の `function` ブロックが閉じず、`init.luau` 全体の構文エラーになる）。書き換えた後は関数・`if`・ループの `end` の対応が崩れていないか確認する（`luau-lsp` が使える環境では `luau-lsp analyze` でも構文エラーを検出できる）。

Luau の型注釈は実行時に効かないため、部品の種類・属性・値の検査はホストの `tree.rs` が行う。`ui` 関数の実際の引数形式は `plugins/examples/counter/init.luau` に従う（例: `ui.text("...", { color = ... })`、`ui.column({ gap = "lg", ...子部品 })`、`ui.button({ id = ..., label = ..., icon = ..., variant = ..., on_press = function() ... end })`）。

- **色はテーマの役割名だけ**を指定できる（例: `color = "accent_solid"`、`"neutral_text_low"` 等。実在する役割名は `tokens.json` や `tree.rs`・既存例で確認する）。`#rrggbb` などの生の色値は受け付けない。唯一の例外は文字盤の図形（`Ink` 等、文字盤でだけ使える図形）で `#rrggbb` や 2 色の混色を許す場合で、文字盤の背景はテーマに関係なく黒にする。通常のページ・パネルの文字やボタンに生色値を使わない。
- **アイコンは `tree::ICONS` にある名前だけ**（例: `"plus"`, `"timer"`）。`design` はソース上で参照された `icons::*` しかバイナリに埋め込まないため、未登録の名前を使うと描画検査に落ちる。新しいアイコンを許す変更は `tree::ICONS` と `nyaw.d.luau` の両方に関係する。
- **ID**: 操作できる部品（ボタン・スイッチ・スライダー・入力欄・進み具合）は **`id` が必須**で、`debug_selector` に使われる。文字（`ui.text`）の `id` は任意。ページのルートやカラムに `id` を付けるだけでなく、必ず操作部品のテーブル属性に `id` を入れる。
- 上限: 部品は 2000 個まで、入れ子は 32 段まで。`ui.path`・`ui.pixels` の図形点は 1 つの木に 20000 個まで。大きさは px 指定で 4096 まで。余白を取らない全画面重ねには一番外を `ui.layers` にする。
- 入力欄 `ui.input`: 値はプラグインが保持し、`on_change` に届いた新しい値で `value` を更新して描き直す。値は 1024 バイトまで、`secret` で伏字、`on_submit` で Enter を処理する。
- 画像 `ui.image` やボタンの `image` に出せるのは nyaw が持つ名前付き画像（`media:art`・`media:backdrop`・`media:app-icon`）だけで、`media` 権限があるページにだけ渡される。プラグインが任意のファイルパスや URL を画像に渡すことはできない（拡張しない限り）。

## 6. 通信とホスト側 Rust API を拡張するときの安全規則

詳細なチェックリストは `references/host-extension-checklist.md` を読む。特に次の 4 点を外さない。

1. **権限制限とオリジン検証**: 新しい `nyaw.*` の機能を足すときは、必要な権限があるプラグインにだけテーブルに公開し（`vm.rs` の `permissions` による分岐や各モジュールの `install(self, &nyaw, permissions)` と同じ形）、呼び出し時にも権限を確認する。通信系は `plugin.toml` の `connect` にあるオリジン以外へのアクセスと `Host` ヘッダーの改ざんを拒否し、`connect` に書いたホスト名が loopback や LAN を指すときは `localhost`・IP リテラル・明示的な LAN 名など許された指定形かを `net` のルールに合わせる（`net` は本文 1 MiB・15 秒・リダイレクト非追従を強制する）。
2. **型定義とテストの同期**: API や関数名を足したら **`apps/nyaw/plugins/nyaw.d.luau`** に必ず定義を追加する。テスト `the_type_definitions_cover_the_api` は VM の `nyaw` テーブル上のトップレベルのフィールド名とその直下のテーブルのフィールド名を集め、それぞれについて `"\t{name}:"` という行（タブ 1 つ + フィールド名 + `:`）が `nyaw.d.luau` に含まれるかを検査する。つまりネストした `nyaw.foo.bar` を作るときは `foo` も `bar` もそれぞれタブ 1 つで始まる行に書く必要がある点に注意する（既存の `clipboard:` のブロック形式を見本にする）。アイコンを `tree::ICONS` に足したときも `nyaw.d.luau` に `"<icon>"` の形で含める。
3. **`freeze` キルスイッチの確認漏れ**: `plugins::freeze()` はプロセス全体を不可逆に凍結する（管理者/root 権限での起動時に `main.rs` がプラグインへ触れる前に呼ぶ安全装置）。既存の確認箇所は VM 作成（`Vm::start`）、Luau 実行（`with_budget`・worker・割り込み）、ファイル読み込み（`read`/`read_bytes`）、一覧反映（`apply_scan` — テーマと書体も含む）、許可（`enable`）、通信（`may_connect`）。**プラグインのコードを動かす新しい経路、プラグインのファイルを読む新しい経路、通信を開始する新しい経路を追加したら、必ずそこでも凍結印（`freeze::frozen()`）を確認する**。呼び出し側の 1 か所だけで止めると新しい入口から漏れるため。
4. **実行・破棄と描画スレッド**: 新しい `Action` を足す場合はキュー（`actions.rs` の `push`）を通すことで `render`・`loading` 中の禁止、`press` 要否（`press: bool` 引数）、`MAX_ACTIONS` 上限の検査を共通化できる。スキーマを変えずに済むか、追加した場合も既存の権限・許可テストが通るかを確認する。

## 7. 許可（approvals）と有効化・無効化・削除の鉄則

- 許可の保存先は `os::config_dir()` の **`plugin-approvals.toml`（`APPROVALS_FILE`）の `[enabled]`** で、記録内容はプラグイン ID → フォルダー・中身の指紋 `fingerprint`（全ファイルのパスと内容の SHA-256）・権限の組。**`preferences` には置かない**（読み込みの前の起動段階で必要になるため）。旧バージョンが読む `plugins.toml` は許可判定に使わず、戻し互換で読み込まない（旧版に指紋なしの許可を読ませないための分離）。
- 許可は **ID だけではなくフォルダー・指紋・権限の組に紐づく**。同じ ID でも別フォルダーに置かれたもの、中身が書き換えられたもの（指紋不一致）、権限が増えたものは、必ずもう一度利用者の許可を求める。`Target`（ID とフォルダーの組）で対象を特定し、確認ダイアログを出したあとで別フォルダーや別内容にすり替わっていたら操作しない（`plugins::enable(target, permissions, fingerprint, cx)` も見せた権限・指紋と現在を照合する）。
- **許可ファイルが壊れているときの非破壊性**: 起動時に許可ファイルが読めなかった（存在しない場合を除く）場合は**どのプラグインも動かさず、保存でファイルを上書きもしない**。空の許可表を読み込んで起動時に上書き保存すると、利用者の許可記録や拒否の痕跡を消してしまうため。設定フォルダーが分からないときも保存を成功扱いにしない。
- 有効・無効・削除の操作順と副作用:
  - `disable`（無効化）: VM をすぐに捨てる。選ばれている色のテーマ（`design.theme`）がそのプラグインのものなら、明暗が同じ組み込みテーマへ戻す（`forget_theme`）。**フォント（`design.plugin_font`）や打鍵音（`keyboard.key_sound_kind`）は元に戻さない**（エラー停止や読み直しの間もテーマを戻さない）。
  - `remove`（削除）: **VM を捨て → 許可を消して保存が成功するまで確認 → その後でフォルダーを消す**（`os::remove_tree`）。先にフォルダーを消すと、許可が残ったまま同じ ID の別物が置かれたときや保存失敗時に孤児許可が残る。許可の保存に失敗したらフォルダーを消さず、失敗を設定画面の `notices` に出す。消すのはインストール先の直下のフォルダーに限る。許可ファイルへの書き込みは一時ファイルからの置き換え（`os::replace_file`）とロック（`plugins.lock`、`os::locked`）を使い、未保存の変更列（`Pending`）を順に当てて他の nyaw プロセスの取り消しを古い内容で上書きしない。
  - パッケージ（`.nyawplugin`）のインストールで同じ ID があれば名前に関わらず置き換え更新する。ただし**手で置かれた同じ ID のフォルダーは消さず失敗**にする。写す内容は検証時に読んだバイト列を使い、一時ファイルから `os::replace_file` で置き換える（検査後の差し替え防止）。

## 8. 同梱・検証・型検査

- nyaw の同梱プラグインは `apps/nyaw/plugins/extras` に置き、`--bundle-plugins` 指定時だけバイナリに埋め込まれる（`--bundle-plugins="plugins/extras"`）。配布物のワークフローに足した同梱物は `installer/smoke.ps1` / `installer/smoke.sh` の確認にも足す。同梱 ID は `net.chanfoo.nyaw.extras.<種類>`（文字盤・テーマなら `<種類>` は対応する種別）を使う。文字盤プラグインの詳細（`name_key`・`clock_hour`・`awake`・`FACE_SIZE` 等）は `references/watch-face-plugin.md` を参照する。
- **テストで同梱プラグインを読むときは `plugins::load_extras(cx)` を使う**（ビルド時に `--bundle-plugins` を指定したかどうかに関係なく、リポジトリの `plugins/extras` をその場で読み込むため、テスト結果がビルド引数で変わらない）。個別の検証読み込みには `plugins::load_now(dir, source, cx)` がある。一般の同梱ロジックの単体テスト用には `#[cfg(test)]` のテスト用同梱 ID も使われる。
- 実行コマンド（`apps/nyaw` で実行。 Luau の型検査だけ正確に指定）:

```bash
cargo test -p plugins                                   # VM・上限・権限・描画木・許可・型定義網羅テスト等
luau-lsp analyze --definitions=@nyaw=plugins/nyaw.d.luau plugins/examples plugins/tests plugins/extras
cargo run -- --novr --plugins=plugins/examples          # 手元の novr で動作確認（Ctrl 等で終了）
```

  型検査には **`luau-lsp`** を使い、公式の `luau-analyze` は使わない（`--definitions=@nyaw=...` を読めないため）。CI の `luau` ジョブと同じく `--definitions=@nyaw=plugins/nyaw.d.luau` を渡し、対象は `plugins/examples`・`plugins/tests`・`plugins/extras` 配下の `.luau` とする。E2E は `scenarios` の `plugins.rs`（設定画面からの有効化・無効化・削除を novr と VR で検査）。
