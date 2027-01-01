---
name: virtual-keyboard-layouts
description: 仮想キーボードの配列データベース（xkeyboard-config の `Database`・非同期 `preload`/`shared`/`loaded`）、キー寸法と `stretch`（ISO/JIS の六角形 Enter）、キートップ刻印（`legend`・`main`/`shift`/`corner`/`alt_gr`/`script`・`label`・`icon`・`is_shift`・`is_character`・`latch`・Shift の単押し/二度押し/ロック遷移・`sync_locks`）、キーボードの言語・種類カタログ、入力先ルーティング（nyaw 入力欄・伏せる欄・OS の入力欄への `ComposeToOs`/`TypeToOs`）の実装・変更・レビューで必ず使う。「仮想キーボードの配列を足して」「キートップの刻印が違う」「AltGr の刻印」「かな・ひらがな・ハングル併記」「NumLock でテンキーの刻印が変わる」「Shift の単押しと二度押し」「Caps Lock の同期」「Enter の伸びる量」「キーボード DB の読み込みで UI が固まる」「OS の配列に戻すとロックが戻る」「伏せる欄の変換」「地球儀のキーの一覧」などの依頼や、`libpanther/subsystems/keyboard`・`apps/nyaw/crates/virtual_keyboard` を編集するときに使う。
---

# virtual-keyboard-layouts

仮想キーボードの配列データ・刻印計算・修飾キー状態（Latch）・レイアウトの決め方と入力先ルーティングの規約を定める。キーの押下・刻印の判定は **位置（キーコード番号）ではなく今の状態での役割（keysym・シンボル名）**で行う点が全体を通じた原則。

## 最初に読む正本

- `packages/libpanther/subsystems/keyboard/AGENTS.md` と `src/lib.rs`・`src/legend.rs`・`src/geometry.rs`（`latch`・`legend`・`icon`・`stretch` の実装）
- `apps/nyaw/crates/virtual_keyboard/AGENTS.md`（`virtual_keyboard` の層と責務、キーボードの決め方、IME とのやり取り、ファイル構成）

## 1. 3 層の責務分けと配列データベースの非同期読み込み

- **配列データと文字解決（`libpanther/subsystems/keyboard`、層 1）**: xkeyboard-config の配列データベース（`Database`）を保持し、スキャンコードと修飾状態から打鍵結果（`Stroke`）を計算する純粋な計算層。**OS への入力注入は行わない**。ライセンスは Panther（`MIT OR Apache-2.0`）。
- **OS 入力注入と OS の配列・IME 監視（`subsystems/os::keyboard` の `Watcher`、Linux の送信先は `desktop`）**: OS 側の配列や IME の監視・`PanelCommand::TypeToOs` に基づく OS へのキー注入を担当する。
- **キーボード UI とルーティング（`crates/virtual_keyboard`。`ui` が `ui::keyboard` として公開）**: 画面クレートは `ui` 経由で参照する。`virtual_keyboard` クレート自体は **`ui` に依存しない**（フレームループからの通知は `ui` の `Nyaw` が受けて `panel_closed`・`ime_event` 等を呼ぶ形）。配列データ・刻印計算・変換エンジンを自分で持ち直さず、それぞれ `subsystems::keyboard`・`subsystems::ime` に任せる。
- **`Database` の読み込みはブロックしない**: xkeyboard-config の配列ファイル走査にはディスク I/O と解析を伴うので、**UI の render やメインスレッドから `Database::load()` や `shared()`（`OnceLock` の `get_or_init` で初回ロードを待つ関数）を直接呼ばない**。使い分けは次のとおり:
  - `keyboard::preload()`: 起動時に **別スレッド**（`thread::spawn`）で `shared()` を読み始める関数。UI 起動時に一度呼ぶ。
  - `keyboard::loaded() -> Option<&'static Database>`: **待たずに**、読み込みが済んでいて成功した場合だけ `Some` を返す（未読込・読み込み失敗時は `None`）。UI の描画や即時処理から参照するのはこれ。
  - `keyboard::shared() -> &'static Result<Database, String>`: 未読込ならその場で `Database::load()` を実行して **待つ**（裏で `preload` が走っていても読み込み完了まではブロックする）。メインスレッドや UI のキーイベント処理で呼ぶと固まるので避ける。

