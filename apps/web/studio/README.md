# 撮影の台本（studio）

ウェブサイトに載せる UI の絵と動画は、nyaw を実際に動かして撮る。撮るのは開発専用のコマンド studio（`apps/nyaw/crates/dev/studio`）で、nyaw を起動し、このフォルダの台本（`*.toml`）のとおりに操作して書き出す。studio が nyaw を操作する一方向の関係で、nyaw のバイナリには入らない。

台本には、設定（テーマ、言語、時計の時刻、文字盤、色）と、操作（ダッシュボードを開く、ボタンを押す、指すなど）と、書き出し（パネルの並び、1 枚のパネル、目から見た絵、動画）を順に書く。

## 撮る

`apps/nyaw/` で次を実行する。Windows と GPU が要る。動画と WebP の読み書きに ffmpeg を使う（PATH に置く）。撮影の間の画面（モニター）は、撮る PC の台数と製品名によらず「Display 1」の 1 台になる。

```sh
cargo studio                             # すべての台本のすべての撮影を撮る
cargo studio -- about/desktop         # <台本の名前>/<撮影の名前> の頭で絞る
cargo studio -- --list                   # 撮る回を並べる（撮らない）
cargo studio -- --check                  # 台本を調べるだけ（nyaw を起動しない）
```

nyaw の見た目（ダッシュボード、ナビゲーションバー、文字盤、文言）を変えたら撮り直して、書き出したものをコミットする。台本は、起動する前にすべて調べる（ない役割、ない見え方、録画の始めと終わり、書き出す先の重なりなど）。CI もアプリのテストで同じように調べる。

