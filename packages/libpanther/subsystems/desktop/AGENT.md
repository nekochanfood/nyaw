# libpanther/subsystems/desktop

層: 1 Subsystems

ディスプレイ画面および個別アプリケーションウィンドウの列挙、キャプチャ画像の取得、および OS に対する直接的なタッチ入力の注入を担当する。アプリの解決は [`apps`](../apps/AGENT.md) が担当し、Linux での起動（nyaw の中のコンポジタへの接続設定とプロセス管理）は本クレートが担当する。Linux では OS キーボード（仮想キーボードから OS の入力先への送信）も担う。

Windows 環境では既定で Windows Graphics Capture (WGC) を使う。モニターだけは DXGI Desktop Duplication に切り替えられる。入力には `SendInput` を使う。Linux 環境の方式は「Linux の配信と操作」の節で述べる。Linux で扱うウィンドウは、nyaw の中の Wayland コンポジタで起動したアプリのものだけであり（「Linux の nyaw の中のコンポジタ」の節）、デスクトップのアプリの個別のウィンドウは扱わない。アプリの一覧と起動、アプリ ID から情報を引く `installed_app` は、Linux でも実装している（解決は `apps`、起動は本クレートの `src/linux/apps.rs`）。

## ウィンドウとアプリケーション情報の突合

ウィンドウの所属判定や後継ウィンドウの追跡など、OS 固有の知識（実行ファイル名や拡張子 `.exe` の扱い）を本サブシステムに集約する。

- `app_key(exe)`: 実行ファイル名を正規化して小文字かつ拡張子なしの検索キーを生成する。
- `Source::owned_by(&InstalledApp)`: 指定されたウィンドウが該当アプリケーションに属しているかを判定する（判定の本体は `apps` の `InstalledApp::owns_window`）。
- `Source::replacement` / `Source::successor`: キャプチャ対象のウィンドウが閉じられた際、タイトルやプロセス情報から後継ウィンドウを特定する。

## インストール済みアプリの解決と起動

アプリ ID（Windows は AppUserModelId）からアプリの情報を引く処理は [`apps`](../apps/AGENT.md) が実装し、起動は Windows でも `apps`、Linux では本サブシステム（コンポジタへの接続設定が必要なため）が実装する。`media` と `notifications` は解決に `apps` の関数を呼ぶ。

- `InstalledApps::refresh`: スタートメニューのアプリをすべて列挙する（アイコンを読み込むため数秒かかる）。
- `installed_app(id)` / `app_icon(id)`: 1 つのアプリの情報、またはアイコンだけを引く。
- Linux の `installed_app`（`apps` クレートの `src/linux.rs`）: `.desktop` ファイルを `os::data_search_dirs` の優先順に探す。`<id>.desktop` が無ければ、ファイル名、`StartupWMClass`、名前の順に、大文字と小文字を区別せずに照合する。メディアプレイヤーが申告する名前は、ファイル名と一致するとは限らないためである（`spotify-launcher` で導入した Spotify のファイル名は `spotify-launcher.desktop` である）。ID は他のプロセスが申告する値であるため、`/` を含むものは受け付けない。アイコンは、`Icon` が絶対パスならそのファイルを、名前なら hicolor テーマと pixmaps の PNG を読む。利用者が選んだアイコンテーマと SVG は読まない。`exe` は設定しない。
- `apps_running_outside(apps)`: 渡したアプリのうち、nyaw の外（デスクトップ）ですでに動いているものの ID。Linux では、ブラウザーや Kate のようにすでに動いているプロセスに新しいウィンドウを開かせるアプリは、nyaw から起動してもデスクトップ側に開く。`/proc` のプロセスのうち、表示サーバーにつながっていて（`WAYLAND_DISPLAY` か `DISPLAY` がある）、nyaw の中のコンポジタのものでないものを数え、`Exec` の最初の語（`env` などの前置きは除く）、`StartupWMClass`、ID の最後の語の名前と照合する。他の OS では空。
- `launch(id)`: アプリを起動する。シェルの API は STA を前提とするものがあるため、Windows では STA の専用スレッドで `ShellExecuteExW` を呼ぶ。呼び出し元のスレッド（通知のワーカーは MTA）の COM の初期化状態には依存しない。失敗は呼び出し側に返し、OS のエラーダイアログは出さない（VR から見えないため）。
- Linux の一覧（`apps` クレート）と起動（`src/linux/apps.rs`）: 一覧には、メニューに表示し（`NoDisplay`・`Hidden` でない）、端末の中で動かない（`Terminal=true` でない）アプリケーションの `.desktop` を載せる。`exe` には `StartupWMClass`（無ければファイル名）を入れ、ウィンドウの app_id（`Source::app`）と照合する。起動は `Exec` を引数に分け（引用符を外し、`%f` などのフィールドコードは何も渡さない）、nyaw の中のコンポジタへ接続させる環境変数（表示先、ツールキットの選択、IME。コンポジタが決める `Handle::configure_app`）を付けて実行する。

## 画面・ウィンドウのキャプチャと配信

