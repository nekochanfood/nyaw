# libpanther/subsystems/vr

層: 1 Subsystems

OpenVR、OpenXR、およびデスクトップウィンドウ上で動作するエミュレーター（novr）の差異を吸収する。`Subsystems` が `VrBackend` の実装インスタンスを所有し、上位層へ正規化されたフレーム情報を引き渡す。

## 主な公開 API

```rust
connect(runtime);                 // 指定ランタイムへの接続
VrBackend;                        // ランタイム抽象化トレイト（VrBackend::monado が Monado 系操作を返す）
MonadoControl;                    // libmonado の操作（デバイス一覧、リセンター、主アプリ切り替え、クロマキー）
Runtime;                          // ランタイム種別（Novr, OpenVr, OpenXr）
novr::Emulator;                   // デスクトップエミュレーター実装
Fov;                              // 視野角情報（両目重複範囲とセーフエリア）
Pose;                             // 3次元位置と回転クォータニオン
HandSkeleton;                     // 26関節のスケルタルハンドトラッキング
mock::MockBackend;                // テスト用モック（test-support フィーチャー）
```

## novr（デスクトップエミュレーター）

VR 機器が接続されていない環境や日常的な開発・テストのために、通常のデスクトップウィンドウ（題名は `<アプリの名前> (novr)`）上で VR 空間の描画と操作を再現するエミュレーター。

- **空間の合成**: 視点（原点、前方 -Z、垂直視野角 70 度）から見た空間を GPU（wgpu）または CPU（minifb）でウィンドウ上に合成描画する。背後の透過度が把握できるよう、背景には無彩色の市松模様を敷く。更新周期は約 90Hz（VR の vsync 周期に相当）で制御される。
- **入力エミュレーション**:
  - マウス移動: 右手コントローラのレーザー照射方向（視線と重なるためカーソルのみが表示される）。
  - 左クリック: トリガー押下。
  - 右クリック: グリップ押下（パネルの把持）。
  - X キー: 左手 X ボタン（二回押しでダッシュボード開閉）。
  - 矢印キー / WASD: 右手および左手のスティック入力。
  - 長押し判定: カーソル周囲のゲージが満ちることでマウス押下へ遷移し、ドラッグ＆ドロップが可能となる。

## SteamVR (OpenVR) 連携

### SteamVR への接続（Windows / Linux）

`openvr_api` の代わりに SteamVR の `vrclient`（Windows は `bin/vrclient_x64.dll`、Linux は `bin/linux64/vrclient.so`）を直接読み込み、`IVRClientCore` を呼び出す（`openvr/client.rs`）。x64 では Windows と Linux（System V）のいずれでも、仮想関数は `this` を第 1 引数とする C 呼び出し規約と同一であるため、関数テーブルの定義は共通である。

次の vsync までの待機時間は、ドライバが返す表示周波数・vsync からの経過時間・表示までの遅延から求める。Linux の null ドライバは範囲外の表示周波数を返すため、これらの値は範囲（10〜1000Hz、1 周期以内、0〜1 秒）を検査し、範囲外であれば 90Hz・1 周期・0 とみなす。

SteamVR の OpenXR ランタイムは `XR_EXTX_overlay` を提供しない。そのため SteamVR では、`--openxr` を指定しても OpenXR のオーバーレイセッションは生成できず、OpenVR に接続する（`connect` のフォールバック）。

### 実行中のゲーム

`VrBackend::scene_app` は、ランタイムが 1 つに決めて知らせる、実行中のゲーム（シーンアプリ）のプロセス ID を返す。OpenVR は `GetCurrentSceneProcessId` で調べる。OpenXR と novr には知らせる手段が無いので `None` を返す。

`VrBackend::scene_apps` は、ゲームの候補のプロセス ID を返す。既定は `scene_app` の 1 件で、OpenXR だけは推定する（推定の方法は「OpenXR のセッションの種類」と並ぶ「実行中のゲームの候補」の項）。候補から 1 つを選ぶのは、アプリの操作である（`kernel::StreamGesture`）。nyaw では、候補が 1 つならそれを使い、複数なら、ウィンドウを持つものがちょうど 1 つの場合だけ決める。決められなければ送らない。

### アクションバインディング

