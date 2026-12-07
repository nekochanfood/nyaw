# crates/subsystems/desktop/compositor

層: 1 Subsystems（`desktop` の内部部品）

nyaw の中で動く Wayland コンポジタ（smithay）。Linux で起動したアプリはここへ接続し、ウィンドウは画面に出ずに `desktop` の配信の取得元になる。Linux だけで動き、他の OS ではクレートの中身が空になる。

## 境界

`desktop` の一部だが、独立したクレートとして分けている。依存の向きは `desktop` → `compositor` の一方向で、`desktop` 以外のクレートは `compositor` に依存しない（上位層は `desktop` の公開 API だけを使う）。

- **型**: `WindowInfo`、`Frame`、`Image`、`Popup`、`Cursor`、`SizeLimits`、`Button`、`Error` を自前で持ち、`desktop` の型には依存しない。`desktop` の `src/linux/embedded.rs` が、これらを `desktop` の `Source`、`Frame`、`Icon` などに変換し、配信のセッション（`Session`）として包む。
- **コンポジタが持たないもの**: アプリの一覧とアイコン（`desktop`。コンポジタは `app_id` を返すだけ）、左右の手の接点をマウス 1 台の操作にまとめる規則（`desktop` の `Pointer`。コンポジタは移動・押下・ホイールをそのまま受ける）、配信の方式の選択、OS キーボードの配列の検出（`Host::system_layout`で `desktop` から受け取る）。
- **XKB の配列の加工**: 配列から文字のキーと段を引く処理と、配列に文字を足す処理は、`os::keyboard::xkb` にある。OS キーボードの送信（`desktop`）とこのクレートが共有する。

## 公開 API

```rust
shared(host);                   // コンポジタ（無ければ始める）。`Handle` はソケット名、X ディスプレイ、IME の状態を返す
windows(); generation();        // ウィンドウの一覧と、変わった回数
Capture::new(host, id, wake);   // 1 つのウィンドウの配信（画像、ポインタ、フォーカス、閉じる、大きさ、メニュー、カーソル）
focused(); blur(); send_keys(); // キーボードのフォーカスとキーの送信（OS キーボードと連携する）
primary_selection(id);           // そのウィンドウのアプリが選択している文字（ドラッグの読み取り。応答を待つ）
drag_icon(); drag_types();       // ドラッグ中のアプリの絵と、渡せる形式の一覧
read_drag(mime);                 // ドラッグ中のアプリから、その形式の中身を読む（応答を待つ）
connect_input_method(host);     // IME をつなぐ接続（テスト用）
running_displays();             // アプリに渡す WAYLAND_DISPLAY と DISPLAY
close(id);                      // ウィンドウを閉じるようアプリに頼む（配信していないウィンドウ向け）
spawn(command, label);          // アプリを自分のプロセスグループで起動し、終了させる対象として記録する
launched(); dependents();       // 起動したアプリのうち動いているプロセスと、このコンポジタに依存するプロセス
terminate(pids, force);         // SIGTERM（`force` なら SIGKILL）を送る
shutdown(close_wait, term_wait); // nyaw が終了する前の後始末
```

## モジュール

| ファイル | 役割 |
|---|---|
| `lib.rs` | コンポジタの状態（`State`）、起動、イベントの処理、seat・surface の共通部分 |
| `capture.rs` | クレートの外へ公開する操作（ウィンドウの一覧、フォーカス、キーの送信、1 つのウィンドウの配信 `Capture`） |
| `pointer.rs` | 配信から届くポインタの操作の送信と、ポインタの状態（指しているウィンドウ、アプリに伝えた位置） |
| `lock.rs` | ポインタの固定と相対移動のプロトコル |
| `shell.rs` | アプリのウィンドウの方針（xdg-shell、xdg-decoration。大きさ、ダイアログ、メニュー、装飾、最小化と閉じる） |
| `render.rs` | ウィンドウ、メニュー、カーソルの画像を作る（共有メモリの画像を CPU で重ねる） |
| `ime.rs` | IME の中継（text-input-v3、input-method-v2、仮想キーボード） |
| `fcitx.rs` | ホストの fcitx5 を IME につなぐ（D-Bus）と、XIM のサーバー名の取得 |
| `selection.rs`、`clipboard.rs` | クリップボードの選択と、ホストのクリップボード（arboard） |
| `xwayland.rs` | X11 のアプリ向けの xwayland-satellite |
| `launch.rs` | アプリの起動の環境変数（`Handle::configure_app`。表示先、ツールキットの選択、IME） |
| `process.rs` | 起動したアプリのプロセスの記録と、終了させる処理 |
| `types.rs` | クレートの外へ渡す型 |

