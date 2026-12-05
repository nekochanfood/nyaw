# 撮影の台本（studio）

ウェブサイトに載せる UI の絵と動画は、nyaw を実際に動かして撮る。撮るのは開発専用のコマンド studio（`apps/nyaw/crates/studio`）で、nyaw を起動し、このフォルダの台本（`*.toml`）のとおりに操作して書き出す。studio が nyaw を操作する一方向の関係で、nyaw のバイナリには入らない。

台本には、設定（テーマ、言語、時計の時刻、文字盤、色）と、操作（ダッシュボードを開く、ボタンを押す、指すなど）と、書き出し（パネルの並び、1 枚のパネル、目から見た絵、動画）を順に書く。

## 撮る

`apps/nyaw/` で次を実行する。Windows と GPU が要る。動画と WebP の読み書きに ffmpeg を使う（PATH に置く）。

```sh
cargo run -p studio                      # すべての台本のすべての撮影を撮る
cargo run -p studio -- features/desktop  # <台本の名前>/<撮影の名前> の頭で絞る
cargo run -p studio -- --list            # 撮る回を並べる（撮らない）
cargo run -p studio -- --check           # 台本を調べるだけ（nyaw を起動しない）
```

nyaw の見た目（ダッシュボード、ナビゲーションバー、文字盤、文言）を変えたら撮り直して、書き出したものをコミットする。台本は、起動する前にすべて調べる（ない役割、ない見え方、録画の始めと終わり、書き出す先の重なりなど）。CI もアプリのテストで同じように調べる。

撮影（`[[shot]]`）ごとに nyaw を起動し直す。録画を含む撮影と `each_look = true` の撮影は、見た目ごとに起動し直して、その見た目で始めから撮る。それ以外は 1 回の起動で進め、書き出すたびに見た目を順に切り替える（テーマの切り替えのフェードを待つ）。

## 台本

```toml
out_dir = "../public" # 書き出し先（台本のフォルダから）。out はどれもここから
looks = [ # 撮る見た目。out の {look}（dark-en など）、{theme}、{lang} に入る
  { theme = "dark", lang = "en" },
  { theme = "light", lang = "ja" },
]
clock = "10:09" # 時計の時刻。どの撮影も始めにこの時刻で止める（省くと実際の時刻）

# 名前を付けた見え方（still と record の view に名前で書ける）
[views.front]
center = [0.0, -0.13, -1.3]
width = 1.6

# 名前を付けた手順のまとまり（{ run = "名前" } で差し込む）
[sequences]
open_desktop = ["dashboard", { press = "monitor" }, { until = "screen" }]

# パネルの役割の決まり（下を参照）
[[role]]
name = "keyboard"
pixels = [[1200, 400]]

[[shot]]
name = "desktop"
config = { setup = { done = true } } # nyaw の設定ファイルに書く値。省くと初めての起動（セットアップから始まる）
looks = [{ theme = "dark", lang = "en" }] # この撮影だけの見た目（省くと上の looks）
each_look = false # 見た目ごとに起動し直すか
steps = [{ run = "open_desktop" }, { panel = { role = "screen", out = "desk-{look}.png" } }]
```

`config` には、nyaw の設定ファイル（`apps/nyaw/crates/preferences` の表）と同じ形で何でも書ける。たとえば `design = { reduce_motion = true }` で動きを止め、`wrist = { design = "ring" }` で文字盤を決める。

### 手順（`steps`）

何もない操作は文字列、値のある操作は 1 つの鍵の表で書く。