- **非同期ワーカーによる画像取得**: キャプチャ処理はバックグラウンドスレッドで実行され、メインスレッドは `poll()` を介して最新のフレーム画像のみを非同期に受け取る。OS 側の開始・停止・画像読み出しによってメインスレッドがブロックされることはない。配信を破棄するときはワーカーの終了を上限付きで待つ。portal の許可待ちなどで返らないワーカーは切り離して呼び出し側を止めず、戻ったときにセッションを閉じる。
- **取得レートの上限**: 取得の間隔は、開始時の上限 FPS と、`Stream::set_min_interval` で指定する下限のうち、長いほうに従う。カーネルは毎フレーム、ランタイムの表示周期（`VrBackend::display_interval`）を下限に指定する。メインループは最新の画像だけを使うので、表示より速く取り込んだ画像は使われないまま次の画像に置き換わる。取り込みは VR の垂直同期に合わせていないため、表示より多く取り込む場合と比べて、映る画像が最大で表示の 1 周期ぶん古くなる可能性がある（novr の実測では、取り込みから送出までの時間の中央値はどちらも 6〜7ms だった）。次の取得を待つ間も、届いた画像は最新の 1 枚だけを残して返す。WGC の保持枠は 2 枚で、埋まると後の画像が捨てられ、古い画像を読むことになる。
- **DXGI によるモニターの取得**: `windows/dxgi.rs` が取得元の `HMONITOR` と一致する出力を探し、そのアダプターに作った D3D11 の装置で `DuplicateOutput` を呼ぶ。取得時は入力を待たせないように待ち時間を 0 にする。画面の回転を補正し、表示モード変更などで出力が失効したら同じモニターを開き直す。ウィンドウとメニューは常に WGC を使う。
- **カーソル画像の分離取得**: キャプチャ映像内に OS カーソルを直接焼き込まず（WGC の `IsCursorCaptureEnabled` を無効化）、別スレッドが `GetCursorInfo` からカーソルのビットマップとホットスポット座標を独立して取得する。取得したカーソル画像は `Overlay::set_os_cursor` を通じて VR 空間内のポインタ表示へ反映される。
- **アスペクト比の追従**: パネルは元のキャプチャ解像度のアスペクト比を維持して表示される。ダッシュボードにドッキングしている間は縦方向の寸法が固定され、横幅が比率に応じて追従する。
- **メニューの分離取得**: 右クリックやタイトルバーのメニューは取得元とは別のウィンドウなので、WGC のウィンドウ取り込みの映像には入らない。そこでワーカーが、取得元より手前にある同じプロセスのポップアップ（タイトルの無い `WS_POPUP` のウィンドウ）のうち、取得元に重なるものと、それに重なるもの（はみ出したサブメニュー）を集め、**メニューのウィンドウごとに WGC で取り込んで** `Stream::popups` で渡す（`Popup`）。位置と大きさは取得元の幅・高さを 1 とした値で、取得元の外へはみ出すことがある。画像は事前乗算アルファで、メニューのウィンドウだけが映る。角の丸めの外側や、アプリが影のために持つ余白は透明のまま届くので、切り抜きは要らない。取り込みはメニューが出ている間だけ保ち（D3D の装置は取得元と共用する）、黄色い枠は出さない（`SetIsBorderRequired`）。画面を切り出す方式（`BitBlt`）は透明な所に後ろのウィンドウが写るので使わない。`IncludeSecondaryWindows` は取得元ごと映り、はみ出したメニューが取得元の範囲で切れるので使わない。調べ直す間隔は映像の FPS に合わせるが、FPS を下げていても 33ms ごとには行う。上位層はこれを配信パネルに重ねる子パネルとして描く（[`../../kernel/AGENT.md`](../../kernel/AGENT.md)）。

## OS 入力注入とウィンドウフォーカス制御

- **タッチ接点としての入力注入**: 配信パネルに対するポインタ操作は GPUI のマウス変換を経由せず、左右の手を接点（ID 0 / 1）として扱う。Windows では押した手の操作をマウス入力として送る。手の追跡喪失やパネルの把持開始時にはタッチが自動キャンセルされる。
- **メニューへの入力**: 接点の座標（`Touch`）は取得元の幅・高さを 1 とした値で、はみ出したメニューを指せるよう、取得元 1 つ分外側まで受け付ける。押した所が取得元ではなくても、渡したメニューのウィンドウであれば入力を送る。
- **対象ウィンドウの前面化 (`FocusSource`)**: ウィンドウの配信開始時やダッシュボードでの切り替え時、対象ウィンドウを最小化から復帰させ、`SetForegroundWindow` を通じて OS の入力フォーカスを取得する。この処理も非同期ワーカー側で実行される。
- **未起動アプリの起動ハンドリング**: ランチャーから未起動のアプリを選択した場合、起動プロセスを要求すると同時に起動待機画面（`launch_spec`）を展開する。0.5 秒間隔で新規ウィンドウの出現を監視し、検出された段階で即座に配信へ移行する（20 秒間検出されない場合はタイムアウト表示）。

## 配信で選択した内容のドラッグ

配信を押したまま面の外へ運ぶ操作（アプリが [`StreamGesture`](../../kernel/AGENT.md) として差し込む）のために、選択の読み取り、別の取得元への操作、ゲームへの入力とドロップを持つ。読み取りと入力は `text.rs` の `TextHost` が別スレッドで行う（実装は `windows/text.rs` と `linux/text.rs`）。

