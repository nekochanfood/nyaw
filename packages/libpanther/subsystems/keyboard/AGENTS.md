# libpanther/subsystems/keyboard

層: 1 Subsystems

仮想キーボードの配列定義データ（xkeyboard-config）、キートップの文字マッピング、および修飾キー・トグル状態の管理を担当する。OS に対する直接の入力注入は行わない。

## キーボード機能の責務分離

仮想キーボード関連の処理は、関心事に応じて以下の 3 つの階層に分離されている。

1. **配列データと文字解決 (`libpanther/subsystems/keyboard`)**:
   - xkeyboard-config 由来の配列データベース（`Database`）を保持する。
   - 押下されたキースキャンコードから文字および修飾キー状態（`Stroke`）を算出する純粋な計算処理を担う。
   - 配列定義ファイルの走査にはディスク I/O を伴うため、プロセスで共有するデータベース（`shared`）を本サブシステムが保持する。待たずに使う側は `loaded` で読み込み終えたものだけを受け取る。UI は起動時に `preload` でバックグラウンドスレッドからの読み込みを始め、キーボードの表示時に `shared` を参照する。
2. **OS 入力注入と IME 監視 (`libpanther/subsystems/os::keyboard`。Linux の送信先は `libpanther/subsystems/desktop`)**:
   - OS 側で前面化されているアプリケーションのキーボード配列や IME 状態を監視する（`Watcher`）。Linux では表示サーバーとの接続が要るため、`desktop` が送信先を実装し、配列データベースを使ってコンポジタの配列を特定する。
   - カーネルからの要求（`PanelCommand::TypeToOs`）に基づき、仮想キーストロークを OS 側へ直接注入する。
3. **キーボード UI とルーティング (`crates/ui::keyboard`)**:
   - 仮想キーボードパネル（`KeyboardView`）の描画と、入力先パネルへのルーティング（`InputRouting`）を行う。
   - GPUI 内部のテキスト入力欄への配送（`focus_input`）と、デスクトップ配信パネルに対する OS キーボード呼び出し（`toggle_os_keyboard`）を調停する。

## 主な公開 API

```rust
Database;        // 配列データベース（xkeyboard-config の保持）
Keyboard;        // キーボードインスタンスとレイアウト状態
Layout;          // 配列の名前、変種、説明、その配列で書く言語（ISO 639-3）
Stroke;          // 打鍵結果（生成文字、修飾キー状態）
KeyboardType;    // キーボード種別（Full, Tenkeyless, Compact）
Legend;          // キートップの刻印（Keyboard::legend）
KeyIcon;         // 文字ではなくアイコンで表すキー（Keyboard::icon）
Latch;           // 修飾キー・ロックキーの状態（Keyboard::latch）
```

## キーの並び（`geometry.rs`）

`Keyboard::keycaps(kind, stretch)` はキーの位置と大きさ（1u）を返す。どの種類も F キーの段があり、組の間を空けずに詰めて並べ、数字の段との間も空けない（Esc と F1〜F12 の 13 キーでは文字のキーの塊の幅 15u に 2u 余る。この右端の 2u は、UI がキーの形の地球儀のキーと閉じるボタンに使い、`stretch` で右端を伸ばすと閉じるボタンも一緒に伸びる）。文字のキーの塊と移動キーの塊の間、移動キーの塊とテンキーの間は、それぞれ 0.5u 空ける。`stretch` は Enter が 6 角形（ISO / JIS。`Keyboard::stepped_enter`）のときだけ効き（0〜`MAX_STRETCH` の 1u に収める）、Enter の右側と、同じ右端に並ぶ Backspace・右 Shift・右 Ctrl を伸ばし、その右のキー（矢印・ナビゲーション・テンキー）を右へずらす。F キーの段は伸ばさない。幅は `Keyboard::width(kind, stretch)`。

## キートップの刻印（`legend.rs`）

`Keyboard::legend` は、キーに刻印する字を役割ごとに返す。配置（どこにどの大きさで置くか）は UI（`ui::keyboard`）が決める。