撮影（`[[shot]]`）ごとに nyaw を再起動する。録画を含む撮影と `each_look = true` の撮影は、見た目ごとに再起動して、その見た目で始めから撮る。それ以外は 1 回の起動で進め、書き出すたびに見た目を順に切り替える（テーマの切り替えのフェードを待つ）。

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
each_look = false # 見た目ごとに再起動するか
steps = [{ run = "open_desktop" }, { panel = { role = "screen", out = "desk-{look}.webp" } }]
```

`config` には、nyaw の設定ファイル（`apps/nyaw/crates/preferences` の表）と同じ形で何でも書ける。たとえば `design = { reduce_motion = true }` で動きを止め、`wrist = { design = "net.chanfoo.nyaw.extras.watch/zoom" }` で文字盤を決める。また、この PC のアプリ・通知・再生中メディア・プラグイン・更新情報が写らないよう、`[[shot]]` には見本の通知（`notifications`）、見本の再生中メディア（`media`）、見本のアプリ一覧（`apps`）、見本の実行中ウィンドウ（`windows`）、見本のプラグイン（`plugins`）、見本の更新情報（`update`）を指定できる。

### 手順（`steps`）

何もない操作は文字列、値のある操作は 1 つの鍵の表で書く。

| 手順                                                                                                    | すること                                                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `"setup"`                                                                                               | セットアップの画面を「次へ」で最後まで進める（次に開くダッシュボードがチュートリアルを始める）                                                                                                                                 |
| `"dashboard"`                                                                                           | X の二回押しでダッシュボードを開く（開いていれば閉じる）                                                                                                                                                                       |
| `{ tutorial = 10 }`                                                                                     | チュートリアルの案内の「次へ」を 10 回押す                                                                                                                                                                                     |
| `{ press = "monitor" }`                                                                                 | ダッシュボードのバーのボタンを押す（`menu`、`clock`、`now-playing`、`launcher`、`monitor`）。`now-playing` を使うときは、PC で再生中でも `[[shot]]` に見本の `media` が要る（省くと台本の検査でボタンが見つからない）          |
| `{ open_plugin = "id" }`                                                                                | 読み込んだプラグインのページ（ID で指定）を 1024×768 のパネルとして開く                                                                                                                                                        |
| `{ point = "screen" }`                                                                                  | パネルの中央を指す。`{ point = { on = "dashboard", at = [0.2, 0.5] } }` は、パネルの左上を 0、右下を 1 とした位置                                                                                                              |
| `{ click = ... }`                                                                                       | `point` と同じ所をトリガーで押す                                                                                                                                                                                               |
| `"release"`                                                                                             | 指すのをやめる                                                                                                                                                                                                                 |
| `{ tap = "x" }`                                                                                         | コントローラーのボタンを押して離す（`trigger`、`grab`、`x`）                                                                                                                                                                   |
| `{ hold = "grab" }`                                                                                     | ボタンを押したままにする。`{ hold = { button = "grab", down = false } }` で離す                                                                                                                                                |
| `{ stick = [0.0, 1.0] }`                                                                                | 右手のスティックを倒す（`[0.0, 0.0]` で戻す）                                                                                                                                                                                  |
| `{ wait = 500 }`                                                                                        | 待つ（ミリ秒）                                                                                                                                                                                                                 |
| `{ until = "nav-bar" }`                                                                                 | その役割のパネルが見えるまで待つ（15 秒まで）                                                                                                                                                                                  |
| `{ hide = "dashboard" }`                                                                                | その役割のパネルを隠し、消えるまで待つ（チュートリアルの最中のように X で開け閉めできないときにも使える）                                                                                                                      |
| `{ show = "dashboard" }`                                                                                | `hide` で隠したパネルを出し、動き終わるまで待つ                                                                                                                                                                                |
| `{ resizable = "screen" }`                                                                              | その役割のパネルの角を、掴んで大きさを変えられるようにする（ウィンドウを映したパネルと同じ。モニターを映したパネルは本番では変えられないが、角を囲む線を撮るために使う）。`point` で角を指すと、線が出る                       |
| `{ set = { theme = "dark", wrist_design = "net.chanfoo.nyaw.extras.watch/zoom", clock = "06:26:13" } }` | 設定と時計を変える（どれも省ける。`color` は `design::Accent::PRESETS` の名前）                                                                                                                                                |
| `{ text = { "tutorial.practice_title" = "nyaw" } }`                                                     | 文言を差し替える                                                                                                                                                                                                               |
| `"panels"`                                                                                              | 見えているパネル（鍵、役割、幅、画素数）を表示する。役割の決まりを書く手がかり                                                                                                                                                 |
| `{ run = "open_desktop" }`                                                                              | `[sequences]` の手順を差し込む                                                                                                                                                                                                 |
| `{ scene = { out = "scene/{look}/mirroring", hover = "screen", images = ["dashboard", "nav-bar"] } }`   | 見えているパネルの並び（`scene.json`。長さはメートル）と、`images` の役割の絵（2 倍の画素の可逆の WebP）を書き出す。`hover` を指してから書き出し、指して初めて出たパネル（はめたばかりの画面のナビゲーションバーなど）も含める |
| `{ panel = { role = "wrist", out = "wrist/{look}/0.webp", size = 256 } }`                               | 1 枚のパネルの絵を可逆の WebP で書き出す（`size` は長いほうの辺の画素数。省くと描いた大きさのまま）                                                                                                                            |
| `{ still = { ... } }`                                                                                   | 目から見た 1 枚の絵を書き出す（`.webp`。下の「目から見た絵」）                                                                                                                                                                 |
| `{ record = { ... } }`                                                                                  | 録画を始める（下の「目から見た絵」）                                                                                                                                                                                           |
| `{ strip = { role = "dashboard", out = "motion/{look}.webp" } }`                                        | 1 枚のパネルの絵の移り変わりを写し始める（下の「絵の移り変わり」）                                                                                                                                                             |
| `"stop"`                                                                                                | 録画か `strip` を終えて書き出す                                                                                                                                                                                                |

指す、押す、書き出す手順は、そのパネルが動き終わるのを待ってから行う。連続してキーを打つときは、`{ type = { on = "keyboard", ms = 1000, at = [[0.515, 0.742], [0.285, 0.50]] } }` のように、パネルと全体の時間（ミリ秒）、押す位置の順を指定する。最初にパネルが止まるのを待ち、指定した時間をキーの数で等分して打つ。`ms` は打鍵全体の所要時間の下限で、短い間隔を指定しても指す操作や押し離しに必要なフレームを待つ。押し続ける時間はリピートを防ぐため最長 300ms とする。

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
  out = "about/desktop-{theme}.webm", # record は VP9 の WebM、still は .webp
  poster = "about/desktop-{theme}.webp", # 最後のコマ（動画の前に見せる絵）。record だけ。省ける
  fps = 60, # record だけ。省くと 30
  size = [1280, 920], # 画素の幅と高さ（偶数）
  view = "front", # [views] の名前か、{ center = [x, y, z], width = 1.6 }
  panels = ["dashboard", "nav-bar", "screen"], # 写すパネルの役割
  replace = { screen = "../../../assets/features/kde-desktop.webp" }, # 描いた絵の代わりに写す画像（台本のフォルダから）。角を丸め、影を付ける
  background = { dark = "#000000", light = "#f0f0f0" }, # テーマごとの地の色（載せる所の地の色にそろえる）
} }
```