- **読む時点（Windows）**: `Stream::selection` は押した直後に呼ぶ。アプリはドラッグを始めると UI Automation の問い合わせに応答しないことがあり、実機のテスト（RichEdit）ではドラッグを終えるまで返らなかった。
- **選択の読み取り（Windows）**: 入力フォーカスのある要素（か親）の TextPattern から、選択した文字と矩形を読む。押した点が矩形の外なら、その選択は返さない。文字が無ければ、押した点の項目（一覧の行、画像、リンク）を使う。見た目は矩形の範囲を画面から写し取る（640×360 画素まで）。ブラウザー（Chromium は 1 回、Firefox は数回かかる）は、問い合わせた後で要素と値を作るので、見つからなければ 150ms ごとに最大 4 回読み直す。
- **リンクの URL（Windows）**: 文字の選択が無く、押した所（かその親 6 段まで）に Hyperlink の要素があれば、その ValuePattern の値（ブラウザーは URL を入れる）を `Selection::text` にする。リンクで囲んだ画像も同じ。画像だけの要素は、従来どおり `Selection::item`（ファイル）にする。Edge、Chrome、Firefox で確認した。
- **選択の読み取り（Linux）**: nyaw の中のコンポジタのウィンドウは、そのアプリの primary selection を読む。ホストの画面は、画面の primary selection を読む。押した点が選択の中かは調べない。見た目は読み取りでは返さず、アプリがドラッグを始めた後に `Stream::drag_image` でアプリのドラッグアイコンを返す（コンポジタのウィンドウだけ）。
- **別の取得元への操作 (`Stream::drag_to`)**: 押した取得元のセッションが、移動先の座標へ接点を送る。ドラッグ＆ドロップそのものはアプリと OS が行う。Windows は実際のマウスを移動先へ動かし、移動先がほかのウィンドウに隠れていれば、フォーカスを移さずに前へ出す。Linux の nyaw の中のコンポジタは、移動先のウィンドウへポインタを送る。コンポジタのウィンドウから X11 の画面へは、離すときに中身を読んで、移動先のウィンドウへ XDND で渡す。ホストの画面からコンポジタのウィンドウへは渡せない。
- **wlroots の画面（`src/linux/wlr_drag.rs`、`src/linux/sway.rs`）**: 別の画面やゲームのウィンドウへは、出力に結び付けない仮想ポインタで動かす。ホストのドラッグの始まりと中身は自分の面でしか扱えないので、出力を覆う透明な layer-shell の面をその間だけ出す（項目かの判定と、コンポジタのウィンドウからのドロップ）。ドラッグの受け取りの口は、面を出たことが届く前に捨てない（ドラッグが取り消される）。ゲームのウィンドウの位置は sway では `swaymsg`、Hyprland では `hyprctl` で調べる。ゲームへは、いったん自分の面で受け取り、ファイルにしてから渡す（X11 は XDND、Wayland はホストのドラッグ）。ドラッグをそのまま移すと、ブラウザーは画像をファイルの一覧として渡さず、GTK の Wayland のアプリからのドラッグは Xwayland のウィンドウに届かなかった。
- **項目の判定**: Windows は、押した所に文字の選択が無く、項目（一覧の行、画像、リンク）があれば `Selection::item` にする。Linux は、nyaw から起動したアプリがドラッグを始めてから、その中身の形式（`text/uri-list`、画像、`application/octet-stream;name=`）で判定する（`Stream::dragging_item`）。残っていた選択の文字は送らない。
- **リンクの URL（Linux）**: ブラウザーのドラッグが `text/uri-list`、`text/x-moz-url`、`text/plain` のどれかに入れた Web の URL を、ゲームへ文字として入力する（`src/linux/text.rs` の `link_of`）。画像そのもののドラッグも画像のアドレスを URL に入れるので、`text/html` の画像のアドレスと同じなら画像として扱う。X11 のブラウザーは HTML や URL を UTF-16 で渡すことがある。nyaw から起動したアプリは離すときに、X11 の画面は `XdndSelection` から読み、sway の画面は自分の面で受け取って読む。
- **文字の入力 (`Stream::type_into`)**: 指定したプロセスのウィンドウを前に出して、文字を貼り付けで入力する。Linux と Windows は、クリップボードを借りて文字を入れ、`Ctrl+V` を 1 回送り、元の中身へ戻す（Linux は `src/linux/paste.rs`、Windows は `src/windows/paste.rs`）。1 文字ずつのキー入力は使わない。配列に無い文字（日本語、絵文字）も、配列やキーコードの空きに依らず届く。改行などの制御文字は空白にする（改行は Enter になり、書きかけの文章が送信される）。1,000 文字まで送る。ウィンドウを前に出せないか、途中でフォーカスが移ったら、ほかのアプリに入力しないようにやめる。貼り付けられない環境（クリップボードを借りられない、`Ctrl+V` を送れない）では、別の方法に切り替えず、エラーを返す。SteamVR のゲームは、Wayland のセッションでも Xwayland のウィンドウを持つ。
  - **クリップボードの借用**: 借りている間の文字には、`x-kde-passwordManagerHint`（`secret`）を付け、Klipper や CopyQ の履歴に残さない（Klipper の履歴の先頭が変わらないことを確かめた）。Wayland（data-control が要る。`wl-clipboard-rs`）では、元の中身を形式ごと（HTML つきの文字、画像を含む）に保存して、同じ形式で戻す。保存する中身は合計 64MiB までで、超えるときは貼り付けない。X11（`arboard`）は、元の中身が文字なら文字を、画像なら画像を戻す（それ以外は戻せないので空にする）。戻す文字にも画像にも、履歴に残さない印を付ける。借用と復元は直列化し、送信側が panic しても戻す。Wayland では保存できない形式があるときは貼り付けない。data-control の無い Wayland（GNOME）でも、X11 側を借りて Xwayland のウィンドウへ貼り付ける。data-control の有無の確認が通信エラーで失敗したときは、クリップボードを変更せずに中止する（結果は覚えず、次回に調べ直す）。借りている間に別のアプリがコピーしていたら上書きせず、その中身を残す。`Ctrl+V` を送ってから 500ms 待って戻す（早く戻すと、元の中身が貼り付く）。元が空だったときは、KDE の Klipper がクリップボードの空を許さず、借りた文字を残すことがある。Windows では、元の中身を形式ごとに保存して戻す（合計 64MiB まで。`CF_BITMAP` などハンドル形式は変換元の `CF_DIB` で戻し、アプリケーション形式が読めないときは貼り付けない（標準形式の変換で読めないものは省く））。保存と借用、確認と復元は、それぞれクリップボードを 1 回だけ開く間に行う。借りている間と戻した後は、`ExcludeClipboardContentFromMonitorProcessing`、`CanIncludeInClipboardHistory`（0）、`CanUploadToCloudClipboard`（0）を付け、履歴・クラウド同期・監視の対象外にする。借りている間にほかのアプリが文字を差し替えていたら、元の中身を戻して上書きしない。復元が内容を変えた後に失敗したら、変更したことを検出できる状態を残し、次に残りを戻せるようにする。
  - **キーを押している時間**: `Ctrl+V` を 60ms 押してから離す。押してすぐ離すと、VRChat（Proton）には届かなかった（60ms で貼り付くことを実機で確かめた。ほかの値は試していない）。
  - **実機のテスト**: `src/text.rs` の `live_typing`（`#[ignore]`）は、デスクトップの X11（Xwayland を含む）に `xterm` を立ち上げ、`type_text` で送った文字列が、そのまま届くかを調べる。ASCII の表示可能な文字すべて、記号、URL、VRChat のチャットの上限（144 文字）、日本語、絵文字、アクセント付きの文字、改行とタブを試す。元のクリップボードが、空、文字、HTML つきの文字、画像のそれぞれで、元の形式のまま戻ることと、Klipper の履歴に残らないことも調べる。前面のウィンドウを切り替えて入力を送るので、操作中には実行しない。`cargo test -p desktop --lib live_typing -- --ignored --nocapture --test-threads=1`。
  - **環境ごとの対応**: 実機で確かめたのは KDE（Wayland、Xwayland のゲーム）と Windows である。Windows は `windows/paste.rs` の実機テスト（借りている間の除外形式と、文字・`CF_DIB` の復元）と、`tests/windows_drag.rs` の case3（RichEdit への貼り付けと、元の文字への復元）で確かめる。`tests/linux_drag.rs` は、同じ流れを X11（Xvfb）と sway で CI が検証する。PR ブランチでは VM（Arch Linux、専用ユーザー）でも実行し、結果が変更前のブランチと一致することを確かめた（VM の環境では一部のケースが失敗するが、変更前も同じ）。sway と wlroots 系は、`swaymsg` で前面にし、`Ctrl+V` を仮想キーボードで送る（`keyboard.rs` の `ctrl_v_wayland`）。X11 のウィンドウマネージャーは `_NET_ACTIVE_WINDOW` で前面にする。GNOME（Mutter）は data-control が無いので、クリップボードは X11 側を借り、`Ctrl+V` は RemoteDesktop portal（`portal.rs` の `ctrl_v_with`）で送る。コードは固定せず、コンポジタの配列から左 Ctrl と v を引く（`keyboard.rs` の `compositor_ctrl_v_codes`）。許可はクリップボードを借りる前に確認し、送る直前に対象ウィンドウのフォーカスを再確認する。XTest のキーは GNOME の Xwayland のウィンドウに届かない（VM で確かめた）。送れるのは Xwayland のゲームだけである。Hyprland は `hyprctl`（`src/linux/hyprland.rs`）で前面にし、data-control と仮想キーボードがあるので sway と同じく送れる（Xwayland と Wayland の両方）。文字入力はフォーカスの移動から復元まで直列化する（`text.rs` の `TYPE_LOCK`）。Wayland ネイティブのゲームへのファイルドロップは、中心が別のウィンドウに覆われていないことを確認してから渡す。
  - **KDE（Wayland）**: Xwayland は、コンポジタのフォーカスが無いウィンドウに入力を渡さない。sway は `swaymsg` で、Hyprland は `hyprctl` で、KDE は KWin の D-Bus（`org.kde.KWin` の `/Scripting`。`src/linux/kwin.rs`）のスクリプトで、ゲームのウィンドウをコンポジタ側で前面にしてから送る。KDE は、Xwayland のアプリが入力を送るときに、デスクトップ上に「リモートコントロール」の確認画面を出す（許可済みのアプリは `kwinrc` の `XwaylandEisNoPromptApps`）。VR の中では押せないので、デスクトップで一度許可しておく（許可前の挙動は未確認）。
