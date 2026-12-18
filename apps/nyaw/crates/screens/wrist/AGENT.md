# crates/screens/wrist

層: 5 画面

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:53e9b1a708c32f266b55ba3d1c13a9f59654718725a4950b6660b28ab93cee75 -->

利き手と反対側の手首に常駐する腕時計型パネルを提供する。日付・時刻の表示と手首への配置を担う。ダッシュボードと通知の調停は [`app_shell`](../../app_shell/AGENT.md) が担う。

<!-- /coderabbit-ai-generated:v1 -->

## 手首への配置と姿勢調整

腕時計パネルは、設定された利き手（`Settings::dominant_hand`）の反対側の手首へ自動的に取り付けられる。

- **姿勢の微調整**: ダッシュボードが開いている間のみ、ユーザーはパネルを直接掴んで手のコントローラから一定範囲内（`REACH`、0.3m）で任意の位置・角度・大きさに調整できる。掴み中は HMD 方向を考慮せず（`PanelSpec::without_grab_face_hmd`）、掴んでいるコントローラの位置と回転にだけ従う。
- **設定への保存**: 調整後に手を離すと、最新の相対姿勢が左手首基準の値に換算されて `Preference::WristOffset`（`wrist_offset`）へ、表示倍率が `Preference::WristScale`（`wrist_scale`）へ自動保存される。
- **利き手の切り替え**: 利き手設定が変更された際は、保存された姿勢を鏡写しに変換して反対側の手首へ自動で付け替える（`PanelCommand::Attach`）。
- **編集の保護**: ダッシュボードが非表示になると掴みロックが有効化され、調整中の姿勢変更は取り消されて元の位置へ戻る。

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:2b53a65d268bff24886a696d3be969a4ca9727befd486c181b5a9e5c000b1a96 -->

## システム制御と連携

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:5abf819cdcac9923d37784ec7037d1d488ca8f7b2e81c942dd1407df973640e0 -->

ダッシュボードの開閉、通知の生成、ロックダウン時の表示と掴みの制御は [`app_shell`](../../app_shell/AGENT.md) が行う。

<!-- /coderabbit-ai-generated:v1 -->

<!-- /coderabbit-ai-generated:v1 -->

## 文字盤のデザインシステム

文字盤は 3 つの種類（`WristFace`）に分類され、それぞれ固有のデザイン（`WristDesign`）を持つ。設定ファイル上のキーは `wrist.design` であり、選択されたデザインから種類が一意に決定される。

| 種類 | デザインキー | 特徴 |
|---|---|---|
| スタンダード | `dots`（既定）<br>`ring`<br>`gauge` | 中央に日付と大きな時刻を配置。<br>・`dots`: ドット目盛りと秒インジケーター。<br>・`ring`: 秒経過で満ちるリングと日付バッジ。<br>・`gauge`: 60 段階のゲージが順次点灯。 |
| デジタル | `lcd`<br>`flip`<br>`terminal` | 数値による秒単位の表示。<br>・`lcd`: 消灯セグメントも薄く可視化された 7 セグメント液晶。<br>・`flip`: パタパタと切り替わるフリップ時計。<br>・`terminal`: 等幅フォントと点滅カーソル。 |
| アナログ | `minimal`<br>`dress`<br>`railway` | 針による伝統的な運針表示。<br>・`minimal`: 極限まで装飾を排した針表示。<br>・`dress`: ローマ数字とセリフ書体。<br>・`railway`: 太いインデックスと特徴的な秒針。 |

### 見ていない間の表示（AOD）

腕時計を見ていない間は、常時表示（AOD）の暗い文字盤にする。見ているかはカーネルの判定（`PanelStatus::gazed`）を使い、掴んでいる間とレーザーで指している間も見ているものとして扱う。判定に使う角度（頭の正面から時計まで。既定 45°）は、設定の「時計・文字盤」の「点灯する角度」（`Setting::GazeAngle`、設定ファイルの `overlay.gaze_angle_deg`）で変えられる。

