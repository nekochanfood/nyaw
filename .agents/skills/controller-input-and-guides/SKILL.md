---
name: controller-input-and-guides
description: VR コントローラの入力抽象化・機種プロファイル（`input` の `PROFILES`・`Action`・`source`・`map`・ヒステリシス・`click_touches`）・骨格ハンドトラッキングの仮想コントローラ・入力ソース切り替え（`History`）・SteamVR バインド（`vr/src/openvr/bindings.rs`・`actions.json`）・機種外観 `Model` と操作ガイド（`guide` の `MODELS`・`ASSETS`・`Controller::identify`・`parts`・描画・`zoom`）の追加・変更・レビューで必ず使う。「新しいコントローラに対応して」「PROFILES に追加」「SteamVR のバインドを変えたい」「`shortcut` と `shortcut_hold` の違い」「トリガーの引き量のしきい値」「右クリック・中クリックの操作ガイドが出ない」「ハンドトラッキングとコントローラの切り替えがバタつく」「レーザーがブレる」「`from_render_model` で機種が分からない」「操作ガイドの画像や部品の円を直して」「`every_model_has_a_render` が落ちる」などの話題や、`packages/libpanther/subsystems/input/`・`subsystems/vr/src/openvr/`・`apps/nyaw/crates/guide/`・`assets/renders/` を編集するときに使う。
---

# controller-input-and-guides

コントローラの生入力から共通 `ControllerState` への正規化、機種プロファイルと SteamVR/OpenXR の語彙対応、ハンドトラッキングとの切り替え、操作ガイドの機種判定と部品・画像の整合を定める。

## 最初に読む正本

- `packages/libpanther/subsystems/input/AGENTS.md` と `src/lib.rs`・`src/frame.rs`（`src/lib.rs` は全行通読せず `PROFILES`・`held`/`strongest`・`map`・`Model`・`Controller`・`parts` の定義箇所を中心に読む）
- `packages/libpanther/subsystems/vr/src/openvr/bindings.rs`・`input.rs`・`actions.json`（SteamVR の `CONTROLLERS`・`files()` による生成・`bindings_match_manifest` テスト）
- `apps/nyaw/crates/guide/AGENTS.md` と `src/lib.rs`（`ASSETS`・描画・`layout`・`zoom`・テスト）

## 1. 層の責務と語彙（上位に機種名・生入力を出さない）

- `input`（層 1・MIT OR Apache-2.0）の責務は、ハードウェアごとの差を吸収して正規化された共通 `Frame`・`ControllerState` に変換すること。**`input` より上の層（UI・画面・テストコード）で機種プロファイル名（`"valve/index_controller"` 等）を直接判定しない**（シナリオテストで機種を切り替えるときは `VrKit::profile(...)`、機種判定を試すテストでは `VrKit::render_model` でレンダーモデル名を偽装する）。アクションの語彙（入力名）は OpenXR 仕様に合わせ、OpenVR 側ではその語彙へ相互変換する。
- 入力識別子の定数: ショートカットの押しっぱなし確認用は `vr::SHORTCUT_HOLD_INPUT` = `"virtual/shortcut_hold"`、ランタイム計数の二回押しは `vr::DOUBLE_PRESS_INPUT` = `"virtual/double_press"`、リサイズは `vr::RESIZE_INPUT` = `"virtual/resize"`。骨格の手のプロファイルは `HAND_PROFILE` = `"ext/hand_interaction_ext"`（OpenXR の `XR_EXT_hand_interaction` に合わせた名前）。親指と小指のつまみの強さ `LITTLE_PINCH_INPUT` = `"virtual/little_pinch"`（手のひらの向きを条件に含む）と、向きに依存しない生の値 `LITTLE_RAW_INPUT` = `"virtual/little_raw"` を区別する。

## 2. `PROFILES` と入力の読み取り・ヒステリシス（`input/src/lib.rs`）