<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:6482bb4cdd70d40088036c3b7905de134b0f94757db4ee0a704c4697c605f4c9 -->

- **ウィンドウへのドロップ (`Stream::drop_into`)**: どの渡し方も、クリップボードは使わない。
  - **Linux**（`src/linux/xdnd.rs`）: nyaw から起動したアプリが取得元の場合だけ。ドラッグ中のアプリから中身を読み、nyaw の中のドラッグを取り消して、ゲームの X11 のウィンドウ（Xwayland を含む）へ XDND で `text/uri-list` を渡す。中身しか無い画像は、一時フォルダーに書き出す。ポインターは動かさない。Wine（Proton）は、これを Windows のファイルドロップとして受け取る。Wayland ネイティブのウィンドウには、sway の上でだけ、ホストのドラッグとして渡す。
  - **X11 の画面が取得元の場合**: ドラッグはホストのアプリと X サーバーが行う。別の画面へは、その画面の座標へポインタを動かす。ゲームへは、ゲームのウィンドウの中央へ運んで離す。項目かどうかは、押した後に `XdndSelection` を所有したアプリの形式で判定する。nyaw から起動したアプリから X11 の画面へは、中身を読んで XDND で落とす。
  - **Windows**（`src/windows/drop.rs`）: 渡し方は、ドロップ先がファイルを受け取る方法で分ける。
    - `WM_DROPFILES` で受け取るウィンドウ（`WS_EX_ACCEPTFILES`。Resonite など）: 押した位置に、ほぼ透明な受け取り用のウィンドウを開いて離し、受け取ったファイルのパスを `WM_DROPFILES` で送る。ブラウザーの画像は実ファイルの無い仮想ファイル（`FileGroupDescriptorW`）で、このウィンドウには直接落とせないためである。仮想ファイルは利用者別のアプリ用ディレクトリ直下の `nyaw-drop-v2`（Linux は利用者の `XDG_RUNTIME_DIR` を優先し、無ければ `os::data_dir()` を使う。Windows は `os::data_dir()` を使う。旧ビルドが削除する `nyaw-drop` とは別に置く）へ書き出す。受け取った側が後で読むので、最近の 32 件のフォルダーだけを残し、それより古いものは消す。フォルダーとファイルは排他的に作り、既存の名前は再利用しない（Linux では親フォルダーがリンクでなく現在の利用者のものであることも確かめ、確かめられないときは書き出さない）。1 件の大きさは 512MiB までで、超えるものは渡さない。受け取り用のウィンドウはフォーカスを奪わずに出す（奪うと Edge のドラッグが取り消された）。
    - ほかのウィンドウ: 実際のマウスをウィンドウの中央へ運んで離すので、アプリが始めた OS のドラッグ＆ドロップがそのまま行われる。ウィンドウはフォーカスを移さずに前へ出す。フォーカスを移すと、ドラッグが取り消されることがある（実機テストで 6 回中 3 回失敗した）。中央が対象に届くことを確認できなければ、Esc でドラッグを取り消してからボタンを離す。

<!-- /coderabbit-ai-generated:v1 -->

## Linux の配信と操作

表示サーバーに応じて、取り込みと入力の方式を次のように使い分ける（`src/linux/`）。環境変数 `NYAW_CAPTURE`（`x11` / `wlr` / `portal`）を指定すると、判定を省いてその方式を使う。

| 表示サーバー | 判定 | 画面の取り込み | ポインタの操作 | OS キーボード |
|---|---|---|---|---|
| X11 | `WAYLAND_DISPLAY` が無く `DISPLAY` がある | RandR のモニターを MIT-SHM（memfd の共有メモリ）で取り込む。XDamage で変化を待つ | XTest | XTest |
| wlroots 系（sway、Hyprland、niri、ShojiWM など） | `ext_image_copy_capture_manager_v1` か `zwlr_screencopy_manager_v1` を提供する | 後継の ext-image-copy-capture-v1 を主に使い、無ければ wlr-screencopy（`copy_with_damage`）で wl_shm へ写させる | wlr の仮想ポインタ（出力に結び付け、画素の中心を指す） | zwp_virtual_keyboard_v1 |
| その他の Wayland（KDE Plasma、GNOME） | 上のどちらでもない | xdg-desktop-portal の ScreenCast と PipeWire | portal の RemoteDesktop（libei） | portal の RemoteDesktop（libei） |