OpenVR 環境における操作は、SteamVR Input システム（`openvr/actions.json`）を介して処理される。コントローラの機種別割り当ては SteamVR の設定画面から変更可能である。

トリガーは、SteamVR が判定した押下（`select`）と引き量（`trigger`）の両方を読み、入力層はどちらかが押下を示せばクリックとする。押下だけを読むと、しきい値が SteamVR 任せになり、引いている途中の手ブレ抑えも働かない。

`VrBackend::vibrate` は、その手のコントローラを 1 回振動させる。OpenVR は `/actions/<id>/out/haptic`、OpenXR は `/user/hand/*/output/haptic` のアクションで出す。novr では何もしない。SteamVR は、クリックを割り当てたボタンとトリガーを既定でも振動させる（振幅 0.2、20Hz）。アプリの振動と重なり、アプリの設定でも止められないため、既定バインディングでは `haptic_amplitude` を 0 にする。利用者がバインドを変更している場合は、そのバインドに `haptic` の割り当てがなければアプリの振動は出ず、SteamVR の振動も止まらない。

ショートカット操作（`/actions/<id>/in/shortcut`）の二回連続押しは、SteamVR バインド側のダブルタップ判定を利用して `DOUBLE_PRESS_INPUT` を 1 フレームのみ発行する。長押しと、カーネルが自分の間隔で数える二回押し（SteamVR の判定時間はアプリから決められないため）の判定には、同じボタンの「クリック」を割り当てた `/actions/<id>/in/shortcut_hold` を読み、押している間 `SHORTCUT_HOLD_INPUT` を 1 にする。このアクションは省略可能で、利用者がバインドを変えて割り当てなかった場合は長押しを使えない。既定バインディングでは、`double` を `click` とは別の割り当て（同じ入力元を指す別の `sources` の要素）に書く。同じ割り当てに両方を書くと、SteamVR は押し続けている間 `click` を出さず、長押しを判定できない（仮想の Touch を SteamVR につないで確認した）。

入力の遮断は手ごとに行う。メインのアクションセットを左右の手に限った 2 つの要素（`ulRestrictedToDevice`）に分けて毎フレーム渡し、遮断する手の要素だけを全体優先度にする。遮断しない手も優先度 0 で渡す（渡さない手はアクションが取れない）。片手だけを遮断するともう一方の手の入力がゲーム役のアプリへ届くことと、遮断を解いた手のアクションが 1 フレームだけ取れないことを、仮想の Touch を SteamVR につないで確認した（実機は未確認）。

全体優先度は、そのアクションセットが使う入力元だけを奪う仕組みのため、既定バインディングは各機種の入力元（`/input/system` を除く）をすべてメインのアクションセットにバインドする。アプリが使わない入力元は捕捉専用の `blocker` アクションに割り当てる。利用者が SteamVR の画面でバインドを変更すると、その範囲は利用者の設定に従う。骨格は別アクションセット（`<id>-hands`）に置き、常に優先度 0 で更新するため、遮断がかかっても主アプリのハンドトラッキングは奪わない（OpenXR 側でもハンドトラッキングはブロックしない）。

### アプリケーション自動起動の登録（SteamVR のアプリ登録）

`openvr/app.rs` が SteamVR へのマニフェスト登録と自動起動制御を担う。

- **マニフェストの生成**: 自動起動を有効化した際、設定ディレクトリ内に `vrmanifest` ファイル（起動コマンド引数 `--openvr` を指定。実行ファイルのパスは Windows では `binary_path_windows`、Linux では `binary_path_linux` に記載）を出力し、`AddApplicationManifest` を通じて SteamVR に恒久登録する。
- **起動するパス**: マニフェストには `os::launch_path` が返すパス（AppImage では AppImage ファイル）を記載する。登録を書き出すのは自動起動を有効化した時点だけであるため、その後にファイルを移動するか名前を変えた場合は、自動起動を一度無効にしてから有効にし直す。版ごとにファイル名が異なる AppImage を手動で差し替えた場合も同様である。
- **識別情報の管理**: アプリキーと名前はアプリの識別情報（`os::AppInfo`）から作成する。開発ビルドではキーに `.dev`、名前に ` (dev)` を付けてマニフェストおよび識別子を分離し、開発環境による本番環境の上書きを防止する。接続時は `IdentifyApplication` により自身を名乗ることで、コントローラバインドの同一性を担保する。SteamVR Input の action manifest と既定バインディングは、`{app}` を識別子、`"{name}"` を名前に置き換えるひな型（`src/openvr/actions.json`）と、機種ごとの割り当ての表（`src/openvr/bindings.rs`）から書き出す。

