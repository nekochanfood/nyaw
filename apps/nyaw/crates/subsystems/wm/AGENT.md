# crates/subsystems/wm

層: 1 Subsystems

Linux のコンポジタごとに違う、ほかのアプリのウィンドウの扱いをまとめる。上の層（desktop など）は、どのコンポジタかを気にせず、同じ関数を呼ぶ。Windows と macOS では何もしない関数になる。

## 提供するもの

- `windows()`: 見えているウィンドウの一覧（手前から順。pid、位置と大きさ、フォーカス）。`window_center`、`drop_point`、`focused` などは、この一覧から求める。
- `focus(pid, wait)`: ウィンドウを前面にしてフォーカスを移す。移るまで頼み直す。
- `chord(chord, hold)`: フォーカスのある所へ、確認画面を出さずにキーの組み合わせを押す（貼り付けの `Ctrl+V`）。
- `Pointer`: 確認画面を出さずに動かす、論理座標のポインタ（左ボタンだけ）。ホストの Wayland のドラッグ＆ドロップを始めるのに使う。
- `Keyboard`: 確認画面を出さずに、フォーカスのある所へキーを送る（VR のキーボード）。
- `Cast`: 確認画面を出さずに取り込む、1 つの出力の PipeWire のストリームと、その出力への入力（画面の配信）。

手段を持たない環境では、関数は `None` や空の一覧を返す。呼び出し側は、今までの手段（XTest や portal）に戻る。

## コンポジタごとの手段

| コンポジタ | 一覧と前面化 | キー | ポインタ | 画面の取り込み |
| --- | --- | --- | --- | --- |
| sway | `swaymsg` | desktop の仮想キーボード | desktop の仮想ポインタ | desktop（`ext-image-copy-capture` など） |
| Hyprland | `hyprctl` | desktop の仮想キーボード | desktop の仮想ポインタ | desktop（`ext-image-copy-capture` など） |
| KWin | D-Bus でスクリプトを注入（`/Scripting`） | `org_kde_kwin_fake_input` | `org_kde_kwin_fake_input` | `zkde_screencast_unstable_v1` |
| GNOME Shell | エージェント（`agents/gnome` の拡張） | エージェント（`Keyboard` は Mutter の RemoteDesktop） | エージェント | Mutter の ScreenCast と RemoteDesktop |

GNOME の Wayland は、ほかのウィンドウを知る手段も、入力を送る手段も、確認画面なしではクライアントに与えない。そこで、Shell の中で動く拡張（エージェント）が、D-Bus の契約 `agents/interface.xml` を公開する。拡張は Flatpak のサンドボックスからの呼び出しを断る。同じ利用者のプロセスは Mutter の RemoteDesktop を確認なしで使えるので、拡張が新しい権限を与えることはない。画面の取り込みと `Keyboard` は、その Mutter の D-Bus（`src/linux/mutter.rs`）を直接使うので、エージェントは要らない。

### エージェントの導入（`wm::agent`）

拡張のファイル（`agents/gnome/extension.js`、`metadata.json`、`agents/interface.xml`）は nyaw のバイナリに埋め込み、`install()` が利用者の拡張のディレクトリ（`$XDG_DATA_HOME/gnome-shell/extensions/nyaw-agent@nekochanfood.github.io/`）へ置く。root が要らないので、AppImage、tar.gz、deb、rpm、pkg.tar.zst のどれでも同じ手順になる。埋め込むので、nyaw と拡張の版は食い違わず、拡張の zip をリリースに含める必要もない。

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:5238860f68024bea14d45a5cb5c85a2f745d4e6eee9be0252a967220617e1233 -->

- `state()`: `NotInstalled`（ディレクトリが無い）、`Outdated { running }`（ファイルが異なり、拡張が応答するかも保持する）、`Installed`（同じファイルがあるが応答せず、有効化を確認できない）、`NeedsLogin`（同じファイルがあり、有効に設定されているが応答しない）、`Running`（同じファイルがあり、`Describe` が応える）、`NotApplicable`（GNOME の Wayland ではない）。確認はファイル、D-Bus、GNOME の設定を待つので、フレームループからは呼ばない。
- `install()`: 違うファイルだけを一時ファイルを経て置き換える。`gsettings` で `org.gnome.shell` の `enabled-extensions` に対象を足し、`disabled-extensions` から対象だけを除く。利用者が `disable-user-extensions` を有効にしているときは、その設定を変えず `Enabled::UserExtensionsDisabled` を返す。設定を読めない場合や、変更が反映されない場合は成功を返さない。

<!-- /coderabbit-ai-generated:v1 -->
- 起動中の GNOME Shell は、後から置いた拡張を読み込まない（置いて 17 秒待っても見つからず、`EnableExtension` は `false` を返した）。置いた後は、ログインし直すと動く。

UI は `ui::agent` が状態を持ち（別スレッドで確認と導入を行う）、設定の「GNOME 拡張」のページ（`screens/settings`）と、ゲームへ運ぶ指先のカードのラベル（`screens/beam`。拡張が動いていないときだけ、入れ方を案内する）が使う。

## 契約を広げるとき

1. `agents/interface.xml` にメソッドを足し、`Describe` の機能の名前を 1 つ足す。既存のメソッドの型は変えない（変えるなら版を上げる）。
2. エージェント（`agents/gnome/extension.js`）に実装し、`Describe` の機能の一覧に名前を足す。
3. `src/linux/gnome.rs` から呼ぶ。古いエージェントには無いので、使う前に機能の名前を確かめる。
4. KWin のように注入で済むコンポジタは、`src/linux/` のそのコンポジタのファイルに実装する。`src/linux/mod.rs` の `Host` で振り分ける。

`gnome.rs` のテストは、契約の XML と拡張の定数（名前、パス、版、メソッド）が一致することを確かめる。

## 確かめ方

`examples/wm.rs` は、今のデスクトップで wm が見ているウィンドウを表示し、前面化と、取り込みのセッションでのクリックを試す（`cargo run -p wm --example wm -- windows`）。転送の結合テストは `desktop/tests/vr_games.sh` にある。