- **画像の受け渡し**: `Stream::start_with` にランタイムが取り込める形式（`pixels::ImportFormats`）を渡すと、表示サーバーの画像を CPU で並べ替えずに `Pixels::External`（`pixels::ExternalImage`）として渡す。PipeWire ではランタイムの GPU が取り込める DRM 修飾子で DMA-BUF を交渉し、共有メモリ（XSHM、wl_shm、memfd）はページ境界に揃えて確保する。ランタイムが画像を手放すと、バッファは表示サーバーへ返る。取り込めない場合（novr など）は、従来どおり RGBA に並べ替えて渡す。
- **取り込みに失敗した場合**: ランタイムが貸し出した画像を取り込めなければ、カーネルは `Stream::reject_external` を呼ぶ。ワーカーは画像を貸し出さない指定で取り込み先を開き直し、以後は RGBA で渡す。PipeWire の DMA-BUF は CPU から読めないため、形式の交渉からやり直す必要があり、どの方式も開き直しで統一する。前の取り込みは次を開いてから閉じるので、portal のセッションは維持される。ランタイム側の取り込みは [`../vr/AGENT.md`](../vr/AGENT.md) を参照する。
- **portal のセッションの共有**: 新しい要求が参照する portal のセッションはプロセスで 1 つで、全モニターと、ポインタ・キーボードの操作をまとめて許可させる。そのため、最初の確認画面はモニターの数によらず 1 回だけ表示される。選択は `os::data_dir` の `screencast-token` に保存し、次回からは確認画面を出さずに復元する。モニターと PipeWire のストリームは、Wayland の出力の論理座標で対応付ける。復元した選択に求めるモニターがなかったり、ポインタかキーボードの許可が足りなかったりしたときは、トークンを使わず確認画面を出し直す（`shared_replacing` と `Portal::open_on` の開き直し）。出し直した選択を承認すると、以後の新しい要求はそのセッションを使い、旧セッションは保持している既存のパネルが使い終えるまで残る（旧と新が同時に存在する）。出し直した選択が求めるモニターを含まなければ、共有にも保存した選択にも反映しない。出し直しの確認画面が閉じられたときの動作は、出し直す理由で異なる。操作の許可が足りないだけなら（`Portal::open_on`）、復元した選択をそのまま使う（許可された操作だけ使える）。求めるモニターがないなら（`shared_replacing`）、新しい配信はエラーで終わる。復元した選択は共有に残り、既存のパネルは使い続けるが、そのモニターを求める新しい配信には使えない。出し直しの間は共有の排他を保つため、その間の新しい要求は終わるまで待つ。ポインタを許可されなかった選択のトークンは保存しない。保存すると、次回からは確認画面なしで「映るけれど操作できない」状態が続くためである（GNOME の確認画面では操作の許可スイッチは既定で切れている）。確認画面では `SelectDevices` を `SelectSources` より先に呼ぶ（ポータルの仕様の例の順序。GNOME ではどちらでも許可されることを実測したが、順序を決める側に合わせる）。
- **許可待ちの表示（`Status::Permission`）**: portal の開始の要求が 0.4 秒以内に返らない場合、確認画面が表示されているとみなし、許可待ちを報告する。保存した選択を復元できる場合は数十 ms で返るため、この表示は出ない。同じセッションを待っている他の配信も許可待ちを報告する。開始の要求は確認画面の応答を待つため、許可されれば再試行の操作なしに配信が始まる。拒否された場合は `Reason::Denied` で失敗し、モニターが選ばれなかった場合は `Reason::NotShared` で失敗する。
- **portal の入力の送信**: RemoteDesktop の `ConnectToEIS` で得た接続に、libei（EI プロトコル。`src/linux/eis.rs`）で送る。KDE Plasma 6.8.3 の `NotifyPointerAxisDiscrete` は、ノッチ数を換算せずに連続スクロールの量として送るため、アプリには 1 ノッチが量 1（ホイールの 1 ノッチは 15）で届く。EI ではノッチを 120 を単位とする値で送る。`ConnectToEIS` を呼んだセッションでは Notify* を呼べないため、ポインタとキーボードも同じ接続で送る。接続できないポータルでは Notify* で送る。ポインタの移動先は、ストリームの `mapping_id` と一致する EI の領域で決め、一致する領域が無ければモニターの論理座標で決める。コンポジタが装置を停止している間の入力は捨てる。
- **ポインタの座標**: 0〜1 の座標は画素に丸めて送る（KWin は小数の座標を切り捨てるため、丸めずに送ると 1 画素手前に置かれる）。
- **カーソルと位置**: X11 は XFixes でカーソルの画像を、QueryPointer で位置を読む。portal はカーソルを映像に含めないメタデータモードを選び、PipeWire のメタデータから画像・ホットスポット・位置を読む。wlroots 系では、後継の ext-image-copy-capture のカーソル用セッションから画像・ホットスポット・位置を受け取る。wlr-screencopy にはカーソルの画像を取得する手段がないため、取得せず、パネルには nyaw の通常のポインタを表示する（応急処置。ポインタの画像を無理に取得して置き換えることはしない）。後継でもカーソルの画像が届くまでは同様に nyaw のポインタを表示する。
- **後継の取り込みの扱い**: 後継で開始してから 2 秒以内に最初の画面が届かず、wlr-screencopy もある場合は、wlr-screencopy に切り替える。`NYAW_SCREENCOPY=wlr` を指定すると、後継があっても wlr-screencopy を使う（検証用）。コンポジタごとに次の違いがあり、いずれも許容している。
  - Hyprland 0.57: カーソルの位置を、決まり（バッファの画素座標）ではなく論理座標で送る（倍率 2 の出力で半分の値になる）。上位層は位置を使わないため、表示には影響しない。カーソルの画像は形が変わるまで届かないことがある。
  - ShojiWM: 提示時刻を CLOCK_MONOTONIC 以外の基準で送る。そのため、1 秒より古い提示時刻は信用せず、受け取った時刻を取り込みの時刻とする。また、1280×800 の出力に 1281×801 の画像を送るため、指す位置が 1 画素ずれることがある。
  - niri 26.04（入れ子）: 出力が上下反転しており、wlr-screencopy の画像も上下反転して届く。仮想ポインタも同じ向きで解釈されるため、画像で見えている点と操作される点は一致する。
- **OS キーボード**: Linux で OS へキーを送るには表示サーバーとの接続（portal では画面の配信と同じセッション）が要る。そのため本サブシステムが `os::keyboard::Host` を実装し、カーネルは `desktop::os_keyboard()` で監視役を作る。キーは evdev のキーコードで送り、文字列は次のように送る。
  - X11: 配列にある文字はそのキーで送り（必要なら Shift を付ける）、配列にない文字は空きのキーコードに割り当てて送る。割り当てはキーボードを閉じるまで残す。
  - wlroots: 配列にある文字は、コンポジタの配列のキーで送る。配列を文字ごとに差し替えて送ると、Xwayland のアプリには差し替えが間に合わず、文字の無いキーが届く（sway で確かめた）。席に配列が無いか読めない（ほかのプロセスの仮想キーボードが消えた後の sway など）ときは、US 配列を仮想キーボードに設定して送る。仮想キーボードは修飾キーを押しても修飾子が変わらないため、修飾子も送る。
  - KDE と GNOME: `wm::Keyboard`（KWin の fake_input、Mutter の RemoteDesktop）で、確認画面を出さずにキーコードを送る。KWin では、修飾キーの直後のキーが前の修飾子の状態のまま届くことがあるので、修飾キーの後に 5 ミリ秒置く。`wm::Keyboard` を使えないときは portal で送る。
  - wlroots、KDE、GNOME で配列にない文字（日本語、絵文字）は、`src/linux/paste.rs` でクリップボードを借りて貼り付ける。KWin の fake_input は keysym を送れず、Mutter の NotifyKeyboardKeysym は、配列に無い keysym を、成功を返したまま入力しない（GNOME 51 で確かめた）。
  - portal: KWin の NotifyKeyboardKeysym は Shift などの段を付けずにキーを押す。そのため、コンポジタの配列（wl_keyboard.keymap を xkbcommon で解釈したもの）から文字のキーと段を引き、キーコードで送る。libei には keysym を送る手段が無いため、配列にない文字は入力せず、ログに警告を残す。Notify* で送るポータルでは keysym で送るが、コンポジタが配列から見つけられない文字は入力されない。