### 合成の絵の読み出し（`mirror`）

Linux の OpenXR は [明示 API Layer](../../../../apps/nyaw/installer/openxr-qr/README.md) を主アプリが使っている間、`openxr/mirror.rs` で左目の投影画像を読む。`eye_view` は VIEW 空間の `xrLocateViews` から求め、`begin_mirror` は範囲を送って受信を別スレッドへ渡す。待受（`$XDG_RUNTIME_DIR` のソケット）の作成もファイルを扱うため別スレッドで行い、失敗したら 1 秒後に作り直す。接続は撮影ごとに張り直す。他のアプリの絵は含まない。

`VrBackend::mirror(eye, region)` は、ランタイムが最後に合成した片目の絵（ほかのアプリも含む）のうち、範囲 `region`（幅と高さに対する割合）を RGBA で返す。QR コードリーダーの写し取りに使う。読めるかは `can_mirror` が返し、合成画像を読めるのは Windows の OpenVR（`openvr/mirror.rs`）。初めて読むときに、SteamVR が使う GPU（`GetDXGIOutputInfo`。分からなければ既定の GPU）に自分の D3D11 のデバイスを作る。`GetMirrorTextureD3D11` で受け取った共有の絵の範囲だけを読み出し用のテクスチャへ写して CPU で読み、`ReleaseMirrorTextureD3D11` で必ず返す。Linux の SteamVR は OpenGL の口（`GetMirrorTextureGL`）しかないため、読めないことを返す。`eye_view(eye)` は `GetEyeToHeadTransform` と `GetProjectionRaw`（上下の符号を上が正にそろえる）から作る。実機で確かめる無視したテスト `reads_the_composed_image` がある（SteamVR と HMD が要る）。

### フェイクの SteamVR でのテスト

`tests/openvr.rs` は、フェイクの `vrclient`（`examples/fake_vrclient.rs`）を本物と同じ手順（`openvrpaths.vrpath`、`vrclient` の読み込み、`IVRClientCore`、関数表）で読み込み、接続から切断までを通す。`cargo test -p vr` がフェイクも一緒にビルドするので、HMD も SteamVR も要らない。画像は GPU（無ければ WARP か lavapipe）を通して渡す。テストだけを指定して実行する場合は、先に `cargo build -p vr --example fake_vrclient` を実行する。

- **確かめること**: SteamVR に渡す値と呼び出しの順序、読み取った値の解釈、設定を元に戻すこと。
- **確かめられないこと**: SteamVR 自体の挙動（ダブルタップの判定、入力の優先度、合成の結果など）。フェイクは決まった値を返すだけである。null ドライバの SteamVR を起動するテスト（`cargo test -p scenarios --test runtimes -- --ignored steamvr`）か、実機で確かめる。
- 新しい OpenVR の関数を呼ぶときは、フェイクの関数表にも足す。足さないと、関数表に無い関数の呼び出しとしてテストがパニックする。

## 寝転がり

頭の前に置くパネルの上方向と向きは、`Pose::panel_up` と `Pose::leveled` で決める。ワールドの真上（`Vec3::Y`）を直接使うと、寝転がったときにパネルが視界の外に出る。

- **判定**: 頭の上が真上から倒れた角度で決める。35 度までは起きているとみなし、55 度で完全に寝転がったとみなす。間は連続に移る。俯きによる角度は含めない（手首を見下ろしてもパネルは立てたままにする）。
- **起きている間**: 上は真上、向きは水平方向だけにする。
- **寝転がっている間**: 頭の上を上とし、顔の正面に向ける。仰向け、横向き、首だけを横へ回した姿勢のどれでも同じになる。
- **見上げ**: 立ったまま見上げた姿勢も、寝転がっているとみなす。頭の回転だけで決め、高さは参照しない。

## HUD セーフエリアの算出（HUD のセーフエリア）

視界の端に固定表示されるトースト通知などの要素が、装着する HMD の光学特性によって見切れることを防ぐための安全表示領域（`Fov::safe`）。