## 2. 配列の決め方・キーボードの種類・カタログ（`virtual_keyboard`）

- **`LayoutSource` の使い分け**: OS キーボード（`KeyboardMode::Persistent`）は選ぶまで OS の配列に従う（`LayoutSource::System`）。nyaw の入力欄用キーボード（`KeyboardMode::Transient`）は OS の配列に従わず、nyaw のキーボード一覧（`preferences::Keyboards`）で選んだもの（`LayoutSource::Own`）にする。
  - OS キーボードの一覧には「OS の設定に合わせる」項目を **先頭**に出し、他アプリの入力欄へ変換文字を出せる環境（`ime::desktop` が `Supported`）ではその下に nyaw のキーボード一覧も並べる。nyaw のものを選んで `LayoutSource::Own` にするときは `preferences` の `os_own_keyboards` に残す（登録の要らない Linux では設定画面の `setting-desktop-ime` スイッチでも切り替わりうる）。OS の設定に合わせる項目を選べば `LayoutSource::System` に戻る。
  - 選択肢の一覧が無いときの初期一覧は `catalog::keyboards` が OS の配列と画面の言語から **一度だけ**作り、以後 OS の配列を変えても作り直さない（利用者の選んだ項目を消さない）。
- **地球儀のキーと閉じるボタン**: 地球儀のキーは配列データに含まれず、`view.rs` の `keycaps` が F12 と閉じるボタンの間に足す。押すとキーボードの種類一覧を浮かべて切り替える。
- **キーボードの種類の追加**: 一覧の 1 項目は **言語・種類（`preferences::KeyboardForm`）・変換エンジン**の組。種類（例: フルサイズ・テンキーレス・コンパクト以外の新しい種類）を足すときは、`preferences` の列挙子を足し、`catalog.rs` で対象の言語にその種類を加える。設定画面や地球儀の一覧は項目の中身を個別に条件分岐せず名前関数 `form_name` で表示する（種類名を表示側にハードコードしない）。フルサイズ・テンキーレス・コンパクトという分類（`KeyboardType`）は XKB の配列の種類に当てはめる。言語の一覧は `locales/languages.json` や `Layout` の言語コード（ISO 639-3）の正本に従い、キーボード言語コードを `ja` 等の言語タグと混同して直書きしない。

## 3. キーの寸法・`stretch`・パネル幅（`geometry.rs`・`Keyboard::stretch`・`width`）

- `KeyboardType` は `Full`・`Tenkeyless`・`Compact` で、どの種類も F キーの段（Esc と F1〜F12 の 13 キー）を持つ。F キーどうしの組間や数字の段との間に隙間は空けず詰める。メインの文字ブロックの幅は 15u で、F キー 13 キーとの差の右端 **2u** は UI が地球儀キーと閉じるボタンを置く場所になる（`stretch` で右端を伸ばしても **F キーの段は伸ばさない**ので閉じるボタン側の余白と整合させる）。文字ブロックと移動キー（ナビゲーション）ブロックの間、移動キーとテンキーの間にはそれぞれ **`0.5u` 空ける**。
- **右端を伸ばす量 `Keyboard::stretch(stretch)` の正確な条件**:
  - `stepped_enter()`（Enter が ISO / JIS の 6 角形・2 段の Enter であること）が真で、かつ引数 `stretch.is_finite()` なら **`stretch.clamp(0.0, MAX_STRETCH)`**（`MAX_STRETCH = 1.0`）。`NaN` や `±inf` は `is_finite()` が偽なので **`0.0`** になる（`.clamp` だけでは `NaN` が残るため `is_finite` の確認が必須）。
  - 長方形の Enter（ANSI 等）では設定値がいくらでも **`0.0`** を返す（設定値をそのまま保存したまま計算だけで 0 にする）。