- **OS キーボードの配列**: カーネルは、仮想キーボードの配列が OS の配列と同じ場合にキーコードを送り、異なる場合は文字列を送る。そのため、報告する配列はキーコードを解釈する側の配列にする。Wayland では、コンポジタの配列（wl_keyboard.keymap）の最初の配列の表示名を、`keyboard` の配列データベースで名前とバリアントに対応付ける。対応する配列が無い場合と X11 では、`os::keyboard::detect_layout` を使う。配列の検出は一度だけ行うため、起動後に配列の設定を変えた場合は nyaw を再起動する。配列の名前の検出と portal の文字列の送信では、席がキーボードを持つ（wl_seat.capabilities）ときだけ wl_keyboard を作って配列を読む（wlroots の仮想キーボードは配列が要り、wlroots はキーボードの無い席でも配列を送るので、いつも読む）。キーボードの無い席で wl_keyboard を作ると、GNOME 51 の mutter は配列を送ろうとして落ちる（入力装置の無いヘッドレスの GNOME で確かめた）。
- **OS キーボードの接続の失敗**: X11 と wlroots 系では、5 秒以上の間隔を空けて接続し直す。portal では、確認画面を繰り返し表示しないよう、セッションを開くのは最初の 1 回だけにする。失敗した後は、画面の配信が開いたセッションがキーボードを許可されていれば、そのセッションを使う。

## Linux の nyaw の中のコンポジタ

Linux で起動したアプリが接続する Wayland コンポジタは、`desktop` の内部部品として `compositor/` のクレートに分けてある（仕様は [`compositor/AGENT.md`](compositor/AGENT.md)）。`desktop` はコンポジタの型を自分の型に変換し（`src/linux/embedded.rs`）、取得元の一覧、配信のセッション、アプリの起動、OS キーボードの入力先から使う。アプリの一覧とアイコン、左右の手の接点をマウス 1 台の操作にまとめる規則、配信の方式の選択は `desktop` が持ち、コンポジタには持たせない。

nyaw が終了すると、コンポジタのアプリは表示先を失う。そのためカーネルは、`boot` で終了シグナルの受け取りを登録し（`Kernel::quit_requested` が拾う）、破棄されるときに `shutdown_embedded_apps` を呼ぶ（`boot` で作ったカーネルだけが対象。テスト用のカーネルは呼ばない）。終了ダイアログ、アップデートの再起動、ランタイムの終了要求、終了のシグナルは、すべてこの経路を通る。同じシグナルをもう一度受けた場合は既定の動作（終了）になる。無視されているシグナル（nohup の SIGHUP など）は変えない。利用者に確認してから終了させる流れは終了ダイアログが持つ（[`../../../../apps/nyaw/crates/ui/AGENT.md`](../../../../apps/nyaw/crates/ui/AGENT.md)）。

プロセスへシグナルを送るときは、識別済みの pidfd を使う。接続相手の pidfd を取得できない環境（Linux 6.5 より前など）では、起動時に記録したプロセスグループから確認できたアプリだけをシグナルの対象にする。

## 主な公開 API

```rust
Sources;                 // キャプチャ元（ディスプレイ・ウィンドウ）の一覧管理
Stream;                  // 個別キャプチャセッションの制御
Stream::start_with(..);  // ランタイムが取り込める形式を渡して開始する（Linux）
Stream::start_with_capture(..); // さらにモニターの取り込み方式を指定する（Windows）
Stream::reject_external(); // 貸し出した画像を取り込めなかったことを伝え、RGBA に切り替える
Stream::pointer();       // OS のポインタの位置（表示サーバーが知らせる場合）
Stream::close();         // 映しているウィンドウを閉じるようアプリに頼む（Capabilities::close）
Stream::resize(w, h);    // 映しているウィンドウの大きさを変える（Capabilities::resize）
Stream::selection(press); // 押した所で選択されている文字と見た目を読む（受信側に届く）
Stream::drag_to(touch, onto); // この取得元で押した接点を、別の取得元の上へ操作する
Stream::drag_image();    // ドラッグ中のアプリが出している絵（Linux の nyaw の中のコンポジタ）
copy_text(text)();       // 文字をクリップボードへ写す（頼んだ順は呼んだ時点で決まり、返した関数を別のスレッドで呼ぶ。最後に頼んだ中身を残す。X11 のためにクリップボードを持ち続ける）
release_clipboard();     // 持ち続けたクリップボードを捨てる（終える前に。X11 ではクリップボードの管理者へ渡す）
Stream::type_into(pid, text);  // プロセスのウィンドウへ文字を入力する
Stream::drop_into(touch, pid); // この取得元で押した接点を、プロセスのウィンドウへ運んで離す
Stream::size_limits();   // 映しているウィンドウの大きさの範囲（アプリの申告。分かる場合だけ）
Status::Permission;      // OS の確認画面で許可を待っている
Frame / Pixels;          // 取得した画像（RGBA か、ランタイムへ直接渡す表示サーバーの画像）
Source;                  // キャプチャ元情報（名前、アプリアイコン、製品名等）
Cursor;                  // OS カーソル画像とホットスポット情報
Popup;                   // 取得元の手前に出ているメニュー（位置・大きさ・画像）
capabilities();          // ホバー、最小化、閉じる、大きさの変更、後継のウィンドウの追跡など、バックエンドの能力の問い合わせ
InstalledApps;           // インストール済みアプリの一覧の取得（別スレッド）
installed_app(id);       // アプリ ID からのアプリ情報の取得
app_icon(id);            // アプリ ID からのアイコンの取得
launch(id);              // アプリの起動
apps_running_outside(apps); // nyaw の外（デスクトップ）ですでに動いているアプリ（Linux のみ）
os_keyboard();           // OS キーボードの監視役（Linux は表示サーバー経由で送信する）
embedded_display();      // nyaw の中のコンポジタのソケットの名前（Linux のみ。始まっていなければ始める）
embedded_input_method(); // nyaw の中のコンポジタに IME をつなぐ接続（Linux のみ）
embedded_windows();      // nyaw の中のコンポジタのウィンドウ（画面を調べない。他の OS では空）
embedded_windows_supported(); // nyaw の中でアプリのウィンドウを動かせる OS か（今は Linux。出入りを見張る必要があるかの判断に使う）
Source::same_app();      // 同じアプリのウィンドウか（app_id の大文字小文字を区別しない。アプリの同一性の規則はここにだけ置く）
embedded_windows_changed(); // その一覧が変わった回数
embedded_apps();         // nyaw の中でウィンドウを出しているアプリ（アプリごと。他の OS では空）
close_embedded_app(id);  // そのアプリの全ウィンドウを閉じるよう頼む
terminate_embedded_app(id, force); // そのアプリのプロセスに SIGTERM（`force` なら SIGKILL）を送る
shutdown_embedded_apps(); // nyaw が終了する前に、依存するアプリを終了させる（最大 8 秒止まる）
handle_termination_signals(); termination_requested(); // SIGINT・SIGTERM・SIGHUP を終了の要求にする（Linux のみ）
```

