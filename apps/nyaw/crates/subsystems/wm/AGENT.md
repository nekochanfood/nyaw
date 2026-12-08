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

## 契約を広げるとき

1. `agents/interface.xml` にメソッドを足し、`Describe` の機能の名前を 1 つ足す。既存のメソッドの型は変えない（変えるなら版を上げる）。
2. エージェント（`agents/gnome/extension.js`）に実装し、`Describe` の機能の一覧に名前を足す。
3. `src/linux/gnome.rs` から呼ぶ。古いエージェントには無いので、使う前に機能の名前を確かめる。
4. KWin のように注入で済むコンポジタは、`src/linux/` のそのコンポジタのファイルに実装する。`src/linux/mod.rs` の `Host` で振り分ける。

`gnome.rs` のテストは、契約の XML と拡張の定数（名前、パス、版、メソッド）が一致することを確かめる。

## 確かめ方

`examples/wm.rs` は、今のデスクトップで wm が見ているウィンドウを表示し、前面化と、取り込みのセッションでのクリックを試す（`cargo run -p wm --example wm -- windows`）。転送の結合テストは `desktop/tests/vr_games.sh` にある。