- **視野角の取得**: `VrBackend::fov` から両目の重なり合う視野角を取得する（取得不能時は狭視野基準 `Fov::NARROW`（片側 40 度）を適用）。
- **周辺歪みの除外**: レンズ周辺部の色収差や歪み、および装着位置（IPD や被り深さ）のズレによるケラレを考慮し、視野端までの角度の 40%（`SAFE_SHARE`）以内を基準領域とする。
- **最大角度の制限**: 視野角が広い HMD であっても、視線を大きく動かさずに視認できるよう、水平 15 度・垂直 12 度（`SAFE_MAX`）を上限とする。

## 描画転送と現在の制約

- **フレームバッファ転送**: GPUI の描画結果を CPU 側へ読み戻し、更新差分が存在する場合に GPU のテクスチャへ再転送してランタイムへ渡す。OpenXR と Linux の OpenVR は Vulkan のイメージ（`src/gpu.rs`、1024×768 解像度で約 1.6ms）、Windows の OpenVR は D3D11 のテクスチャ（`src/openvr/d3d11.rs`）を使う。次の共有テクスチャを使えない環境（novr、描く GPU がランタイムの GPU と違う PC など）の経路である。
- **共有テクスチャの受け渡し（Windows）**: UI の描画結果と画面の取り込みを、CPU を通さずに D3D11 の共有テクスチャのまま受け取る。受け取れるとき、`import_formats` はその GPU の LUID を `gpu` で報告する。書いた側の GPU の仕事が終わるのは、keyed mutex で GPU の上で待つ。開いたテクスチャは使い回し、書き込み元が捨てたら手放す。
  - OpenVR は、自分の D3D11 デバイスで開いたテクスチャをそのまま `SetOverlayTexture` へ渡す（`src/openvr/d3d11.rs`）。SteamVR はその中で写すので、戻った後に書き換えても表示中の絵は変わらない。Iris Xe で、1 枚を渡す時間は大きさによらず約 0.3ms（読み戻した画素の再転送は 1920×1080 で約 1.7ms、3840×2160 で約 5.4ms）。SteamVR の側のテクスチャも BGRA になるため、`GetOverlayImageData`（`openvr_overlay_image`）は B・G・R・A の順で返す。透明度の無い形式（`Bgrx`）は、オーバーレイの `VROverlayFlags_IgnoreTextureAlpha` で不透明にする。
  - OpenXR は、Vulkan に取り込めるとき（`VK_KHR_external_memory_win32` と `VK_KHR_win32_keyed_mutex`）、次の取り込みと同じ描画でスワップチェーンのイメージへ書き写す。CPU からは画素を加工できないため、不透明度と明るさを合成できないランタイム（color_scale_bias 拡張なし）では報告しない。
