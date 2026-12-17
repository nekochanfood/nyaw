# libpanther/subsystems/ime

層: 1 Subsystems

アプリの中の入力欄に打った文字を変換する（IME）。OS の IME の設定や、ほかのアプリへの入力には関わらない。OS へ送る打鍵は `desktop` が扱う。

変換エンジンは OS ごとに異なる。違いは `Backend` トレイトの実装に閉じ込め、上位層は OS を問わず同じ API を使う。

| OS | 変換エンジン | 実装 |
| --- | --- | --- |
| Linux | 利用者がインストールした fcitx5 と、その変換エンジン（日本語、中国語、韓国語、ベトナム語、インドの諸言語など。種類は限定しない） | `src/linux.rs` |
| Windows | 同梱の mozc（日本語）、Rime（中国語）、libhangul（韓国語） | `src/windows.rs`、`src/windows/`、`mozc/`、`engines/` |

## API の使い方

操作は `Command` としてワーカーへ送り、結果は `Event` で受け取る。呼び出し側は待たない。上位層は、カーネルの `Request::Ime` と `Kernel::take_ime_events` を通して使う。

1. `Command::List` を送ると、使えるエンジンが `Event::Engines` で届く。エンジンを起動できなければ空になる。
2. 入力欄を選んだときに `Command::Begin` を送る。`session` には入力欄を移るたびに新しい番号を付け、届いた `Update::session` が今の番号と違う結果は捨てる。
3. 打鍵を `Command::Key` で送る。`Update::commit` を入力欄へ入れてから、`Update::unused` の番号の打鍵を自分で処理する。この順に処理すれば、打った順が入れ替わらない。1 回の打鍵で両方が届くことがある（ハングルの Enter など）。
4. `Update::state` を表示する。変換中の文字列は入力欄にはまだ入っていない。変換中は、`serial` の無い `Update` が依頼とは別に届くことがある。Meltype のように、打ち終わった後も変換を進めるエンジンがあるためである。
5. 入力欄を離れるときに `Command::End` を送る。変換中の文字列は捨てるため、残す場合は、呼び出し側が入力欄へ入れる。先に送った打鍵の結果は、`End` を送った後にも届く。`Update::serial` で、どの打鍵まで結果が届いたかが分かる。

`Command::Forget` は、アプリの設定の保存先にある学習の内容を消す。エンジンを終了してから消すため、続けて変換するには `Begin` を送り直す。消せなければ `Event::ForgetFailed` が届く。Linux には、学習の保存先をエンジン自身が決め、デスクトップと共有するもの（mozc、Anthy、Meltype など）があり、その内容は消さない。

打鍵は、修飾キーを反映した keysym（`keysym` モジュール）で表す。物理キーの番号は含めない。フリック入力のような、キーの並びを持たない入力からも使えるようにするためである。

候補は先頭から順に並び、`State::more` が真なら `Command::More` で続きを読み足せる。エンジンのページの区切りは、上位層には見せない。

## エンジンの起動と異常

- エンジンは、`List` か `Begin` を初めて送ったときに起動し、`Ime` をドロップすると終了する。ドロップは、エンジンが辞書を書き出し終えるまで 3 秒を上限に待つ。
- エンジンが落ちるか応答しなくなると、変換中の文字列をそのまま確定し、以後の打鍵を `unused` で返す。次の `Begin` で起動し直す。打鍵のたびに起動し直すと、落ち続けるエンジンで入力が止まるためである。

## Linux（fcitx5）

- **専用の fcitx5**: デスクトップの fcitx5 には接続しない。fcitx5 は変換エンジンの選択を入力欄の間で共有するため、接続するとほかのアプリの入力が変わる。専用の `dbus-daemon` と fcitx5 を起動し、その D-Bus だけで話す。`fcitx5` か `dbus-daemon` が無ければ、エンジンの一覧は空になる。
- **設定と辞書**: アプリの設定の保存先の `ime/fcitx5` に置く（`FCITX_CONFIG_HOME`、`FCITX_DATA_HOME`）。デスクトップの fcitx5 と同じ辞書を使うと、後に終了した方の内容で上書きされるためである。mozc、Anthy、Meltype などは例外で、エンジン自身がホームフォルダーに辞書を持ち、デスクトップと共有する。Rime の設定と辞書は共有しない（`ime/fcitx5/data/rime` に置く）。
- **アドオン**: 表示と、ほかのアプリの入力を受け付けるものを無効にする。`cloudpinyin` も、打った字を外部のサーバーへ送るため無効にする。
- **結果の順序**: 候補の表示は、打鍵の返答の後にシグナルで届く。打鍵の後に何もしないメソッドを呼び、その返答までに届いたメッセージを受信した順に処理して、1 回の打鍵の結果を揃える。
- **候補の選択**: mozc は候補を選んでも変換中のままにするため、文節が 1 つなら続けて Enter を送って確定する。文節が複数なら、残りの文節を選べるように変換中のままにする。
- **後から変わる結果**: 変換中は 50 ミリ秒ごとに、届いているシグナルを受け取る（`Backend::poll`）。
- **初回の準備**: Rime は、初めて使うときに辞書を作り終えるまで（VM では約 10 秒）打鍵を使わない。その間の打鍵は、変換せずに入力欄へ入る。
- **libthai**: 打鍵を物理キーの番号で受け取るため使えない。打鍵は変換されずに入力欄へ入る。タイ語は、OS のタイ語の配列のキーボードで打てる。
- **終了**: fcitx5 には、辞書を書き出せるように SIGTERM を送って 2 秒まで待つ。アプリが落ちたときは、カーネルが両方のプロセスを終了させる（`PR_SET_PDEATHSIG`）。