- **主（`main`）**: 今の状態で入力される字（`Keyboard::label`）。今の状態で文字を入力しないキーは名前を持つ。ほかの水準にも字が無いキー（Tab・Enter）は補助の字を持たないが、ほかの水準に字があるキー（`lv(apostrophe)` の AltGr のラッチ `AC11`）は Shift と AltGr の字を持つ。スペースキーは無地（空）。テンキーは Num Lock の状態によらず数字（小数点と区切り記号を含む。`de(neo)` の小数点キーは区切り記号を主、`Del` を角に置く）。スペースキーはキーコード（`SPCE`）で見分け、通常時に別の字を入力する配列でも無地にする。テンキーは、キーの名前が `KP` で始まる物理的なテンキーのうち、修飾キーを押していない状態か Num Lock 中のどちらかの字の記号名が `KP_` で始まるキーとして見分ける（`de(neo)` の `AC07` は Num Lock の水準で `KP_4` を入力するが、文字のキーとして今の字を刻印する）（`fr(mac)` の小数点キーは、Num Lock を外すと `comma` を入力する）。どちらも AltGr などの修飾キーの状態で刻印を変えない。
- **Shift（`shift`）**: Shift を切り替えたときの字。英字の大文字・小文字の組は重ねて出さない。
- **角（`corner`）**: テンキーの角に寄せる字。主と違う、もう一方の状態（Num Lock の有無）の字で、ふつうは移動の機能（`Home`・`PgUp`・`Del` 等）。通常の水準が文字を入力する配列では、その文字になる（`fr(mac)` の小数点キーは、主が `.`、角が `,`）。
- **AltGr（`alt_gr`）**: 今の状態に AltGr を加えたときの字（ISO 配列の刻印）。ふつうは第 3 水準の字で、Shift 中は Shift と AltGr の字（第 4 水準。tw の `AE06` は曲折アクセントではなくキャロン）になる。AltGr が効いている間は主に出るため持たない。
- **別の文字体系（`script` / `script_shift`）**: 日本語の配列はかな（XKB のかなはカタカナのため、JIS のキートップと同じくひらがなに直す）、かな入力の配列（`jp` の `kana` と、それを取り込む `mac`）は英字、文字キーの過半がラテン文字でない配列（キリル文字・ギリシャ文字・ヘブライ文字など）は英字（`us` の配列）を併記する。韓国語の配列（`kr`）は、XKB の配列にハングルの割り当てが無いため、韓国のキーボードの刻印の標準である 2 ボル式（KS X 5002）の表からハングルの字母を併記する。`scripted` は、キーボードが併記する配列のテンキー以外のキーに立つ（併記する字の無いキーや、無地のスペースキーにも。UI が配置を揃えるため）。
- 字はデッドキーも見える形（`dead_acute` → `´` 等）で返し、ゼロ幅の書式文字や改行しない空白など、刻印しても見えない字は略号（`ZWNJ`、`NBSP` など）で返す。略号を決めていない見えない字は出さない。
- **変換エンジンの字母**: `Keyboard::set_letters` に、変換エンジンがキーから受け取る字母（`ime::Engine::letters`）を渡すと、配列の文字体系の代わりにそれを併記する。打つ字で対応づけるので、英字の場所が違う配列でも合う。主の字は配列のもののままにする（US 配列のキーボードは、US 配列に見える）。

`Keyboard::label` の名前は、キーに収まるよう省略形にする（`Insert` → `Ins`、`Prior` → `PgUp`、`Print` → `PrtSc`、`Num_Lock` → `NumLk` など）。

`Keyboard::icon` は Tab・Caps Lock・Shift・Backspace・Enter・Menu・半角/全角を返す（UI は名前の代わりにアイコンを描く）。JIS 配列の英数キーは Shift で Caps Lock になるため Caps Lock を返す。`Keyboard::corner_label` は、字のまま角に寄せるキー（Esc・Ctrl・Alt・AltGr・Super・Meta・Hyper・Num Lock・JIS の無変換・変換・かな・韓国語の 한/영・한자）の名前を返す。`Keyboard::bottom_label` はファンクションキー（F1〜F35）と矢印キーの上の 9 キー（PrtSc・ScrLk・Pause・Ins・Home・PgUp・Del・End・PgDn）の名前を返す（UI は下の中央に刻印する）。テンキーの移動の機能は含まない。キーの種類は修飾を除いた記号で見分け、名前は今の状態の記号から取る（jp で Alt を押すと PrtSc の位置に `Execute`）。`Keyboard::is_character` は文字のキー（修飾キーなし・Shift・Num Lock のどれかの状態で、制御文字でも空白でもない字かデッドキーを入力するキー。英字・数字・記号とテンキーの数字）を見分ける（UI は文字のキーとそれ以外のキーで色を分ける。スペースは、通常時に字を入力する配列（`bt`）でもキーコード（`SPCE`）で見分けて文字のキーに含めない）。`Keyboard::has_lock_indicator` は固定を点で示すキー（Shift・Caps Lock・JIS の英数・Num Lock・Scroll Lock）を見分ける。`Keyboard::latch` は Shift の単押し（次の 1 打だけ）を `Once`、二度押しを `Locked`、Ctrl・Alt 等の押下中を `Once`、ロックキー（Caps Lock・JIS の英数・Num Lock・Scroll Lock）のロック中を `Locked` として返す。Shift のキーは、Shift を除いた状態の記号で見分ける（`Keyboard::is_shift`。de(neo) の左 Shift は Shift と押すと `Caps_Lock` になるが、単押し・二度押し・離す判定、アイコン、点は Shift のまま）。反対側の Shift を押した状態で Caps Lock として押した Shift は、押した時点の役割を覚え、再押下は Caps Lock キーとして離し、点も Caps Lock の状態を示す。Shift の単押しを文字で使い切っても、この Shift は押したまま残る（ほかのロックキーと同じ）。`Keyboard::sync_locks` は OS の Caps Lock・Num Lock に合わせてロックを切り替える。対象は前回から OS 側の値が変わったロックだけで、仮想キーボードで切り替えたロックは、OS の別のロックが変わっても戻さない。JIS 配列の英数キーのように今の状態ではロックを切り替えないキーは、Shift を押した状態で打つ（英数キーの点も OS の Caps Lock に合わせて点く）。そのまま打っても Shift と打ってもロックを切り替えないキー（`us(colemak)` の Caps Lock の位置は `BackSpace`）は打たず、仮想側のロックはそのままにする。押下中のキーは、先に離してから打つ。

配列データ・刻印・修飾キー状態（`Latch`）を変更するときは、先に [virtual-keyboard-layouts](../../../../.agents/skills/virtual-keyboard-layouts/SKILL.md) を読む。