- **プロファイル表 `PROFILES`** のフィールドは `id`・`select`・`grab`・`menu`・`shortcut`（左手の場合のみ読む）・`scroll`（`Option<(x, y)>`）。未知のプロファイル ID は `profile(id)` が **`SIMPLE`（`khr/simple_controller`）にフォールバック**する。`SIMPLE` の割り当ては `select: ["select/click", "trigger/value"]`、`grab: []`、`menu: ["menu/click"]`、`shortcut: []`、`scroll: None`。PICO など SteamVR の既定バインドが無く簡易コントローラとして読む機種もこの `SIMPLE` のまま扱う。
- **逆引き API**: `source(profile_id, action)` は各アクションの入力候補配列の **先頭**（`.first()`）を返す（`Shortcut` もここではフィルタせず `p.shortcut` の先頭。ただし実際の `map` では左手のみ読む点に注意）。`scroll_source` は `p.scroll` の `Option<(&str, &str)>` をそのまま返す。
- **`strongest`**: 指定された複数の入力候補のうち **存在する値の最大値**を採用する（`filter_map(|n| raw.input(n)).fold(0.0, f32::max)` — 入力が 1 つも無ければ `0.0`、負の値しか来なくても初期値 `0.0` で下支えされる）。`trigger/value` と `select/click` の両方を候補にしているのは、OpenVR で軸の種類の宣言が不一致のドライバーがあるためトリガーのボタン（`select/click`）でも押下可能にするためである（Index・Touch・Vive・Frame の `select` は両方を含む）。
- **押下ヒステリシスの正確な境界**: `PRESS = 0.6`・`RELEASE = 0.4` で、`held(v, was)` は **`v > if was { RELEASE } else { PRESS }`**（両方とも **厳密に `>`**）。
  - 前フレーム未押下（`was = false`）: `0.6` ちょうどでは押下にならず、`0.6` を **超える**値で初めて押下になる。
  - 前フレーム押下中（`was = true`）: `0.4` ちょうどでは **解除**され（`0.4 > 0.4` は偽）、`0.4` を超える値でのみ保持される。`prev` が `None`（切断直後や初回など前の状態が無いとき）は未押下として `PRESS` を使う。
  - `prev` の引き継ぎは `History` が `self.inputs` に `(プロファイル ID, ControllerState)` を手ごとに保持し、**同じ手かつ同じプロファイル ID のときだけ** `prev` として渡す。切断・再接続や別機種プロファイルへの切り替わりでは `retain` で履歴を捨てるので、前の機種の押下状態やヒステリシスを引き継がない。
- **`map` の各フィールドの規則**:
  - `trigger` は `strongest(raw, p.select)`、`select` はその `trigger` に `held` を適用したもの。
  - `grab` は `strongest(raw, p.grab)` に `held` を適用したもの。**`grab_active`（握りの入力が届いているか）は値の強さではなく `p.grab.iter().any(|n| raw.input(n).is_some())` の入力の存在**で決まる（ランタイムがアクションを止めて値が届かなくなっても「離した」とは別に扱うため。値 0.0 の入力が存在すれば `grab_active` は `true`）。
  - `shortcut` は **`raw.hand == Hand::Left` のときだけ** `p.shortcut` に `held` を適用したもので、**右手では常に `false`**（`p.shortcut` に値があっても右手には出さない）。
  - **`shortcut` と `shortcut_hold` の違い（SteamVR のバインド由来の重要事項）**: SteamVR は二回押しをバインドの側で数え、同じボタンの `click` を押し続けている間は出さないことがある。そのため `bindings.rs` では **`double` モードを `"shortcut"` アクションへ、`click` モードを `"shortcut_hold"` アクションへ別々の `Source` に書いて分ける**（同じ割り当てに混ぜると長押しを判定できない）。
    - `shortcut` は画面の用途（ショートカットの起動）に使うボタン押下状態で、OpenXR/novr では通常のボタン押下、SteamVR ではバインドの `double` から来る。
    - `shortcut_hold` は「長押し・二回押しの判定に使う押しっぱなしの状態」で、**`shortcut || (raw.hand == Hand::Left && raw.input("virtual/shortcut_hold").unwrap_or(0.0) > 0.5)`**。つまり `shortcut` が `false`（SteamVR が `click` 相当を `shortcut` に出していない）でも `virtual/shortcut_hold` が 0.5 を超えていれば左手で `true` になる。どちらも右手では `false`。
  - `click_button`（`ClickButton::{Left, Middle, Right}`）: `click_touches` が `Some` の機種（**`oculus/touch_controller` のみ**）に限り、親指タッチの値を **`right` 要素を先に**チェックして `> 0.5` なら `Right`、次に `middle` 要素が `> 0.5` なら `Middle`、どちらもなければ `Left` にする。タプルは `Hand::Left => ("x/touch", "y/touch")`、`Hand::Right => ("a/touch", "b/touch")` で、順序は `(右クリック用タッチ, 中クリック用タッチ)` なので左右で物理ボタンの対応が入れ替わる点に注意する（左の右クリックは X タッチ、左の中クリックは Y タッチ）。両方押しっぱなしのときは `Right` が優先する。Touch 以外（`click_touches` が `None`）は常に `Left` で、右クリック・中クリックの操作ガイド部品も出さない。
  - `scroll`: `p.scroll` が `Some((x, y))` なら `raw.input(x)`・`raw.input(y)` の値（未報告は `0.0`）をそのまま、`None` の機種（`SIMPLE`・骨格手）では `(0.0, 0.0)`。`resize` は `"virtual/resize"` の値を `.clamp(-1.0, 1.0)` したもの（未報告は `0.0`）。`double_press` は `"virtual/double_press"` が `> 0.5` のときのみ `true`（1 フレームだけ立つものを読む）。
  - `ControllerState::select_progress()` は `(self.trigger / PRESS).clamp(0.0, 1.0)`（トリガーの引き量そのものではなく押下閾値 0.6 に対する正規化進捗）。