| 手順                                                                                                    | すること                                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `"setup"`                                                                                               | セットアップの画面を「次へ」で最後まで進める（次に開くダッシュボードがチュートリアルを始める）                                                                                                                 |
| `"dashboard"`                                                                                           | X の二回押しでダッシュボードを開く（開いていれば閉じる）                                                                                                                                                       |
| `{ tutorial = 10 }`                                                                                     | チュートリアルの案内の「次へ」を 10 回押す                                                                                                                                                                     |
| `{ press = "monitor" }`                                                                                 | ダッシュボードのバーのボタンを押す（`clock`、`monitor`）                                                                                                                                                       |
| `{ point = "screen" }`                                                                                  | パネルの中央を指す。`{ point = { on = "dashboard", at = [0.2, 0.5] } }` は、パネルの左上を 0、右下を 1 とした位置                                                                                              |
| `{ click = ... }`                                                                                       | `point` と同じ所をトリガーで押す                                                                                                                                                                               |
| `"release"`                                                                                             | 指すのをやめる                                                                                                                                                                                                 |
| `{ tap = "x" }`                                                                                         | コントローラーのボタンを押して離す（`trigger`、`grab`、`x`）                                                                                                                                                   |
| `{ hold = "grab" }`                                                                                     | ボタンを押したままにする。`{ hold = { button = "grab", down = false } }` で離す                                                                                                                                |
| `{ stick = [0.0, 1.0] }`                                                                                | 右手のスティックを倒す（`[0.0, 0.0]` で戻す）                                                                                                                                                                  |
| `{ wait = 500 }`                                                                                        | 待つ（ミリ秒）                                                                                                                                                                                                 |
| `{ until = "nav-bar" }`                                                                                 | その役割のパネルが見えるまで待つ（15 秒まで）                                                                                                                                                                  |
| `{ set = { theme = "light", lang = "ja", wrist_design = "ring", color = "pink", clock = "06:26:13" } }` | 設定と時計を変える（どれも省ける。`color` は `design::Accent::PRESETS` の名前）                                                                                                                                |
| `{ text = { "tutorial.practice_title" = "nyaw" } }`                                                     | 文言を差し替える                                                                                                                                                                                               |
| `"panels"`                                                                                              | 見えているパネル（鍵、役割、幅、画素数）を表示する。役割の決まりを書く手がかり                                                                                                                                 |
| `{ run = "open_desktop" }`                                                                              | `[sequences]` の手順を差し込む                                                                                                                                                                                 |
| `{ scene = { out = "scene/{look}/mirroring", hover = "screen", png = ["dashboard", "nav-bar"] } }`      | 見えているパネルの並び（`scene.json`。長さはメートル）と、`png` の役割の絵（2 倍の画素）を書き出す。`hover` を指してから書き出し、指して初めて出たパネル（はめたばかりの画面のナビゲーションバーなど）も含める |
| `{ panel = { role = "wrist", out = "wrist/{look}/0.png", size = 256 } }`                                | 1 枚のパネルの絵を書き出す（`size` は長いほうの辺の画素数。省くと描いた大きさのまま）                                                                                                                          |
| `{ still = { ... } }`                                                                                   | 目から見た 1 枚の絵を書き出す（`.png` か `.webp`。下の「目から見た絵」）                                                                                                                                       |
| `{ record = { ... } }`                                                                                  | 録画を始める（下の「目から見た絵」）                                                                                                                                                                           |
| `"stop"`                                                                                                | 録画を終えて書き出す                                                                                                                                                                                           |

指す、押す、書き出す手順は、そのパネルが動き終わるのを待ってから行う。

### パネルの役割

nyaw のオーバーレイの鍵は番号（`app.panel.3`）なので、大きさと絵の画素数で役割を見分ける。決まった役割は `wrist`（腕の時計）、`dashboard`（ダッシュボードのバー）、`nav-bar`（はめた画面のナビゲーションバー）、`screen`（はめた画面）、`coach`（チュートリアルの案内）、`wizard`（セットアップの画面）。暗転の幕と、指したときの絵（レーザー、カーソル、ツールチップなど）はどこにも写さない。

ほかのパネルを撮るときは `[[role]]` で足す。台本の決まりを先に、決まった役割を後に、上から順に調べて最初に合ったものにする。書いた条件をすべて満たすパネルが、その役割になる。

```toml
[[role]]
name = "keyboard" # 役割の名前
pixels = [[1200, 400]] # 絵の画素数（幅、高さ）がこのどれか
width = [0.5, 1.0] # 幅（m）がこの範囲（下限を含み、上限を含まない）
height = [0.1, 0.4] # 高さ（m）がこの範囲
wide = false # 絵が横長の帯（幅が高さの 3 倍より大きい）か
key = "panel" # オーバーレイの鍵がこの文字列を含む
skip = false # true なら写さない（決まった役割を写さないことにもできる）
```

### 目から見た絵

`still`（1 枚）と `record`（動画）は、写し取ったパネルを目（原点）から見た絵に描く。パネルは平らな四角形として透視で貼る。

```toml
{ record = {
  out = "features/desktop-{theme}.mp4", # record は H.264 の MP4、still は .png か .webp
  poster = "features/desktop-{theme}.webp", # 最後のコマ（動画の前に見せる絵）。record だけ。省ける
  fps = 60, # record だけ。省くと 30
  size = [1280, 920], # 画素の幅と高さ（偶数）
  view = "front", # [views] の名前か、{ center = [x, y, z], width = 1.6 }
  panels = ["dashboard", "nav-bar", "screen"], # 写すパネルの役割
  replace = { screen = "../../../assets/features/kde-desktop.webp" }, # 描いた絵の代わりに写す画像（台本のフォルダから）。角を丸め、影を付ける
  background = { dark = "#000000", light = "#f0f0f0" }, # テーマごとの地の色（載せる所の地の色にそろえる）
} }
```

`view` の `center` は画面の中央に来る点（m。目から見た位置）、`width` はその奥行きで画面の幅に写る長さ（m）。録画の間は、アプリのフレームごとにオーバーレイの状態（姿勢、大きさ、不透明度、絵）を写し取る。`stop` で、コマの時刻の前後のフレームから姿勢、大きさ、不透明度を補って `fps` の等間隔に並べ直し、描いて動画にする。`replace` の画像は、パネルの高さのまま画像の縦横比の幅で写す。デスクトップを映す撮影では、この PC のデスクトップが写るので、`replace` で `screen` に代わりの画像を必ず渡す。

## 手順や書き出し方を足す

台本で書けない操作や書き出しが要るときは、studio に足す（`apps/nyaw/crates/studio/AGENT.md` の「広げる」）。