`view` の `center` は画面の中央に来る点（m。目から見た位置）、`width` はその奥行きで画面の幅に写る長さ（m）。録画の間は、アプリのフレームごとにオーバーレイの状態（姿勢、大きさ、不透明度、絵）を写し取る。`stop` で、コマの時刻の前後のフレームから姿勢、大きさ、不透明度を補って `fps` の等間隔に並べ直し、描いて動画にする。`replace` の画像は、パネルの高さのまま画像の縦横比の幅で写す。デスクトップを映す撮影では、この PC のデスクトップが写るので、`replace` で `screen` に代わりの画像を必ず渡す。

### 正面からの定点撮影

`still` と `record` で、パネルの位置や傾きにかかわらず正面から等倍で写すには、`view`、`panels`、`replace` の代わりに `flat` を使う。役割ごとに、切り出す範囲の左、上、幅、高さと、貼る先の左、上を画素で指定する（末尾に貼る先の幅、高さを足すと、指定した大きさへ拡縮して貼る）。例えば `flat = { screen = [36, 36, 952, 54, 44, 24] }` はランチャーの検索欄だけを切り出し、左から 44px、上から 24px の位置に置く。

`features/ime-candidates` の撮影には `studio.exe` と同じフォルダに `panther-mozc.exe` が要る。`config.keyboard.list` を指定した撮影では変換エンジンを使える。学習内容は撮影ごとの一時フォルダに置く。公開前に、動画で候補一覧が開き、無変換キーで「かわいい」が「カワイイ」に変わることと、動画の最後とポスターの両方で「猫はカワイイ」が確定していることを確認する。

### 絵の移り変わり

`strip` は、`stop` までの間、そのパネルのウィンドウを 2 倍の画素で描いて読み戻し続ける（チュートリアルが暗くしたり輪を描いたりしたオーバーレイの絵ではなく、パネルそのものの絵）。パネルが見えている間を `fps`（省くと 60）の等間隔のコマにし、始めと終わりの変わらないコマを除いて、縦に並べた 1 枚の WebP に書き出す。ウェブでは 1 コマずつ見せて、アプリの中の動き（バーが出る、ナビゲーションバーが開くなど）を再現する。`strip` を含む撮影は、見た目ごとに再起動する。

バーの絵（`scene/{look}/motion/dashboard.webp`）は左右の約 6 割が透明なので、書き出した後に中央の 848px だけを可逆の WebP で `dashboard-trimmed.webp` に切り出す（展開した大きさが 64MB から 26MB に減り、About ページの動き出しで GPU が止まりにくくなる）。ウェブは `dashboard-trimmed.webp` を読み、静止画の幅との比で置く所を決める。元の絵は、公開の前に開いたページが読むので残す。