設計理由を説明・記録（`notes.md` 等）するときは、「プロファイル差を吸収するため」「誤操作を防ぐため」などの一般論だけで済ませず、上記の具体的な機序（OpenVR の軸の種類宣言の不一致なドライバーがあること、SteamVR が押し続けている間 `click` を出さないこと、押下と解除の両方のしきい値を厳密 `>` で比較すること等）まで明記する。

## 3. 骨格ハンドトラッキングと入力ソースの切り替え（`frame.rs`・`hand_controller`）

- **仮想コントローラの合成**: 骨格だけの手には `hand_controller` が `HAND_PROFILE` の `RawController` を作る（ピンチを `select`、中指・薬指・小指の屈曲を `grab`、左手の親指と小指のピンチを `shortcut` 用の入力に写し、`profile` は `HAND_PROFILE` にする）。ショートカットの **二回押し・長押しのカウント自体はカーネル**が行い、ハンドトラッキングの二回押し間隔はボタンと別の `kernel::HAND_DOUBLE_PRESS` になる。
- **レーザーの基準と揺れ抑制**: 光線の起点は **親指と人差し指の付け根（基節、関節 3 と 7）の中点**、向きは手の向き（手首から中指の付け根を結ぶ `HandSkeleton::grip()` の方向・手首の角度）に合わせる。指先の動きやつまみの微振動で光線がブレないように、指先ではなく手首・付け根基準にする。
- **`HandFilter`（One Euro 応用）**: 静止時は強くブレを抑え、速く動かすときは遅延なく追いつく動的フィルタ。つまみかけ（ピンチ強度が `PRESS` に近づくほど）から押下中・グラブ中はさらに鈍くしてクリック時の反動によるカーソルズレを防ぐ。ピンチ押下中（`prev.select` が真）の間は **押した瞬間のレーザー位置に光線を固定し**、`click_hold_deg`（度）を超えて動いたらドラッグ・スワイプとみなして追従を解放する（`Hold::{Off, Held, Moving}`）。`click_hold_deg` が 0 なら位置固定しない。
- **入力ソースの切り替えヒステリシス（`History::frame` の `sources` と `Source { skeleton, waited, fallback }`）**:
  - 各手について骨格 `skeleton`、コントローラの有無 `controller`、完全な指追跡か `full`（`s.tracking == FingerTracking::Full`）を見て、切り替えたい状態は **`want = skeleton.is_some() && (full || !controller)`**（骨格がある AND「完全な指追跡がある、またはコントローラが無い」）。コントローラが無ければ即座に骨格、コントローラしかなければ即座にコントローラになる（以下の条件 `skeleton.is_none() || !controller` で即座反映・`waited = 0`）。
  - 両方ある手で `want` が現在の `s.skeleton` と違う場合: まず **`s.fallback` が真なら即座に切り替える**（`fallback` は「完全な指追跡ではない骨格を、コントローラ不可視の間の代替として使っている状態」を初期化・維持時に示すフラグ。コントローラーが一時的なトラッキングロストから復帰したとき即座にコントローラー優先へ戻し、待機中のクリックがピンチとして誤解釈されるのを防ぐ）。`fallback` が偽なら `waited` を 1 ずつ増やし、**`waited >= SOURCE_SWITCH_FRAMES`（18 フレーム。90Hz で約 0.2 秒）** で切り替えて `waited = 0` に戻す。`want == s.skeleton`（要求が元に戻った）なら `waited = 0` にリセットする。ソースが実際に切り替わったときだけログを出す。