## 動作

Linux で起動するアプリは、nyaw の中で動く Wayland コンポジタに接続させる。画面出力・入力機器・描画のバックエンドは持たず、プロトコルの処理だけを使う。ホストの表示サーバーの種類によらず動き、デスクトップの共有の許可画面も出ない。

- **始まり方**: プロセスに 1 つで、最初の使用（`desktop` の `launch`、`embedded_display`、配信の開始）で専用のスレッドに始める。始めるのに失敗した場合（`XDG_RUNTIME_DIR` が一時的に使えないなど）は結果を覚えず、次に使うときにもう一度始める。始めている間も、始まっているかの確認（フォーカスの問い合わせなど）は待たされない。ソケットは `$XDG_RUNTIME_DIR` の空いている `wayland-N` に作る。起動するアプリの環境変数（`WAYLAND_DISPLAY`、`GDK_BACKEND`・`QT_QPA_PLATFORM` などの Wayland の選択、IME）は、コンポジタが決める（`Handle::configure_app`）。nyaw は終了する前に、接続しているアプリを終了させる（下の「終了の後始末」）。
- **依存するプロセス**: 対象は、ウィンドウを出しているクライアント（ソケットの相手のプロセス ID）と、`spawn` で起動したプロセスグループのうち、環境変数の表示先がこのコンポジタのままのプロセスである。ウィンドウの無いアプリ（起動の途中、常駐）は後者で拾う。表示先を確かめるのは、終了したアプリのグループ ID が無関係なプロセスに再利用される場合があるためである。新しいセッションを作る常駐プロセス（tmux のサーバーなど）はグループから外れるので、終了させない。xwayland-satellite と nyaw 自身は対象にしない。アプリと xwayland-satellite は別のプロセスグループで起動するので、nyaw の端末の Ctrl+C は直接届かない。
- **終了の後始末**: `shutdown` は、全ウィンドウに閉じるよう頼んで待ち、残ったプロセスに SIGTERM を送ってもう一度待つ。保存していない内容を失わせないよう、SIGKILL は送らない。依存するアプリが無ければ待たない。最後に、xwayland-satellite を Xwayland を含むプロセスグループごと SIGTERM で終了させる。コンポジタの接続が先に切れると、satellite はパニックする。
- **ダイアログの数**: `WindowInfo::dialogs` は、そのウィンドウに重ねて出ているダイアログの数である。上位層は、閉じるよう頼んだ後に増えたことから、アプリが閉じるのを拒んでいると判断する。
- **取得元**: 何かを描いた xdg_toplevel を、`SourceKind::Window` として取得元の一覧に加える（ID は `1 << 32` から数える）。名前はタイトル、`app` は app_id、アイコンは app_id の `.desktop` から引く。表示サーバーが無い環境でも、ウィンドウがあれば一覧を返す。ダイアログ（親のあるウィンドウ）は載せない。`embedded_windows` は、画面を調べずにこの一覧だけを返し、`embedded_windows_changed` は一覧（ウィンドウの出入りとタイトル）が変わった回数を返す。上位層は回数が変わったときだけ一覧を取り直し、新しいウィンドウをパネルで開く。
- **ウィンドウとアプリの照合**: `InstalledApp::owns` は、ウィンドウの app_id を `StartupWMClass`（`exe`）に加えて ID（`.desktop` のファイル名）とも照合する。Qt は app_id を `.desktop` のファイル名にするので、`StartupWMClass` と違うことがある（Kate は `StartupWMClass=kate` で、app_id は `org.kde.kate`）。照合しないと、ランチャーの起動待ちがウィンドウを見つけられない。
- **画像**: 共有メモリ（wl_shm）と DMA-BUF の画像を CPU で重ね（サブサーフェスを含む）、xdg の window geometry の範囲の RGBA にして渡す。メニュー（xdg_popup）はウィンドウと別の画像（`Popup`）で渡すので、ウィンドウの外へはみ出しても映る。window geometry を指定しないメニューは、サーフェスの外接矩形をメニューの範囲とする。
- **装飾**: タイトルバーと、閉じる・最小化のボタンは nyaw のナビゲーションバーが担う。xdg-decoration で、どのアプリにもサーバー側の装飾を指定し、アプリに描かせない（KDE と Qt のアプリは、タイトルバーを描かなくなる）。xdg-decoration に対応していないアプリ（GTK 4 など）は、これまでどおり自分で描く。そのボタンの最小化と閉じるも、nyaw のパネルに反映する（下の最小化と閉じる）。
- **ダイアログ**: 親を指定したウィンドウ（xdg_toplevel.set_parent。ファイルの選択や保存の確認など）は、一覧に載せず、親（親をたどった最上位のウィンドウ）の配信にメニューと同じく `Popup` として重ねる。Wayland のアプリは自分の位置を決められないので、親の範囲の中央に置く。最大化はせず、アプリが決めた大きさのままにする。ダイアログのメニューも、ダイアログの位置からずらして重ねる。親にフォーカスがある間に出たダイアログには、フォーカスを移す。閉じたら、親（か、残っている手前のダイアログ）にフォーカスを戻す。描画を許すフレームコールバックは、親を取り込んだときにダイアログにも返す。
- **X11 の独立したウィンドウ**: X11 のアプリは、通常のウィンドウにも親（`WM_TRANSIENT_FOR`）を指定する。Unity Editor の切り離したウィンドウがその例で、ダイアログとして重ねると、移動も閉じる操作もできない（タイトルバーをウィンドウマネージャーに任せているため）。xdg-shell に変換された後は区別できないので、xwayland-satellite のダイアログは X ディスプレイの属性を読み、`_NET_WM_WINDOW_TYPE_NORMAL` でモーダルでなければ、一覧に載せ、付属するウィンドウ（`WindowInfo::floating`）とする。付属するウィンドウは最小化の要求を無視する。ダッシュボードは本体のパネルに付いて一緒に動くパネル（`PanelSpec::attached_to`）で開き、バーのボタンは作らない。X11 のウィンドウとの対応はタイトルで取り、同じタイトルにダイアログが混じる場合はダイアログとみなす。パネルをまたぐドラッグ（タブを別のウィンドウへ戻す操作）には対応していない。
- **ポインタの固定と相対移動**（`pointer.rs`、`lock.rs`）: `zwp_pointer_constraints_v1` と `zwp_relative_pointer_v1` を提供する。無いと SDL のアプリは相対モードを有効にできず、osu!lazer（高精度マウス）は別のウィンドウから戻るとポインタの移動を反映しなくなる。固定したアプリには位置を送らず、アプリに伝えた位置と指した位置の差を移動量として送る。ボタンを押している間は、面の外を指しても固定を続ける。固定を有効にしたときは、前の固定の間に伝えた位置との差を送る。面を離れずに固定をやめたアプリに位置を送った場合は、記録を捨てて差を送らない。範囲（region）を指定した固定は、ポインタが範囲に入るまで有効にしない。閉じ込めは、nyaw のポインタがウィンドウの外へ出ないので、追加の処理をしない。カーソル位置の指定（cursor position hint）は無視する。
- **最小化**: アプリが最小化を頼むと（xdg_toplevel.set_minimized。ダイアログなら親の最小化にする）、配信が `Status::Minimized` で止まる。上位層がパネルをバーにしまう。配信を始め直すと、アプリに configure を送り直して戻す。xdg-shell には最小化の状態が無いので、アプリ（Qt）は自分で最小化したつもりのまま描画を止めていることがあり、送り直すまで映像が止まる。
- **閉じる・大きさ**: `Stream::close` は xdg_toplevel.close を送る（アプリは保存の確認などで閉じないことがある）。`Stream::resize` は、最大化のまま configure で大きさを伝える。大きさは、アプリが申告した最小と最大（xdg_toplevel.set_min_size・set_max_size）に収める。その範囲は `Stream::size_limits` で渡し、カーネルが角で変えられる範囲に反映する。アプリの最大化・解除の要求には、今の状態の configure を返す（大きさはパネルで決める）。
- **切断の記録**: プロトコルの誤りでアプリを切断すると、ウィンドウが突然消える。原因を追えるよう、誤りのあったインターフェースと内容をログに残す。
- **描画の待たせ方**: フレームコールバックは、配信が画像を取り込んだときに返す。アプリの描画は配信の取り込みの速さに揃い、配信の一時停止中（パネルが見えない間）はアプリも描画を止める。
- **入力**: 0〜1 の座標をウィンドウの範囲の位置にし（1 は最後の画素の中に置く）、その位置のサーフェス（手前のダイアログ、メニューを含む）へ wl_pointer で送る。押すとそのウィンドウ（ダイアログを含む）にキーボードのフォーカスを移し、activated にする。メニューを押したときは移さない（メニューのフォーカスを外すと、アプリはメニューを閉じることがある）。OS キーボードの入力先としては、ダイアログにフォーカスがある間も親を報告する。アプリが指定したカーソルの画像（`Cursor`）は、ポインタが最後に指したウィンドウの配信にだけ渡す。
- **メニューの grab**: メニュー（xdg_popup.grab）にポインタとキーボードを預け、メニューの外を押すとメニューは閉じる。メニューを開いた押下でポインタを押さえていなければ断る。キーボードの grab が残っていることは断る理由にしない。文字入力欄にフォーカスがある間、fcitx5 はキーボードを押さえ続けるので、それを理由に断ると 2 回目からメニューを開けない（Kate、cmake-gui）。また、Qt はメニューを閉じても wl_surface を使い回すので、smithay は前のメニューの grab を終わったとみなさない。IME が押さえていればフォーカスだけをメニューへ移し（IME の grab はフォーカスの移動を通す）、それ以外の grab は置き換える。
- **OS キーボード**: コンポジタのウィンドウにフォーカスがある間は、そのウィンドウを OS キーボードの入力先（`Settings::foreground`）として報告し、キーを seat のキーボードへ送る。配列は OS キーボードとして報告する配列（`Host::system_layout`）で作る。ホストの画面の配信を押すと、フォーカスを外してキーをホストへ戻す。キーの宛先がコンポジタのウィンドウかホストかの調停は、`desktop` の `src/linux/focus.rs` にだけ置く。ポインタを送る共通の処理（`Pointer`）が呼ぶので、取り込みの方式（X11、wlroots、portal）は意識しない。
- **文字列の送り方**: IME が受け持っている文字入力欄（text-input-v3）があれば、確定した文字列として送る。ただし IME が変換中の文字列を出している間は、IME より先にアプリへ届いて順が入れ替わらないよう、キーで送って IME に順に処理させる。無ければキーで送る。今の配列にある文字はそのキーと段で送り、無い文字は配列の文字の無いキー（X11 で使えるキーコード 255 まで）に足してから送る（`os::keyboard::xkb::extend_keymap`）。足した文字は配列に残し、次からは同じキーで送る。送った直後に配列を戻すと、X11 のアプリは Xwayland から配列を後で読み直すので、戻した後の配列でキーを読んで別の文字にしてしまう。空いたキーが足りないときは、足した文字を入れ替える。
- **IME**: text-input-v3（アプリ）と input-method-v2・仮想キーボード（IME）を、smithay で中継する。コンポジタが始まるとき、ホストの D-Bus で fcitx5 が動いていれば、`OpenWaylandConnectionSocket` で接続を渡してコンポジタの IME にし、xwayland-satellite の X ディスプレイにも `OpenX11Connection` で XIM を開かせる。fcitx5 の XIM の名前は fcitx5 の `XMODIFIERS` に合わせて変わる（GNOME では `ibus`）ので、その X ディスプレイの `XIM_SERVERS` から読む。fcitx5 をつないだら、起動するアプリには `QT_IM_MODULE=wayland` と、読んだ名前の `XMODIFIERS` を渡し、ホストから引き継いだ `GTK_IM_MODULE` は消す（ホストの IME へ D-Bus で直接つなぐと、変換候補の窓がホストの画面に出る）。GTK には IM モジュールを指定しない。GTK は、指定が無ければ Wayland では text-input-v3 のモジュールを選ぶ。`GTK_IM_MODULE=wayland` を渡すと、GTK 3 は X11 で動くアプリ（CEF を使う Spotify）にも Wayland のモジュールを読み込み、右クリックのメニューなどで IM を使った時点で、Wayland の接続が無いまま初期化して落ちる（利用者の環境で、Spotify が度々落ちていた原因）。ibus は input-method-v2 に対応していないので、つながない。input-method と仮想キーボードはキーを読み書きできるので、nyaw がつないだ接続（`embedded_input_method`）にだけ見せる。変換候補の窓（input popup）は、文字のカーソルの真下に置き、フォーカスのあるウィンドウのメニュー（`Popup`）として渡す。IME の確定（commit）は自前で扱い、アプリに今の serial の done を送る。smithay は IME の serial がずれると done(0) を送るが、foot などはそれを古い状態とみなして確定した文字列を捨てる（韓国語では、前の音節が消えていた）。
<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:1aac05b105ab7a3f11483a09bbd009f2cb82406b0f5a637ad8c6c94cd798e105 -->