## 3D 合成動画（`forward/`）

転送とパネル操作の動画は、[撮影ルール](forward/RULES.md) に従い、`stage.mjs` の空間、視線の追従、レーザー、ポインタを使う。

### パネルの操作

`panels.mjs` は `forward.toml` の配置を使う。着脱とサイズ変更の動画では、設定画面と影を含む両方のバーを個別に撮った素材を使う。これらの UI を変更したら、`apps/nyaw/` で `cargo studio -- forward/panel-reattach` を実行して素材を撮り直す。

着脱と奥行きの撮影には SteamVR と Blender が必要。`STEAMVR_DIR` で SteamVR のインストール先、`BLENDER` で Blender の実行ファイルを指定できる。Windows の標準のインストール先では SteamVR と Blender 5.1 を自動で見つける。

`controller_lighting.py` は [ControllerRender.blend](../../../assets/renders/source/ControllerRender.blend) から右手用の光源、背景光、材質の設定を読み出す。撮影ページは SteamVR の `oculus_quest_plus_controller_right` の部品別 OBJ と色、法線、粗さ、環境遮蔽のマップを使い、Three.js で各フレームの反射と陰影を計算する。モデルとテクスチャは撮影時だけ読み込み、公開するのは動画とポスターだけ。権利表記は[コントローラの出典](../../../assets/renders/acknowledgements.md)を参照。

以下は `apps/web/` から実行する。

```sh
node studio/forward/export.mjs --variant panels                  # 3 本を両テーマで書き出す
node studio/forward/export.mjs --variant panel-reattach --preview # 着脱とサイズ変更をプレビュー
node studio/forward/export.mjs --variant panel-depth --keyframes  # スクロールと奥行き移動を静止画で確認
node studio/forward/export.mjs --variant slider-drag light        # スライダーのライトテーマだけを書き出す
```

### ゲームに転送

「画面とウィンドウのミラーリング」の「ゲームに転送」動画（`wide`: `public/features/mirroring-forward-{dark,light}.{webm,webp}`）と、About ページの特徴カルーセル用の動画（`about`: `public/about/forward-{dark,light}.{webm,webp}`。左右端が切れる 4:5・1:1 枠でも被写体が中央に収まる構図）は、2 段階で生成する。

1. `forward.toml` で実際の nyaw からダッシュボードのバー・ナビゲーションバー（`nav-bar.webp`）・配置（`scene.json`）を `studio/forward/plates/` へ書き出す。
2. `studio/forward/export.mjs` が Three.js（`studio/forward/scene.mjs`）で HMD 視点の無彩色の 3D 空間・`Gen Interface JP` と実写素材（`studio/forward/jellyfish.webp`）を用いたフルスクリーンブログパネル・nyaw 準拠のレーザーとカーソル・`nav-bar.webp` から独自の計算で描く 60 FPS モーフのナビゲーションバー・画像とテキストの 2 回の転送ループを合成し、`wide` と `about` の VP9 WebM と WebP ポスターを書き出す。ナビゲーションバーの開閉の動きを変えたときは、`scene.mjs` 側の計算も合わせて直す。

```sh
# 1. apps/nyaw/ で UI 素材を撮り直す（見た目を変えたとき）
cargo studio -- forward

# 2. apps/web/ で Three.js 3D 合成動画とポスターを書き出す（Playwright Chromium と ffmpeg が要る）
node studio/forward/export.mjs                  # wide と about の両方を書き出す
node studio/forward/export.mjs --variant about  # About ページ用のみ書き出す
```

## 手順や書き出し方を足す

台本で書けない操作や書き出しが要るときは、studio に足す（`apps/nyaw/crates/dev/studio/AGENT.md` の「広げる」）。