- **破棄と保持の整理**: 骨格モードになった手は `bare`（合成コントローラ）に変換して `raw.controllers` に混ぜ、骨格の手に対応する元の実コントローラは `retain` で外す。`filters`・`grips`（レーザーやアタッチ姿勢のフィルタ状態）は **`bare`（骨格で操作中の手）に存在しない手のエントリを `retain` で破棄する**（ロスト中や持ち替え中に蓄積した古いフィルタ値から復帰時に引っ張られないようにするため）。手首の時計など骨格手にアタッチするものの姿勢は、ランタイムがその手のデバイス姿勢を追跡している（`hand_devices` にある）ならそのデバイス姿勢に相対配置させ、無いときだけフィルタ済みの `s.grip()` を使う。
- `Frame` の `stabilize_pointer` と `tracked` は **`!raw.emulated`** から決まる（エミュレータ由来のフレームでは `tracked` が `false` となり、`Frame::pose` は `Device::Hmd`・`Device::Controller`・`Device::Tracker` のどれに対しても `None` を返す）。上位の `input::Frame` に機種プロファイル名や生入力名を含めない。

## 4. 機種の外観 `Model`・`Controller` とガイド用の部品（`input/src/lib.rs`）

`Model` はコントローラの **外観**（11 バリアント: `Index, Vive, RiftCv1, RiftS, Quest2, QuestPlus, QuestPro, Pico4, Pico4Ultra, Focus3, Frame`）で、操作ガイドが画像とボタン位置を選ぶ鍵。`MODELS` テーブルの各行は `(Model, 製品名, レンダーモデル名の系列のスライス, shared（左右共通画像か）, 既定の割り当てプロファイル ID)` で、製品名は商標なので翻訳しない。

- **`render_model(hand)`**: `shared` が `true` の機種（`Vive` だけ `shared = true`）は左右で同じ系列名そのまま（`_left` 等を付けない）。`shared` が `false` なら `Hand::Left` で `{先頭名}_left`、`Hand::Right` で `{先頭名}_right`（系列の先頭名が画像の基礎名）。`assets/renders` の PNG 名と一致させる。
- **`Model::from_render_model(name)`**: `{ドライバー名}` 形式の前置きは **`rsplit('}').next()`**（最後の `}` の後ろ）で外し、**ASCII 小文字化**してから、`MODELS` の上から順に各系列名 `n` について **`name == n` または `name.strip_prefix(n)` の残りが `'_'` で始まる**かを探した最初の行を返す。`_` 区切りの条件が入っているので、`valve_controller_knu_1_0foo` のような単に前方一致するだけの別物には一致させない。
- **`known_model` と `identify` の違い（混同注意）**:
  - `known_model(raw)` は「分からないときの既定値を入れずに、実際に分かった場合だけ `Some` を返す」: `Model::from_render_model(raw.model)` を最優先し、無ければプロファイル ID が **`valve/index_controller` なら `Model::Index`、`htc/vive_controller` なら `Model::Vive`、`valve/frame_controller`（`FRAME_PROFILE`）なら `Model::Frame`** の順で返し、それ以外（Oculus Touch 系のプロファイルや `SIMPLE` や未知プロファイルなど）は **`None`**。
  - `identify(raw)` は **骨格のみの手（解決後のプロファイルが `HAND_PROFILE`）なら `None`** を返し、それ以外のコントローラでは `model = known_model(raw).unwrap_or(Model::QuestPlus)`（分からなければ最も多く使われる **Quest Touch Plus** に倒す。Quest 3 / 3S 用）。`ControllerState::controller` は骨格の手では `None`、通常のコントローラでは `Some` になる。
  - `Controller::of(model)` は一覧表示用に `model` の `MODELS` 既定プロファイルの行を選んで作る（`profile(model.row().4)`）。`Controller` は `model` と実際に読んでいる `profile`（`PROFILES` の行）を保持する。