- **クリップボード**: ホストの表示サーバーがあれば、テキストをホストのクリップボード（arboard。X11 と data-control のある Wayland）と結ぶ（`src/clipboard.rs`）。アプリがコピーすると、選択が切り替わった後に中身を読んでホストに置き、書き込みに成功した場合に限ってコンポジタの選択をホストの代わりの選択に替える。アプリが貼り付けると、そのときのホストのテキストを別のスレッドで読んで渡す。テキストの無いコピー（画像など）はホストへ渡さず、nyaw の中のアプリの間でだけ貼り付けられる。Wayland では、キーボードのフォーカスのあるアプリだけが選択を読み書きできる（X11 のアプリは xwayland-satellite のウィンドウにフォーカスがあるとき）。

<!-- /coderabbit-ai-generated:v1 -->

- **選択した文字（primary selection）**: アプリが選択した文字を `primary_selection(window)` で読める。選択したクライアントがそのウィンドウのクライアントでなければ返さない。
- **ドラッグ＆ドロップ**: 押したまま別のウィンドウへポインタを送れば（`Capture::motion` の `window`）、Wayland のドラッグ＆ドロップがウィンドウをまたいで行われる。アプリがドラッグ中に出すアイコンのサーフェスは、配信の映像に入らないので、`drag_icon` で画像を返す。

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:ddcefbbebb47362433ec45b8f200a8160820aa4a9b0aae52eeb92d016fd79da7 -->