- 伸びる量 `s` に対して: Enter の右側と **同じ右端に並ぶ** Backspace・右 Shift・右 Ctrl を `s` 分だけ伸ばし、その右にあるキー（矢印・ナビゲーション・テンキー）は `s` 分だけ右へ移動させる。キーの大きさの単位（1u の px 換算）自体は変えない。
- `width(kind, stretch)` は **`kind.width() + self.stretch(stretch)`**。パネルの幅はこの並びの幅（`KeyboardView::width_for`）に合わせ、配列を切り替えて `stepped_enter` の有無や幅が変わったときはパネルの解像度・ウィンドウサイズを合わせ直す（`PanelCommand::Resize` 等 — キーのピクセルサイズは変えずキー数と `stretch` に応じた論理幅へ合わせる）。閉じるボタンは地球儀キーの右、メインキーの右端列（1u + `stretch` 分）・F キー段の高さに置く。

## 4. キートップの刻印（`legend.rs` の `Legend` と `label`・`icon`・角・下の名前）

`Keyboard::legend` は配置を持たず **字の内容だけ**を返し、どこにどの大きさで置くかは UI（`virtual_keyboard` の `legend.rs` / `view.rs`）が決める。各欄の意味を入れ替えない。

- **`main`（主の字）**: 今の修飾状態で入力される字（`Keyboard::label`）。文字を入力しないキーは名前（`Tab`・`Enter` 等）。ほかの水準に字があるキー（例: `lv(apostrophe)` の AltGr ラッチ `AC11`）は Shift・AltGr の字も持つが、Tab・Enter のように全水準で文字を出さないキーは補助の字を持たない。
  - **スペースは常に無地（空文字）**: キーコード **`SPCE`** で見分ける。`bt` 配列など通常時に別の字（U+0F0B 等）を入力する配列でも `label`／`is_character` でスペース扱いにせず無地にする。`label` ベースの内部表記では `symbol_label` が `"space"` を `"Space"` にするため、スペース無地はキーコード `SPCE` 判定で行う点に注意する。
  - **テンキー**: Num Lock の状態によらず数字・小数点・区切り記号（`fr(mac)` の小数点キーは主が `,` の構成ではなく区切り記号を主・移動機能を角に置く構成もある — 実際の値は配列の水準で決まる）を表示し、修飾キーで主の刻印を変えない。**テンキーの見分け方（`keypad`）**: キー名が物理テンキーの `KP` で始まるだけでなく、**修飾を押していない状態か Num Lock 中のどちらかの記号名が `KP_` で始まる**こと。`de(neo)` の `AC07` のように Num Lock 水準で `KP_4` を出すが文字のキーであるものを物理テンキーに含めない。アイコン（`icon`）の判定でもテンキーは修飾を押していない状態（`NONE`）か Num Lock の状態の記号名を使う（例: `KPEN` の第 8 水準に字が無くても `Enter` アイコンにする）。
- **`shift`**: Shift を切り替えたときの字。**英字の大文字・小文字の組は重ねて出さない**（大文字を主にしている場合は小文字だけを出す等、ペアの重複を作らない）。
- **`corner`（角の字）**: テンキーで Num Lock の有無の **もう一方の状態**（ふつう `Home`・`PgUp`・`Del` 等の移動機能）を角に出す。`fr(mac)` の小数点キーのように通常の水準が文字を入力するものはその文字になる。
- **`alt_gr`**: 今の状態に AltGr（`ISO_Level3_Shift`）を足したときの字（第 3 水準。Shift と組み合わせた第 4 水準も状態に応じる）。AltGr が既に効いている間は主に出るので `alt_gr` は持たせない（重複させない）。
- **`script` / `script_shift`（別の文字体系の併記）**:
  - 日本語の配列はかなを併記するが、XKB のかな記号はカタカナなので **ひらがなに変換する**（`hiragana` 関数 — `legend` 内で `kana(t, true)` のように変換している箇所を確認）。`jp` の `kana` やそれを取り込む `mac` など **かな入力の配列は英字**を併記する。
  - 文字キーの過半がラテン文字でない配列（キリル・ギリシャ・ヘブライ等）は `us` の配列の英字を併記する。
  - **韓国語（`kr`）**: XKB の配列にハングルの割り当てが無いため、`Keyboard::legend` の XKB 記号だけからハングルを探すのではなく、韓国キーボード刻印の標準 **2 ボル式（KS X 5002）の表**から字母を併記する。
  - `scripted` フラグは併記する配列の **テンキー以外のキー**に立つ（併記する字が無いキーや無地のスペースにも。UI が刻印の配置枠を揃えるために使うので、`script` が `Some` のキーだけに立てるのではない）。
  - 値の絞り込み: 別体系の併記字は `shift` や `alt_gr`・`main` と重複する字や英字の大小ペア（`case_pair`）を除外してから決める（`legend.rs` の `.filter(|t| differs(t, ...))` の条件を消さない）。
