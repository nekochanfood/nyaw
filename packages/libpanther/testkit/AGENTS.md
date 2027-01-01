# libpanther/testkit

層: 7 テスト

Playwright の設計思想を取り入れた宣言的な E2E テスト基盤を提供する。開発および CI 検証専用のクレートであり、本番バイナリには含まれない。

特定のアプリの画面は参照しない。別のアプリのテストでも利用できるように、ライセンスは `MIT OR Apache-2.0` とする。nyaw の画面を操作するシナリオは [`scenarios`](../../../apps/nyaw/crates/dev/scenarios/AGENTS.md) に置く。

キットは本番と同じフレーム処理（[`panels`](../panels/AGENTS.md)）を実行し、`App` に差し込まれた `panels::Shell` を使う。アプリの動作を確認するテストは、キットを作る前に `panels::set_shell` で差し込む。差し込まなければ、すべて既定の動作になる。

各 VR ランタイム（novr、OpenVR、OpenXR）に対して均一な抽象化キットを提供する。

## 主な公開 API

### 全キット共通インターフェース（Driver）

```rust
pub trait Driver<V> {
    fn click(&mut self, selector: &str);
    fn hover(&mut self, selector: &str);
    fn down(&mut self, selector: &str);
    fn up(&mut self, selector: &str);
    fn drag(&mut self, from: &str, to: &str);
    fn scroll(&mut self, selector: &str, delta_y: f32);
    fn read<T>(&mut self, f: impl FnOnce(&V) -> T) -> T;
    fn color_at(&mut self, selector: &str) -> Rgba;
    fn app<R>(&mut self, f: impl FnOnce(&mut App) -> R) -> R; // GPUI のグローバル（`ui::settings` など）の読み書き
    fn step(&mut self) -> &mut Self; // 1 フレーム進める
    fn select_panel(&mut self, panel: PanelId) -> &mut Self; // 以降の操作と読み取りの対象のパネル（アプリが開いたキーボードなど）
    fn try_bounds(&mut self, selector: &str) -> Option<Bounds<Pixels>>; // 描かれていなければ None
    fn set_ime(&mut self, ime: Ime); // 文字の変換の差し替え（`Kernel::set_ime`。実エンジンなど）
    fn find(&mut self, selector: &'static str) -> Option<PanelId>; // 要素を表示している、開いたパネル
    fn settle(&mut self) -> &mut Self; // `SETTLE_FRAMES` フレーム進める（既定の実装。VrKit の固有の `settle` とは別）
}
```

マクロ `on_every_runtime!(test_fn, view_factory)` を用いることで、同一のテストシナリオを novr および VR の全ランタイムに対して網羅実行できる。3 番目の引数に `fn(&mut App)` を指定すると、キットを作る前に実行する（アプリの動作の差し込み）。シナリオ名の前に書いた属性（通常の実行に無いものが要るシナリオの `#[ignore = "..."]` など）は、両方のテストに付く。

### ランタイム別テストキット

- **`NoVrKit`**: デスクトップエミュレーターを用いたテストキット。ヘッドレス実行、画面全体のスクリーンショット検証（`screenshot`、`color_on_screen`）、マウス・キー入力注入、要素を表示しているパネルの検索（`find`）、および GPUI のグローバルの読み書き（`app`）を提供する。
- **`VrKit`**: 6 自由度 VR 空間のシミュレーションキット。コントローラ把持（`hand`）、機種プロファイル切り替え（`profile`）、`Action` で表せない生入力（親指のタッチ、トリガーの浅い引き）の注入（`input`）、ランタイムが報告するレンダーモデル名の偽装（`render_model`。操作ガイドの機種判定の検証）、GPUI のグローバルの読み書き（`app`。nyaw の設定の確認と変更に使う）、空間ドラッグ（`drag_panel`）、空間の点への照準（`aim_at`）と掴み移動・角のサイズ変更の追従待ち（`settle`）、頭の姿勢の変更（`move_head`。手も頭から見た位置へ移る）、今の頭の姿勢でパネルを使えるかの判定（`check_usable`。視線からの角度、面の向き、傾き、レーザーが中心に届くか。トリガーを押している間はレーザーが押したパネルに留まり遮蔽を判定できないので、不合格にする）、および要素の境界取得（`bounds`、`try_bounds`）を扱う。パネルの解像度が変わると（キーボードの `PanelCommand::Resize`、角のサイズ変更）、本番と同じくウィンドウの大きさも合わせる。
- **`DesktopKit`**: パネルウィンドウに対して直接入力を注入し、実ランタイムへの描画転送を検証するキット。

## 実ランタイムの起動と導入

`testkit::runtimes` は、外部の VR ランタイム（Monado、SteamVR）の導入、起動、停止を行う。テスト完了時にランタイムのプロセスを安全に停止して後始末し、起動中のランタイムがある場合は、設定を壊さないようにテストを省略する。

`testkit::cli::main` は、ランタイムを導入するコマンドの本体である。アプリは、`os::set_app` で自身を指定してからこれを呼ぶバイナリを用意する（導入先はアプリのデータ保存先の `runtimes`）。

- **Monado**: GitLab CI の Windows ビルド成果物を取得し、シミュレーション HMD モードで起動して OpenXR レイヤーの動作を検証する。Linux では、ディストリビューションのパッケージの Monado（Ubuntu は `monado-service` と `libopenxr1-monado`）を使い、HMD とディスプレイのどちらも無い環境で動くように、模擬の HMD と、合成を省くコンポジタ（null compositor）で起動する。送った画像が正しく表示されたかは、Linux では確かめられない。`ci.yml` は、GPU の代わりに lavapipe を使って実行する。
- **SteamVR**: null ドライバを有効化した独立の一時設定（`VR_CONFIG_PATH`）を指定して起動し、物理 HMD が接続されていない環境でもオーバーレイ転送と読み戻しを検査する。Linux のコンポジタは HMD を direct mode でのみ駆動するが、null ドライバの HMD には対応するディスプレイがない。そのため一時設定で direct mode を無効にし、ウィンドウへのフォールバック（`allowFallbackMirrorWindowLinux`）を許可する。このフォールバックは X11 でのみ動作するため、起動する SteamVR には `SDL_VIDEODRIVER=x11` を設定し、`WAYLAND_DISPLAY` を外す（XWayland を使用する）。

キットや `Driver`・テストの層分けを変更・利用するときは、先に [nyaw-testing-and-verification](../../../.agents/skills/nyaw-testing-and-verification/SKILL.md) を読む。