### `Controller::parts(control, hand)` の正確な変換

返すのは `assets/renders/buttons` の部品 ID（`trigger`・`grip`・`b` など）で、**機種の画像に存在しない部品名も含めうる**ので、描く側（`guide`）が画像の表にある部品だけを使って絞り込む。

- `Select`/`Grab`/`Menu`: 対応する `p.select`・`p.grab`・`p.menu` の各入力文字列について **`input.split('/').next()` で `/` の前の先頭語**を取り、`"squeeze"` なら `"grip"` に、`"select"` なら `"trigger"` に読み替え、それ以外はそのままにする。結果の重複を **`!parts.contains(&part)` で保ったまま削除**する（先に現れたものの順序を維持）。例: Index の `select`（`["trigger/value", "select/click"]`）は `["trigger"]` に重複除去され、Touch の `menu`（`["menu/click", "y/click", "b/click"]`）は `["menu", "y", "b"]` になる。
- `Shortcut`: **`hand == Hand::Left` のときだけ** `p.shortcut` を同じ規則で変換し、**右手では空の Vec**。
- `Scroll`: `p.scroll` が `Some((x, _))` なら **x 側の入力だけ**の先頭語（例: `"thumbstick/x"` -> `"thumbstick"`、`"trackpad/x"` -> `"trackpad"`）を 1 要素返し、`None` なら空。
- `RightClick`・`MiddleClick`: `click_touches(p, hand)` が `Some`（Touch のみ）のとき、右クリック用は第 1 要素・中クリック用は第 2 要素の `/` 前の先頭語（例: 右手なら `"a"` と `"b"`、左手なら `"x"` と `"y"`）を返し、それ以外は空 Vec。

### 操作ガイド（`apps/nyaw/crates/guide`）の責務と表示の約束

- `guide` は層 4 の横断部品（MPL-2.0）で、**機種名の判定はしない**（機種判定と `parts` は入力層に置き、`guide` は `Model`・`Controller`・`Control` を再エクスポートして受け取った値を描くだけにする）。画面そのものではなく、任意の画面から使える部品である。
- **画像と部品表**: 正本は `assets/renders/<left|right>/<レンダーモデル名>.png`（1024×1024・背景透過）と `assets/renders/buttons/<left|right>/<名前>.json`（ボタン中心・`radius`・正面からの見え方 `visible` 相当の属性）。どちらも **`assets/renders/tools` が Blender と SteamVR の部品情報から生成するので、座標を手で打ち込んだり直接 JSON を書き換えたりしない**。表の `coordinates.width` は `IMAGE_PX` と一致させる。PNG と表は `include_bytes!`/`include_str!` で全埋め込み（約 7MB）し、表は初回に `OnceLock` で 1 度だけ読み、PNG のデコードは GPUI のアセット経由でバックグラウンドに任せる。上面の中心が隠れた丸いボタンは「見えない部品」として扱う。
- **機種を足すときの同期**: 画像と表を `assets/renders` に作り、入力層の **`MODELS`（と `Model` enum・`Model::ALL`）** と **`guide/src/lib.rs` の `ASSETS` マクロリスト**に左右分の名前を足す。漏れは `guide` の **`every_model_has_a_render`** テストが検出する（`MODELS` の全機種・左右について `render_model` 名が `ASSETS` に対応することを確かめる構造）。

### ガイドの描き方と `zoom` の規約

- **円と見えない部品**: 見えるボタンだけを、ボタンの縁から `RING_PAD`（9px）離した **真円**（GPUI 標準の角丸ではなく `.circular_corners()` を付ける）で囲む。線は 3px のアクセント色で影なしにし、線の内側にも隙間が残るようにする。小さいボタンにも `RING_MIN` を、握り全体のような大きな部品には `RING_MAX` の上限を設ける。見えない部品（背面のトリガー等）には円を描かず、破線のテールだけを部品位置へ伸ばす。
- **札（ラベル）とテールの配置**: 札は操作名と部品名を縦に並べた文字だけで、**背景色や枠を付けない**。部品が画像の左右どちらにあるかに応じて左右の列に置き、片側に偏る分は中央寄りの部品から反対側へ回して **左右の札の数の差を 1 以内**に収める。重なる分だけ縦にずらし（下端を越えたら上へ）、入りきらないときは札を低くして説明文を省略する。札とテールの隙間（`LABEL_GAP`・`LABEL_TAIL_GAP`）を空け、テールは札の脇から画像の余白まで水平に出してから円の縁へ向かう。札の無い側の列は空けない。`layout(model, hand, size, &callouts)` は描画と同じ計算をする純粋な配置関数なので、単体テストはこれを呼んで重なり・はみ出しを検証する。
- **強調（`focus`）**: `focus` で指定していない説明は 30% の濃さに薄め、`focus` の見出しをアクセント色にする（全要素を強調表示に変えるわけではない）。