- **X11 のアプリ**: `xwayland-satellite` が導入されていれば、コンポジタのクライアントとして始め、X のソケットができるのを待ってから、起動するアプリの `DISPLAY` に渡す。無ければ `DISPLAY` を外す（ホストの X に出さない）。xwayland-satellite が wp_viewporter を必要とするため、これも提供する（画像の切り抜きと拡縮を合成に反映する）。

<!-- /coderabbit-ai-generated:v1 -->
- **DMA-BUF**: Vulkan で描くアプリ（Blender）が起動できるように、linux-dmabuf を公開する。画像は、描画先を持たない GLES のレンダラー（EGL のデバイス）に取り込み、GPU でホストのメモリへ読み戻してから重ねる。専用 GPU のメモリを CPU から直接読むと、NVIDIA では 1920x1080 の 1 フレームに約 350 ms かかり、コンポジタのスレッドが止まるためである。GPU で読み戻せない場合に限り、mmap して CPU で読む。
- **複数のウィンドウ**: nyaw の中で動いているアプリをもう一度起動すると、アプリが新しいウィンドウを開き、それも取得元の一覧に出る（Firefox と Chromium で確認した）。上位層は新しいウィンドウを新しいパネルで開く（[`../../dashboard/AGENT.md`](../../../screens/dashboard/AGENT.md)）。同じアプリがデスクトップで動いていると、新しいウィンドウはデスクトップ側に開くことがある。

## 性能の回帰の検査

- **最適化の指定**: 合成は CPU で画素を処理するので、デバッグビルドでも最適化する。単体テスト `built_with_optimization` が、指定の漏れを CI で検出する。
- **DMA-BUF の読み出し**: GPU で描くアプリのフレームレートは `tests/gpu_apps.rs` が測る。CI の環境には描画ノードが無いので、dmabuf の取り込みや合成を変えたら、GPU のある環境で `cargo test -p compositor --test gpu_apps -- --ignored` を実行する。ホストへの影響を避けるため、`DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent` を指定する。