## テスト手法

- **単体・モックテスト**: `desktop/test-support` フィーチャーを有効化し、モックを用いて最新画像の更新、タッチイベントの配送、およびセッション終了処理を検証する。
- **ドラッグの実機テスト（Windows）**: `cargo test -p desktop --features test-support --test windows_drag -- --ignored --test-threads=1` は、テストのバイナリ自身を子プロセスにして 2 つのウィンドウを開き、選択の読み取り、取り消しで文字が動かないこと、ウィンドウ間のドロップ、文字の入力、プロセスのウィンドウへのドロップを確かめる。実際のマウスとキーボードを数秒間使う。
- **アプリの解決と起動の実機検証**: `cargo run -p desktop --example apps` で一覧を出力し、各アプリを ID から引き直した結果が一覧と一致するかを確認する。`cargo test -p desktop -- --ignored launches_an_app_from_an_mta_thread` は電卓を MTA のスレッドから起動する。
- **実機キャプチャテスト**: `tests/windows_capture.rs` および `scenarios/tests/scenarios/desktop_stream.rs`（いずれも `#[ignore]` 指定）を用いて実デスクトップ環境での動作を検証する。`cargo test -p desktop --test windows_capture -- --ignored --test-threads=1` で WGC と DXGI の両設定を検査する。
- **Linux の実機テスト**: `tests/linux_capture.rs`（`#[ignore]` 指定。`-- --ignored --test-threads=1` で実行する）は、X11 の項目を rootful の Xwayland を別に起動して検証する（取り込みの画素、ポインタの位置とクリック、カーソルの画像、OS キーボード）。portal の項目は実際のセッションで検証する（許可待ちから配信の開始まで、ポインタの位置、カーソル、テスト用の XWayland ウィンドウへの OS キーボード）。許可待ちの項目は保存した選択を消して確認画面を出させるため、許可の操作が要る。`NYAW_KEEP_CHOICE=1` を指定すると選択を残し、許可待ちの確認を省く。
- **実際のコンポジタでのテスト**: `NYAW_TEST_WAYLAND=<ソケット名> cargo test -p desktop --test wayland_compositor -- --ignored` は、入れ子で起動したコンポジタ（利用者のデスクトップではないもの）に、位置を色で表す全画面のウィンドウを開き、取り込んだ画面で見えている画素を指したときにウィンドウがその画素でポインタを受け取ること、クリック、OS キーボードを検証する。niri 26.04、Hyprland 0.57.2（倍率 2）、ShojiWM で通ることを確認した。`NYAW_TEST_CURSOR=1` でカーソルの画像が届くことを必須にする。
- **nyaw の中のコンポジタのテスト**: `tests/embedded_compositor.rs` は、テスト内の Wayland クライアントをコンポジタに接続し、取得元の一覧、画像、描画の待たせ方、ポインタ、キー（キーコードと、配列に無い文字・日本語・絵文字を含む文字列。テストのクライアントは受け取った配列でキーを文字にする）、テストの IME（`embedded_input_method` の接続）によるキーの横取り、変換中と確定した文字列、変換候補の窓、アプリから IME 用のグローバルが見えないこと、カーソル、メニュー（はみ出した位置、押して閉じる）、閉じたときの配信の終了を確かめる。ホストの表示サーバーは要らないので CI でも実行する。
- **終了の後始末のテスト**: `tests/embedded_quit.rs` は、テストのバイナリ自身を Wayland のクライアントとして `launch` で起動し、一覧、閉じる要求、ダイアログを出して閉じないアプリ、強制終了、`shutdown_embedded_apps`（ウィンドウの無いプロセスを含む）、終了のシグナルを確かめる。ホストの表示サーバーは要らないので CI でも実行する。実際のアプリで終了ダイアログを操作するシナリオは `scenarios` の `embedded_apps::quitting`（`#[ignore]`）。
- **ウィンドウの管理のテスト**: `tests/embedded_window_management.rs` は、テスト内の Wayland クライアントで、サーバー側の装飾、配信からの大きさの変更、文字入力欄の検知（IME がつながっていない状態）、ダイアログ（一覧に出ないこと、親の中央に重なること、フォーカスと入力の宛先、閉じたらフォーカスが親に戻ること）、最小化の要求と配信の始め直しでの戻し方、閉じる要求を確かめる。ホストの表示サーバーは要らないので CI でも実行する。コンポジタはプロセスに 1 つなので、`embedded_compositor.rs` と別のファイルにしてある。
- **実際のアプリのウィンドウのスモークテスト**: `cargo test -p desktop --test embedded_windows -- --ignored --test-threads=1` は、cmake-gui と Kate のメニューバーのメニューを 4 回続けて開けること、cmake-gui のファイルの選択（ダイアログ）が親の中央に重なって映り Esc で閉じること、未保存の Kate を閉じるよう頼むと保存の確認のダイアログが配信に重なり、取り消せばウィンドウが残ること、ホストの表示サーバーで起動した xterm だけが「nyaw の外で動いている」に入ることを確かめる。`NYAW_SMOKE_SHOTS` のディレクトリには、ウィンドウ、メニュー、ダイアログの画像を残す。`watch_an_app`（`NYAW_SMOKE_APP` のアプリ。既定は spotify-launcher）は調査用のテストで、VR での使い方（パネルが見えない間の一時停止、バーにしまって配信を止める、始め直す、右クリックのメニュー）をなぞりながら配信し、状態の変化を記録する。`NYAW_SMOKE_SIMPLE` で一時停止と停止を飛ばし、10 秒から右クリックする。
- **実際のアプリのスモークテスト**: `cargo test -p desktop --test embedded_apps -- --ignored --test-threads=1` は、導入されたアプリ（既定は foot、GNOME 電卓、GNOME テキストエディター、Mousepad、KCalc、FeatherPad、Firefox、Chromium、xterm。`NYAW_SMOKE_APPS` で変えられる）を同時に開いたまま配信し、押す・スクロールする・文字を打つ。打つ文字列は日本語と絵文字を含み、端末では打ったコマンドの出力を、エディターではコピーした文字列を確かめる。UTF-8 のロケールで実行する。ホストの表示サーバー（Xvfb、ヘッドレスの sway など）があれば、ホストとのクリップボードの共有も両方向に確かめる（端末は foot か Konsole、エディターは GNOME テキストエディターか Kate。ホストのクリップボードは wl-clipboard か xclip で読み書きし、どちらも無ければ arboard を使う。X11 のアプリは、xclip と xterm があるときだけ確かめる）。ホストのクリップボードを、ホストの Wayland のアプリとして読み書きしたいとき（data-control の無い GNOME など）は、`NYAW_SMOKE_CLIPBOARD` に読み書きのコマンドを渡す（`<コマンド> read` で標準出力に書き、`<コマンド> write <テキスト>` で置いたままにする）。端末はクリップボードを非同期に読むので、貼り付けた後に待ってから続きを打つ。`WAYLAND_DISPLAY` と `DISPLAY` を外して実行すると、ホストが無いときの nyaw の中のアプリどうしのコピーと貼り付けを確かめる（`the_clipboard_works_inside_nyaw_without_a_host`）。ほかに、アプリを大量に起動して配信してから強制終了する検証（`NYAW_SMOKE_COUNT`、既定は 30）と、起動中のブラウザーをもう一度起動したときの検証がある。ランチャーからの起動とパネルでの操作は、`scenarios` の `embedded_apps::` のシナリオ（`#[ignore]`）で確かめる。そのうち Kate を使うもの（`embedded_apps::windows`）は、起動を押した直後にバーへボタンが出ること、文字入力欄で仮想キーボードが出ること、新しいウィンドウ（Ctrl+Shift+N）が新しいパネルで開くこと、パネルの解像度を変えるとウィンドウの大きさが変わること、閉じるボタンでウィンドウとパネルが閉じ、最後のウィンドウを閉じると Kate が終了することを確かめる。
- **OS キーボードと portal**: portal（KDE Plasma、GNOME）は OS キーボードのセッションを開くと確認画面を出し、答えるまで戻らない。監視のスレッドで開くと、その間は nyaw の中のウィンドウへの入力も止まるので、OS へ最初に送るときまで開かない。
- **IME のスモークテスト**: `tests/embedded_ime.rs`（`#[ignore]`）は、fcitx5 を動かした状態で、日本語（JIS 配列、mozc）、中国語（ピンイン、注音）、韓国語（韓国の配列、hangul）の実際の使い方を打ち、アプリに入った文字列を比べる。読みを打って変換・確定する流れの繰り返し、文節の移動と区切り直し、変換候補の窓からの選択（番号、矢印、Tab、ページ送り）、読みの修正（BackSpace、カーソル）、取り消し（Esc）、文字の種類の変換（F7〜F10）、句読点、各言語のキー（半角/全角、変換、한/영、漢字）、IME の切り替えを挟む入力などを場合（`Scenario`）にしてある。`tests/embedded_ime.sh <入力メソッド> <配列> [アプリ...]` が、アプリごとに IME の学習したデータを消し、fcitx5 をその入力メソッドだけにして D-Bus のセッションごと始め直してから実行する（`NYAW_SMOKE_IME`、`NYAW_SMOKE_APP`、`XKB_DEFAULT_LAYOUT` を渡す）。IME は選んだ候補を学習して次からの順を変えるので、1 回の実行で 1 つのアプリにし、候補を選ぶ場合はほかで使わない読みにするか最後に置く。端末（foot）では打ったコマンドの出力を、ホストの表示サーバーがあればエディター（GNOME テキストエディター、FeatherPad、Firefox と Chromium のアドレスバー）でコピーした文字列を確かめる。xterm（X11。fcitx5 の XIM）も端末として確かめられる。`NYAW_SMOKE_SHOTS` のディレクトリには、変換中のアプリと変換候補の窓の画像を残す。デスクトップ環境が起動した fcitx5 で確かめるときは、`NYAW_IME_STOP`・`NYAW_IME_START` にセッションを止めて始めるコマンドを渡す（学習したデータを消してからセッションを始め直し、その fcitx5 から環境変数を引き継ぐ）。`tests/host_ime.sh` は、同じ間にデスクトップのアプリ（nyaw の外）でも fcitx5 で変換できることを、ydotool で打って確かめる。
- **libei のテスト**: `src/linux/eis/tests.rs` はテスト内に EI サーバー（`reis` のサーバー側）を立て、送るボタン・ホイール・キー・ポインタの移動と、装置の停止・削除、切断を検証する。コンポジタが受け取った値をどう解釈するかは検証しない。
- **portal のテスト**: `src/linux/portal/tests.rs` はテスト専用の `dbus-daemon` に偽のポータル（ScreenCast と RemoteDesktop）を立て、セッションを開く手順、操作の許可、libei と Notify* の使い分け、モニターとストリームの対応を検証する。画面の取り込み（PipeWire）は検証しない。実行には `PATH` 上の `dbus-daemon` が必要である。
- **wlroots のテスト**: wlroots 系のコンポジタが無い環境でも検証できるよう、`tests/wlr_protocol.rs` はテスト内に最小限のコンポジタ（wl_output、wl_shm、wl_seat、wlr-screencopy、wlr の仮想ポインタ、仮想キーボード）を立て、取り込み・ポインタ・キーボードの手順を検証する。
- **ランタイムまでの検証**: `apps/nyaw/` での `NYAW_E2E_DESKTOP=1 cargo test -p scenarios --test runtimes -- --ignored steamvr` は、このセッションの画面を SteamVR（null ドライバ）へ配信し、取り込んだ画像が届くことを読み戻して確かめる（[`../../../../apps/nyaw/crates/dev/scenarios/AGENT.md`](../../../../apps/nyaw/crates/dev/scenarios/AGENT.md)）。