## 5. コントローラ・バインドを追加・変更するときの同期チェックリスト

新しい SteamVR 機種やプロファイルを足すときは、次の場所を **1 か所も欠かさず** そろえる（`input`・`vr`・`guide`・`assets` にまたがるため、片方だけ直すとテストや実行時バインドで欠ける）:

1. **`input/src/lib.rs` の `PROFILES`** に OpenXR 語彙の `Profile` 行を足す（`select` には `trigger/value` と `select/click` の両方を検討し、左手用 `shortcut`・`scroll` を実機のボタンに合わせる）。未知機種へのフォールバックが `SIMPLE` のまま望む動作かも確認する。
2. **SteamVR の `CONTROLLERS` と `actions.json`**:
   - `packages/libpanther/subsystems/vr/src/openvr/bindings.rs` の `CONTROLLERS` に `("<controller_type>", &[Source 行...])` を足す。各行は `(手のスライス BOTH/LEFT/RIGHT, 入力部品名, モードの種類文字列, &[(モード, アクション)])` のタプル。使わない入力部品にも `UNUSED`（`("click", "blocker")`）や `UNUSED_TOUCH`（`("touch", "blocker")`）のように `blocker` を割り当てておくと、ダッシュボード表示中にゲームへ入力を流さないよう抑制できる部品を揃えられる。
   - **ショートカットのバインドは `double` と `click` を分ける**: ショートカット（二回押し）用は既存の `SHORTCUT`（`[("double", "shortcut")]` 形式）で、押しっぱなし用は `SHORTCUT_HOLD`（`[("click", "shortcut_hold")]` 形式）で **別の `Source` タプル**として書く。同じ `Source` のモード列や 1 つの行に `click` と `double` を混ぜると SteamVR が長押し中に `click` を出さなくなり壊れる。
   - `actions.json` の **`default_bindings` リスト**に `{ "controller_type": "<CONTROLLERS のキー>", "binding_url": "bindings_<キー>.json" }` のオブジェクトを足す。OpenVR 側は `input.rs` の `files()` が `CONTROLLERS` のキーごとに **`bindings_<キー>.json` を `template(controller, sources)` から動的生成して `actions.json` と一緒に書き出す**（`bindings_<...>.json` を手でリポジトリにコミットする仕組みではない）。`actions.json` は `include_str!` で埋め込まれ、`{app}`・`"{name}"` のプレースホルダは `render` がアプリの識別子・名前で置き換えるので、アプリ ID を直書きしない。
   - **テスト `vr/src/openvr/input.rs` の `bindings_match_manifest`** が保証する不変条件を壊さない: 生成された全 `bindings_<...>.json` が `default_bindings` に載っていること、バインドされた出力先アクション名がすべて `actions.json` の `actions` の `name` 一覧に存在すること（新しいアクション名を使うなら `actions.json` の `actions` にも定義を足す）、そして **テストが要求する必須アクション（`aim`・`select` などショートカット関連を含む一覧 — テストの `for need in [...]` 配列を確認する）が全コントローラでバインドされていること**。必須一覧にある操作が新機種に存在しない場合は、既存の簡易割り当ての例に倣って代替ボタンや扱いを検討し、テストの必須条件を勝手に緩めない。
3. **機種の外観 `Model`・`MODELS`・`Model::ALL`・`known_model` と `guide` の `ASSETS`** をそろえ、画像・表を `assets/renders/tools` の手順で生成してから `cargo test -p input`・`cargo test -p vr`（`openvr` のバインド検査）・`cargo test -p guide` を実行する。判定から表示までの流れを確かめるテストは `scenarios` の `guide::`（レンダーモデル名の偽装には `VrKit::render_model` を使用）に置く。OpenVR バインドや OS レベルの実機確認が手元の環境でできない場合は、その旨を未検証として明記する。