- **`set_letters`（変換エンジンの字母の上書き）**: IME のエンジンがキーから受け取る字母（ハングル・注音・倉頡等）を `Keyboard::set_letters` で渡すと、配列の文字体系の併記の代わりにエンジンの字母を出す。対応づけは **打つ字の対応**で行うので US 配列以外の並びでも合う。主の刻印（`main`）は配列のまま（US 配列の見た目を維持）にする。
- **デッドキーと見えない字**: デッドキーは見える形（`dead_acute` → `´` などの可視形）で返す。ゼロ幅結合子・方向制御・異体字セレクター・ソフトハイフン・`NBSP`・制御文字や改行などそのまま描いても見えない字は、決まった略号（`ZWNJ`・`NBSP` 等）で返し、略号を決めていない見えない字は出さない（空にする）。
- **省略名とシンボル名の `label`**:
  - `Keyboard::label` はキーに収まるよう省略形にする（`Insert`→`Ins`、`Prior`→`PgUp`、`Print`→`PrtSc`、`Num_Lock`→`NumLk` など）。内部の `symbol_label` の基本対応は次のとおり（勝手に変えない）: `VoidSymbol`/`NoSymbol`→`""`（空）、`space`→`"Space"`（UI のスペース無地処理とは別）、`Tab`/`ISO_Left_Tab`→`Tab`、`Return`/`ISO_Enter`→`Enter`、`BackSpace`→`"⌫"`、`Shift_L`/`Shift_R`→`Shift`、`Control_L`/`Control_R`→`Ctrl`、`Super_L`/`Super_R`→`Super`、`Hyper_L`/`Hyper_R`→`Hyper`、`Meta_L`/`Meta_R`→`Meta`、`Alt_L`/`Alt_R`→`Alt`、`ISO_Level3_Shift` 系→`AltGr`、`Kana_Lock`/`Kana_Shift`→`かな`、`Caps_Lock`→`"Caps Lock"`、`Num_Lock`→`NumLk`、`Scroll_Lock`→`ScrLk`、`Zenkaku_Hankaku`/`Kanji`→`Han/Zen`、`Muhenkan`→`無変換`、`Henkan_Mode`→`変換`、`Hiragana_Katakana`→`かな`。名前が長い記号は既存のテーブルに合わせて短い表示名にする。

### `icon`・`corner_label`・`bottom_label`・`is_character`・修飾判定の対象