- **UI の描画結果の受け渡し（Linux）**: UI を描く Vulkan のデバイスのイメージのメモリ（`Memory::OpaqueFd`）を開き、次の取り込みと同じ描画でオーバーレイのイメージへ書き写す。`OPAQUE_FD` は同じ GPU の同じドライバーでしか開けないので、`import_formats` は `deviceUUID` と `driverUUID` を `gpu` で報告する。書いた側の GPU の仕事が終わるのは、絵に付いた `SYNC_FD` をセマフォに取り込んで GPU の上で待つ。要るのは `VK_KHR_external_memory_fd` と `VK_KHR_external_semaphore_fd`（`SYNC_FD` の取り込みと書き出し）で、どちらかに対応しないドライバーでは報告せず、UI は読み戻して送る。DMA-BUF と違って DRM 修飾子の拡張が要らず、lavapipe でも動くので、CI の `shared_frames` が絵の一致を確かめる。OpenXR では、不透明度と明るさを合成できないランタイム（color_scale_bias 拡張なし）では報告しない。
- **Windows の SteamVR には Vulkan のイメージを渡さない**: SteamVR 2.19 は、Vulkan で渡された絵を写すために、縮小版付きの D3D11 の共有テクスチャをアプリの Vulkan デバイスに取り込む。Intel Iris Xe（ドライバー 32.0.101.7088）では、大きさによって（448×448、400×400、540×300 など）絵が届かず、次の `vkQueueSubmit` がデバイスの喪失で失敗し、以後どのオーバーレイも更新できなくなる。安全な大きさの規則は無い（幅を 128 の倍数にしても 128×512 と 384×192 が失敗した）。D3D11 で渡せば取り込みが起きない。`runtimes` テストの `every_size_reaches_runtime` が、これらの大きさが届くことを確かめる。
- **表示サーバーの画像の取り込み（Linux）**: 画面の配信では、表示サーバーの画像（[`pixels`](../../foundation/pixels/AGENTS.md) の `ExternalImage`）を CPU で並べ替えずに取り込む（`VrBackend::import_formats` / `submit_overlay_external`、`src/gpu/import.rs`）。DMA-BUF は DRM 修飾子付きの VkImage として、共有メモリはテクセルバッファとして読み、全面を覆う三角形 1 枚の描画でオーバーレイのイメージの UNORM のビューへ書き写す（バイトの値をそのまま写す。B と R の並びを揃え、透明度の無い形式は不透明にする）。このビューのため、オーバーレイのイメージと OpenXR のスワップチェーンは可変形式で作る。OpenXR のランタイムが可変形式を作れない場合は可変形式なしで作り、以後は取り込める形式を報告せず、可変形式でないスワップチェーンへの取り込みはエラーにする。
  - 取り込める形式（`import_formats`）に合う画像でも、大きさの上限（テクセルバッファの要素数）やドライバの拒否で取り込めないことがある。その場合は `submit_overlay_external` がエラーを返し、呼び出し側が RGBA の経路へ切り替える。
  - 取り込みの拡張（`VK_EXT_external_memory_dma_buf`、`VK_EXT_image_drm_format_modifier`、`VK_EXT_external_memory_host` など）は、GPU が対応している場合に限り有効にする。どれにも対応しない GPU では、オーバーレイのイメージは可変形式にしない。
  - 表示サーバーは少数のバッファを順に使うため、取り込んだ DMA-BUF は inode と配置で引いて使い回し、使うたびに外部のキューから所有を移す。2 秒使われないもの、または 64 を超えたものは手放す。
  - 取り込みの資源と画像は自分の送信が完了したら手放し、バッファを表示サーバーへ返す。完了は毎フレームの `poll` で待たずに確かめる。次の転送を待ってから手放す方式では、配信の画像しか送らない間に PipeWire のバッファ（4 枚）がすべて手元に残り、配信が止まった。
  - SteamVR（null ドライバ）で 1920×1080 の KDE の画面を portal 経由で配信したとき、1 フレームの送信にかかるメインスレッドの時間は、RGBA の転送で平均 0.97ms、取り込みで平均 0.16ms（使い回しが効いた後は約 0.08ms。各バッファの初回の取り込みは 3〜7ms）だった。