- **見た目**: 地は黒、文字や針はダークテーマの色で、時と分だけを出す（鉄道時計の時の目盛りのように、時刻を読むのに使うものは薄く残してよい）。秒・日付・アクセントカラーの飾りは出さない。
- **描き直し**: AOD の間は分が変わったときだけパネルを描き直す（通常の表示は毎秒）。秒を出さないので、毎秒描き直す必要がない。変化は自分で知らせるので、フレームループのアイドル時の推測の描き直しからも外している（`PanelState::still`）。
- **移り変わり**: 見ると `Motion::Morph`（300ms）で通常の表示へ、目を離すと `Motion::Fade`（1 秒）で AOD へ戻る。色の移り変わり（`face::theme`）はどのデザインにも共通で、どの要素がどの順に現れるかはデザインごとに決める（`Face::awake` と `Face::phase`）。たとえば `dots` は点が 1 つずつふくらみ、`flip` はカードが折れ目から開き、`terminal` は行が打ち込まれ、`railway` は秒針が 12 時から今の秒まで回る。
- **動きを止める設定**: 有効なら、移り変わりは動かさずに切り替える。
- **解像度**: パネルは距離による LOD の対象から外す（`PanelSpec::full_detail`）。小さく高精細なパネルは LOD の距離が実際より遠く換算され、腕の長さでも解像度が下がるため。

### カラーと寸法の規則

- **テーマ連動**: 配色はテーマのセマンティックカラー（地色は `card`、針や文字は `neutral-text`）およびパーソナルカラー（秒針やアクセント表示は `accent-solid`）に自動追従する。
- **描画寸法**: 基準直径 400px（`face::BASE`）で描画され、実際の空間スケールへ縮小される。文字盤はグラフィックとして成立しているため、アクセシビリティの文字拡大・太字化からは除外（`.text_exact()`）され、全体の UI スケールによってのみ拡大縮小される。

## 主な公開 API

```rust
wrist::spec(&settings, &saved); // 時計だけのパネル起動仕様
wrist::spec_with(&settings, &saved, build); // 時計の配置を使い別のビューを載せる
wrist::preview(design, diameter, cx); // 設定画面用の文字盤プレビュー
wrist::preview_at(design, diameter, awake, cx); // AOD から通常の表示へ移る途中のプレビュー（見た目の確認用）
wrist::FACE_PREVIEW;                  // 選ぶ画面（ui::prefs::watch_faces）に渡すプレビューと、プラグインの文字盤の一覧
Wrist;
REACH;
offset(hand, settings);               // 指定手首への装着姿勢の算出
watch_offset(hand);                   // 既定の装着姿勢
```

### プラグインの文字盤

設定の `wrist.design` がプラグインの文字盤（`WristChoice::Plugin`）なら、プラグインが描く（`face::draw` から `plugins::face`）。色の移り変わりと描き直しの間隔は組み込みのデザインと同じで、AOD の間は分が変わったときだけ描く。プラグインを無効にした、消した、描けないなどのときは、時刻が読めるよう既定のデザインで代わりに描き、選んだ文字盤は設定に残す（プラグインが戻れば、また描く）。選ぶ画面では、「すべて」のときだけ組み込みの後ろに並べる。

## 新規デザインの追加手順（デザインを足す）

1. <!-- coderabbit-ai-generated:v1 --> <!-- coderabbit-ai-generated-section:v1:982a2251ccd6284466c0c761374e229588f98ef5c6d429adec7abd9fe2684cee --> `crates/preferences/src/values.rs` のマクロ `wrist_designs!` に、該当種類の行へ `名前 = "キー"` を追加する。 <!-- /coderabbit-ai-generated:v1 -->
2. `crates/screens/wrist/src/face/<種類>.rs` に描画関数（線、円、円弧は `Face::paint` に渡る `design::dial::Pen` で描く） `pub fn キー(f: &Face) -> Div` を実装する。`f.awake` が 0 のとき（AOD）は時と分だけを出し、0 から 1 へ移る間に残りの要素を出す。出し方はほかのデザインと重ならないものにする。
3. `crates/screens/wrist/src/face.rs` の `dial` 関数内の `match` 式へ分岐を追加する。
4. ルートの `locales/<言語>/app.toml` の `[watch.design]` テーブルへ表示名を追加する。