- **`Keyboard::icon` を返すのは文字ではなくアイコンで描くキーだけ**: `Tab`（`Tab`/`ISO_Left_Tab`）、Caps Lock（`Caps_Lock`・`Eisu_toggle` — JIS の英数は Shift で Caps Lock になるので Caps Lock アイコン）、Shift（`is_shift` なら `Shift` — 後述の `de(neo)` でも Shift アイコン）、Backspace（`BackSpace`）、Enter（`Return`/`KP_Enter`/`ISO_Enter`）、Menu（`Menu`）、半角/全角（`Zenkaku_Hankaku`/`Kanji`）。それ以外は `None` を返し、UI は `label` や角の名前を描く。
- **`corner_label`**（角にそのまま文字で置くキー）: `Escape`・`Control_L`/`R`・`Alt_L`/`R`・`Meta_L`/`R`・`Super_L`/`R`・`Hyper_L`/`R`・`ISO_Level3_Shift`・`Mode_switch`・`Num_Lock`・`Muhenkan`・`Henkan_Mode`・`Hiragana_Katakana`・`Hangul`・`Hangul_Hanja` は常に対象。`ISO_Level3_Latch`/`ISO_Level3_Lock` は **Shift・AltGr・script の各字がすべて無いキーに限って**対象になる。
- **`bottom_label`**（下の中央に置く名前）: ファンクションキー（`F1`〜`F35`）と **矢印キーの上に並ぶ列の 9 操作**（`Print`/`Sys_Req`・`Scroll_Lock`・`Pause`/`Break`・`Insert`・`Home`・`Prior`・`Delete`・`End`・`Next` で、`base_symbol_name` に対する一致）で、**テンキーの移動機能（`KP_Home` 等）は含めない**。キーの見分けは修飾を除いた記号名（`base_symbol_name`）で行い、表示する名前は現在状態の記号から `label` を取る（`jp` で Alt を押すと `Print` の位置に `Execute` のラベルが出る）。
- **`is_character`**（文字のキーかどうか）: まず **`SPCE` キーコードなら `false`**（`bt` 等でも除外）。それ以外のキーで、`ModifierMask::NONE`・`SHIFT`・`MOD2`（Num Lock）の **3 つの水準のどれか**の記号が、`keysym.char()` があって **`!c.is_control() && !c.is_whitespace()`**（制御文字・空白でない字）または記号名が **`"dead_"` で始まる**（デッドキー）なら `true`。テンキーの数字・演算子もここに入る（UI はこれで文字キーとそれ以外の色を分ける）。AltGr（第 3・第 4 水準）だけに字があるキーを文字キーとみなす条件には含めない（上の 3 水準で判定する）。
- **`is_shift`（Shift キーかの判定）**: 現在の修飾マスクから **`SHIFT` ビットだけを外した状態の記号名**を引き、それが `"Shift_L"` か `"Shift_R"` なら `true`。現在の状態の記号名だけで判定してはいけない（`de(neo)` の左 Shift は Shift 中に `Caps_Lock` になるが、Shift を外した記号は `Shift_L` なので Shift キーのまま扱う必要がある）。この判定を使うのは `icon`（Shift アイコン）、`latch`、ロックの点表示、Shift の単押し/固定/解除、修飾キー一覧 `held_modifiers` であり、**Shift を押している間だけ `Caps_Lock` になる特殊配列で Shift の機能が消えないための仕組み**である。
- **`has_lock_indicator`**（固定状態を点で示すキー）: Shift・Caps Lock・JIS の英数（`Eisu_toggle`）・Num Lock・Scroll Lock（Shift は上の `is_shift` で判定して特殊配列でも点が出るようにする）。

## 5. `Latch` の値と Shift・修飾キーの状態遷移（`legend.rs`・`lib.rs`）

### `Keyboard::latch(code) -> Latch`（`Off` / `Once` / `Locked`）の正確な判定順

1. **Shift のキーで、かつ `held_as_caps` でない**（`is_shift(code) && !is_held_as_caps(code)`）: `self.is_on(code)`（今押しっぱなしか）と `self.shift_once` で決める。
   - 押していない `(is_on = false, ...)` → **`Latch::Off`**（`shift_once` が残っていても押していなければ `Off`）。
   - 押していて `shift_once == true` → **`Latch::Once`**。
   - 押していて `shift_once == false` → **`Latch::Locked`**。
2. **`held_as_caps`（別の Shift を押しながら押して Caps Lock として保持している Shift）**: `is_shift` の枝より後でなく **`held_as_caps` の条件を見て**、`mods_locked` の `LOCK` ビット（`ModifierMask::LOCK`）が立っていれば `Latch::Locked`、立っていなければ `Latch::Off` を返す（Shift の `Once` にはしない）。
3. **ロック系のキー**（`symbol_name` で判定）:
   - `"Caps_Lock"` または **`"Eisu_toggle"`**（JIS 英数） → `mods_locked` の `LOCK` ビットが立っていれば `Locked`、なければ `Off`。
   - `"Num_Lock"` → `mods_locked` の `MOD2` ビットが立っていれば `Locked`、なければ `Off`。
   - **`"Scroll_Lock"` → ロックマスクではなく `self.is_on(code)`（押下状態そのもの）が真なら `Locked`、偽なら `Off`**（他のロックキーと見るビット・値が違う点に注意）。
4. **上記のロックキー以外のキー（Ctrl・Alt 等の非ロック修飾キー）**: 今押している（`is_on`）なら **`Latch::Once`**、押していなければ **`Latch::Off`**。

### Shift のクリック状態機械（`click` と `release_toggles`）