## Windows（同梱のエンジン）

OS の IME の仕組み（TSF）と、利用者がインストールした IME は使わない。エンジンを子プロセスで動かし、標準入出力で話す。ほかのアプリのフォーカスや入力に影響せず、エンジンが落ちてもアプリは動き続ける。

| プロセス | エンジン | ソース | 通信の実装 |
| --- | --- | --- | --- |
| `panther-mozc.exe` | mozc | `mozc/` | `src/windows/mozc.rs` |
| `panther-ime/panther-ime.exe` | Rime、libhangul | `engines/` | `src/windows/panther.rs` |

- **起動**: 使うエンジンのプロセスだけを、初めての `Begin` で起動する。`Engines`（`src/windows.rs`）がエンジンの ID からプロセスを選ぶ。実行ファイルが無いエンジンは、一覧に出ない。
- **通信**: 依頼を 1 つ送り、応答を 1 つ受け取る。どちらも先頭に 4 バイトの長さ（リトルエンディアン）が付く。
- **学習**: アプリの設定の保存先の `ime/mozc` と `ime/panther` に置く。利用者がインストールした IME とは共有しない。
- **終了**: 標準入力を閉じると、エンジンは学習した内容を書き出して終了する。アプリが落ちたときも標準入力が閉じるため、プロセスは残らない。
- **ビルド**: 手元では `cargo build` が作る（`build.rs`）。結果はソースのディレクトリの内容ごとに `%LOCALAPPDATA%` に保持し、どのワークツリーからも使う。作れなければ警告を出して `cargo build` を続ける。

### エンジンの追加

C か C++ のライブラリなら、`panther-ime.exe` に足す。

1. `engines/main.cc` に `Engine` の実装を足し、`Engines::Begin` で選べるようにする。
2. `engines/build.rs` に、配布物の URL とハッシュ、ビルドの手順を足す。
3. `src/windows/panther.rs` の `ENGINES` に、ID、名前、言語を足す。
4. `engines/THIRDPARTY.txt` に使用許諾を足す。

Rime の入力方式を足すだけなら、`engines/default.custom.yaml`、`engines/build.rs` の `DATA`、`ENGINES` を変える。

### Rime と libhangul

- **Rime**: 配布されている `rime.dll` を使う。辞書は `cargo build` のときに作って同梱する。利用者の PC で作ると、初めて使うときに待たせるためである。`Begin` のたびに Rime のセッションを作り直し、候補はページに分けずに返す。
- **libhangul**: 2 ボル式で、1 音節ずつ組み立てる。漢字の候補は、漢字キーか F9 を押したときだけ出す。使わない打鍵を返す前に、組み立て中の音節を確定する。
- **文字コード**: どちらのライブラリも、ファイルの場所を `char` の文字列で受け取る。日本語などを含む場所でも動くように、マニフェストで ANSI の文字コードを UTF-8 にする。
- **ログ**: Rime のログはファイルに書かない。打った字を残さないためである。
- **省略**: `PANTHER_SKIP_IME=1` を指定すると、`cargo build` では作らない。

### mozc

- **実行ファイル**: mozc は Bazel でしかビルドできないため、`panther-ime.exe` とは分ける。
- **通信**: mozc の `commands.proto` の `Input` を送り、`Output` を受け取る。使う項目が少ないため、protobuf は自分で読み書きする。
- **入力の開始**: `Begin` のたびに mozc のセッションを作り直す。前の入力欄の文脈と、無変換キーなどで替えた文字の種類を残さないためである。
- **候補の選択**: 対象の文節までを確定する。後ろに文節が残れば、続けて変換できる。候補に番号を表示しないため、数字のキーで選ぶ機能は切る。
- **ビルド**: 手元では `cargo build` が、CI では `.github/workflows/mozc.yml` が、`mozc/build.sh` でソースからビルドする。
  - 手元（`build.rs`）では、初回だけ 10〜20 分かかる。Visual Studio 2022 の C++ と ATL、Git for Windows が要る。Bazel と Python はスクリプトが取得する。
  - `PANTHER_SKIP_MOZC=1` を指定すると、`cargo build` ではビルドしない。CI では必ず指定する。
  - CI は結果をキャッシュし、インストーラーに含める。
  - mozc の版を上げるときは、`mozc/build.sh` の版とコミットを変える。
- **ライセンス**: mozc、辞書、静的にリンクしたライブラリの使用許諾を `panther-mozc-THIRDPARTY.html` として添付する。

## テスト

- `cargo test -p ime` は、偽のエンジンでワーカーの動作（打鍵の順序、落ちたときの扱い）を検証する。
- `cargo test -p ime -- --ignored --test-threads=1` は、実際のエンジンで変換する。
  - Windows では、`panther-mozc.exe` と `panther-ime/` をテストの実行ファイルの親のどれか（`target/debug` など）に置く。`cargo build` が作れば、そこにある。`windows.yml` でも実行する。
  - Linux では、`fcitx5-mozc`、`fcitx5-chinese-addons`、`fcitx5-chewing`、`fcitx5-hangul` が要る。設定は一時フォルダーに置くが、mozc などの学習はデスクトップと共有する。学習の影響を避けるには、`HOME` を一時フォルダーにして実行する。
  - `engines_of_many_languages_convert` は、入っているエンジンだけを確かめる。対象には、上のほかに `fcitx5-rime`、`fcitx5-table-extra`、`fcitx5-table-other`、`fcitx5-anthy`、`fcitx5-kkc`、`fcitx5-skk`、`fcitx5-unikey`、`fcitx5-m17n`、`fcitx5-sayura`、Meltype がある。