- **OpenXR のセッションの種類**（`OpenXrMode`）: `--openxr-overlay` は `XR_EXTX_overlay` のセッション、`--openxr-standalone` はオーバーレイ拡張を使わない通常のセッション（主アプリ）を作る（`openxr.rs` の `connect`）。指定がなければ自動で決める。オーバーレイのセッションを作って約 1.5 秒のあいだイベントを処理し、`MainSessionVisibilityChangedEXTX` が届けば主アプリが有るのでそのまま使い、届かなければセッションを閉じて主アプリとして作り直す。このイベントは、主アプリが有るときだけ WiVRn が送ることを実機で確かめた。送らないランタイムで切り替えると起動中のゲームを置き換えるため、自動で主アプリとして起動するのは確かめたランタイム（`STANDALONE_RUNTIMES`、WiVRn）だけで、ほかはオーバーレイになる。判定は起動時に一度だけで、実行中には切り替えない。
- **背景の合成方式**: 主アプリのセッションでは、`xrEndFrame` の合成方式をランタイムが返す一覧から `ALPHA_BLEND`、`ADDITIVE`、`OPAQUE` の順に選ぶ（`pick_blend`）。オーバーレイのセッションの背景は主アプリが決めるため、主アプリがないと黒になる。
- **フェードの色の拡大率**: 描画は事前乗算アルファである。不透明度（`set_overlay_alpha`）で薄めるときは、RGB も alpha と同じ割合で減らす（`layer_scale`）。alpha だけを減らすと、半透明の間は RGB が alpha より明るくなり、パネルを閉じるフェードの途中で表示が乱れる（WiVRn で確認した）。
- **実行中のゲームの候補**（`VrBackend::scene_apps`。OpenXR のみ。実装は `openxr_scene` と `monado`）: OpenXR にはランタイムが主アプリのプロセスを知らせる API が無いので、次の 2 つから推定する。呼び出し側は、候補をウィンドウを持つものなどに絞って使う。
  - **ランタイムのライブラリを読み込んでいるプロセス**（`openxr_scene`。どのランタイムにも共通。Linux のみ）: `/proc/<pid>/maps` に使用中のランタイムのライブラリ（`libopenxr_wivrn.so` など）があるプロセスから、自分を除く。主アプリのほか、ほかのオーバーレイも含む。2 秒ごとに背景のスレッドが探し直す。転送の確定では、背景スレッドに追加の照会を頼み（`check_forwarding_apps`）、新しい結果で同じ候補か確かめる。
  - **主アプリの有無と名前**（ランタイム固有。`openxr_scene::PrimaryProbe`）: 主アプリが無ければ候補は空になる。名前が分かり、プロセス名（`/proc/<pid>/comm`）がちょうど 1 つに一致すれば、そのプロセスだけにする。Monado 系（Monado 本体と WiVRn）は、`monado` クレートが libmonado（WiVRn は `libmonado_wivrn.so`）から調べる。libmonado のクライアントの識別子はプロセス ID ではないので、分かるのは名前までである。判別の手段を持たないランタイムは、この絞り込みを行わない。
  - **ランタイム固有の処理は `openxr_scene` に入れず、ランタイムごとのクレートに分ける**。新しい派閥に対応するときは、`PrimaryProbe` を実装して `openxr_scene::Opener` を作り、`openxr.rs` の `Clients::watch` の引数へ足す。
- **libmonado の機能**（OpenXR、Monado 系のみ。実装は `monado` クレート、配線は `openxr.rs`）: OpenXR の標準 API に無いものを libmonado から取る。
  - **電池の残量**: `Frame::batteries` へ流す。5 秒ごとに読み直し、ランタイムが申告するデバイスだけを載せる。
  - **デバイスの一覧**: `MonadoControl::devices（VrBackend::monado 経由）` が名前と分類を返す。姿勢は含まないため、取り付けには使えない（足がかり）。
  - **位置の基準**: `recenter`（ローカル空間の取り直し）と、基準・トラッキング原点への補正の読み書き（`reference_space_offset`、`set_reference_space_offset`、`tracking_origins`、`set_tracking_origin_offset`）。
  - **主アプリの切り替え**: `set_primary_app` と `set_focused_app`。候補のプロセス名でクライアントを引くため、名前がちょうど 1 つに一致するときだけ効く。
  - **クロマキー**: `set_chroma_key` で、主アプリのパススルーに掛けるパラメータを渡す。
  - 接続は、主アプリの判別を行う背景スレッド（`Clients`）とは別に 1 つ持つ。読み取りと操作はそちらで行う。
- **ゲームへの入力の遮断**（`VrBackend::block_app_input`。呼ぶ条件は OpenVR と同じで、`overlay` の暗転中やレーザーがパネルを指している間）: OpenXR では Monado 系のランタイム（Linux のみ、libmonado API 1.6 以上）だけが対応する。libmonado の遮断はクライアント単位で手を区別できないため、片手だけの要求でも両手を止める。対象はコントローラの入力だけで、姿勢・ハンドトラッキング・出力（振動）は止めない。SteamVR のダッシュボード表示中は奪わない条件は OpenVR 側だけにある。ライフサイクル（終了・入れ替わり・起動時の残存）の詳細は [`monado`](monado/AGENTS.md) と [`openxr_scene`](openxr_scene/AGENTS.md) を参照。
- **実機検証の範囲**: OpenVR は null ドライバ環境での接続およびオーバーレイの送信（Windows は D3D11、Linux は Vulkan）まで、Windows と Linux の両方で検証済み（Linux では SteamVR のコンポジタに VR のパネルが合成されることも確認した）。OpenXR は Monado 環境（Windows）でのオーバーレイ表示まで検証済みで、Linux では未検証である。実機コントローラの完全な挙動検証は継続課題である。