- `Keyboard::click` の `caps` 判定: そのキーが既に `held` に入っていれば `held_as_caps` に含まれるかどうかを見て（**押した時点の役割を記憶する**）、押していない場合は現在のシンボルに `"Caps_Lock"` があるかで決める。`shift` は `is_shift(code) && !caps`。
- **Shift が既に Shift として押されている最中にもう一度 Shift をクリック**したとき（`shift` で、かつ `held` に `held_as_caps` 以外の Shift がいる場合）:
  - `self.shift_once` が `true`（1 回目の単押し状態）なら **`self.shift_once = false` だけにして（`held` には残したまま）`return None`**（`latch` 上は押しっぱなし `Once=false` で **`Locked`** になる。二度押しで固定）。
  - `self.shift_once` が `false`（既に `Locked`）なら **`release_toggles(true)`** を呼んで Shift を離し `Off` に戻す。いずれもこのクリック自体は `Stroke` を返さない（`None`）。
- **新しく Shift を押したとき（トグルのキーで `is_toggle` が真）**: `event(Down)` して `held` に追加し（`held_as_caps` に残っていた古い自分のエントリは `retain` で外す）、`caps` なら `held_as_caps` に入れる。`shift` なら **`self.shift_once = true`** にして `None` を返す（この時点では `latch` は `Once`）。
- **文字などの非トグルキーを押したとき**: ストロークを計算してから他の `held` のキーに `used = true` を付け（組み合わせに使ったフラグ）、キーの Down・Up を送り、戻り値として `Some(stroke)` を返す（ただし押していないロック解除や既に `used` の修飾キーの再押下では `stroke` を返さない）。
  - 打ったストロークの後の後始末: **`stroke.shortcut()` が真（Ctrl や Super とのショートカット操作）なら `release_toggles(false)`**（Shift と、ロックキー以外の押しっぱなし修飾キー＝Ctrl 等を離す。`held_as_caps` の Shift や Caps/Num/Scroll Lock の状態は残す）、**それ以外で `self.shift_once` が真なら `release_toggles(true)`**（**Shift だけを離し、Ctrl など他の非ロック修飾キーは押したまま残す**）する。`release_toggles` は最後に `self.shift_once = false` にする。
  - つまり **Shift の単押しは文字キー 1 打で使い切って解除され、Ctrl 等と一緒に使ったときも Shift だけを離して Ctrl は残る**（Shift を押しっぱなしで打鍵が続くケースと区別する）。

## 6. OS のロック状態との同期（`sync_locks` と `adopt_locks`）

- `Keyboard::sync_locks(caps, num)` は **OS 側の Caps Lock・Num Lock の値が「前回の OS の値（`self.system_locks`）から変わったロックだけ」を仮想側に合わせる**。処理後に `self.system_locks = (caps, num)` で前回値を更新する（OS 側を追跡する記録変数を忘れて毎回更新しないと差分判定が働かない）。
  - 比較相手は「前回の OS の値」ではなく **今の仮想側のロック状態（`mods_locked` の該当ビット）が OS の目標値と違うか（`differs`）**である。これにより、仮想キーボードで先に Caps Lock を入れておいたあと OS が遅れて同じ状態に追い付いただけの変化では、打鍵して解除してしまうのを防ぐ。
  - 各ロックの同期手順: OS の値が変わり、かつ仮想の状態と違うとき、そのキーが `plain`（Shift を押していない状態でそのロックに切り替わるか）・`shifted`（`mods | SHIFT` の状態で切り替わるか）のどちらかで切り替わることを確認する。**どちらでも切り替わらない配列（例: `us(colemak)` で Caps Lock 位置が `BackSpace` になっている等）なら何もせず `continue` して仮想側のロックを維持する**（勝手に BackSpace を打たない）。
  - 切り替わるキーのうち `plain` が偽で `shifted` が真（JIS の英数キー等）は **`Shift`（`self.keys.get("LFSH")`）を押してからそのキーを打つ**（Shift を Down → キーを Down・Up → Shift を Up）。
  - **そのキーが仮想側で押したまま（`self.held` に存在）なら、先に `held` から外して `event(key, Up)` で離してから確認する**。離した結果 `!differs(self)`（既に OS の状態と一致）になったら打鍵せずに `continue`（押している間はロック解除の効果が出ず、離したときに解除されるタイプのキーで二重解除しないため）。離してもまだ違うときだけ（必要なら Shift を添えて）キーを打つ。
- `adopt_locks(caps, num)`（OS の配列に切り替え直したとき等に、仮想で変更したロックも OS の値へ合わせ直す関数）は、`system_locks` に **`(!caps, !num)`（意図的に反対値）** をセットしてから `sync_locks(caps, num)` を呼ぶ実装になっている。これにより「OS の値が変わっていなくても」差分判定が必ず働いて現在の仮想ロックを OS の状態へ強制的に合わせられる。`reset` も同様に `system_locks` を初期化してから `sync_locks` で現在の OS ロックを反映させ直すので、この順序を崩さない。

## 7. 入力先ルーティングと IME・OS への出し方（`virtual_keyboard` の規約）

- **入力欄の表示と確定の順**:
  - nyaw の入力欄に対して文字を入れるときは、まず `focus_input`（伏せる欄は **`focus_secret_input`**）を呼んで欄をフォーカスさせ、文字は `field_text`（`FieldText`）で表示する。確定した文字列は他の打鍵と同じく **`KeyDownEvent` の `key_char`** として欄へ届く。1 回の押下で複数文字の確定文字列が届くことがあるので 1 文字前提で切り詰めない。
  - **変換中の文字列（未確定の preedit）は入力欄の値（`field_text` の値本体）には入れず**、値の後ろに下線付きの表示として出す（値に混ぜてしまうと確定時や次の変換で二重になる）。
  - **欄を移る・キーボードを替える・キーボードを閉じる**ときは、表示していた変換中の文字列を **元の入力欄へ入れて確定してから**移る（または状況に応じた確定処理）。ただし元の欄が画面から消えている（その打鍵を配る先のフレームに描かれていない。gpui の `FocusHandle::is_rendered` で判定。画面変化の直後は先に再描画させ、一時的にフォーカスを元の欄へ戻してから `is_rendered` を確かめる）場合は **どの欄にも入れない**。描かれていない欄へ送ると、打鍵がパネルのウィンドウのルート要素へ届いて誤動作するため。この理由を `notes.md` 等へ書くときも「意図しない書き込みを防ぐため」だけで済ませず、「打鍵がパネルのウィンドウのルート要素へ届いて誤動作する」という経路まで明記する。
  - **伏せる欄（パスワード欄）に打った字は IME（変換エンジン）に渡さない**（候補に出さず・学習もさせないため。エンジンに `Command::Key` を送らず、変換候補も表示しない）。
- **OS で選択中のアプリの入力欄へ出すとき（OS キーボード側）**: 変換は nyaw のエンジンが行い（`ime/os.rs`）、文字列を入れる経路は `PanelCommand` で分ける:
  - 変換した文字列・確定した文字列は **`PanelCommand::ComposeToOs`** で出す（OS のキー注入ではなく直接テキストを挿入する経路）。候補は候補欄に出す。
  - **文字を出さないキーとショートカット（Ctrl/Cmd を伴う組み合わせ等）は `PanelCommand::TypeToOs`** で OS のキー入力として送る。
  - **変換しない（エンジンを通さない）文字もキー入力として打つと OS 側の IME が勝手に変換を始めることがあるため、`TypeToOs` ではなく `ComposeToOs` で直接入れる**。`TypeToOs` を文字の出力に使い回さない。
- **キーボードの開き位置と向き**: `virtual_keyboard` の `KeyboardView` は対象パネルの下部ではなく、**呼び出し（召喚）が行われた瞬間のユーザー頭部前方の操作しやすい位置**に出る。立位ではコントローラ（両手ならその中間点）の少し上で、下端を視線より下・目と手の両方へ適度な仰角を向ける配置。臥位では手に追従せず視界正面のやや下・正面パネルと重ならない位置。起きている間の呼び出し元が頭からの向きで正面から 45° 以上外れている場合は、呼び出し元ではなく顔の正面に合わせる。左右は呼び出し元平面に平行で、ホームポジション（F・J の中間）が呼び出し元の中心に揃うよう配置し、スケール基準は手首を外側へ 22.5° 傾けて最端キーに届く寸法に設定の `keyboard_scale`・`key_gap` を掛けたものにする（これらの位置計算を変えたら設定・AGENTS.md の数値と単体テストも合わせる）。
