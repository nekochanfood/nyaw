# 対応状況

[← ドキュメントの目次](README.md)

## 凡例と列の見方

- **ステータス**: 🟢 対応済み / 🟡 一部のみ対応または未検証 / 🔴 未対応 / `-` 仕様上対応不可
- **共通実装**: VR ランタイムに依存しない機能（画面、ロジック、OS 連携）の対応状況
- **OpenVR / OpenXR**: 各 OS で該当ランタイムを使用したときの対応状況

## 機能一覧

<table>
  <thead>
    <tr>
      <th rowspan="2">機能</th>
      <th colspan="3">Windows</th>
      <th colspan="3">Linux<a href="#note-1"><sup>*1</sup></a></th>
    </tr>
    <tr>
      <th>共通実装</th>
      <th>OpenVR</th>
      <th>OpenXR<a href="#note-2"><sup>*2</sup></a></th>
      <th>共通実装</th>
      <th>OpenVR</th>
      <th>OpenXR<a href="#note-2"><sup>*2</sup></a></th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td>オーバーレイとしてのパネルの表示</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>VR 機器なしでの動作（novr エミュレーター）</td>
      <td align="center">🟢</td><td align="center">-</td><td align="center">-</td>
      <td align="center">🟡<a href="#note-3"><sup>*3</sup></a></td><td align="center">-</td><td align="center">-</td>
    </tr>
    <tr>
      <td>コントローラによるパネルの操作（レーザー・クリック・スクロール）</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>パネルの掴み移動と、手・HMD への取り付け</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>パネルのトラッカーへの取り付け</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-4"><sup>*4</sup></a></td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡<a href="#note-4"><sup>*4</sup></a></td>
    </tr>
    <tr>
      <td>ハンドトラッキングによる操作</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-4"><sup>*4</sup></a></td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡<a href="#note-4"><sup>*4</sup></a></td>
    </tr>
    <tr>
      <td>手首の時計</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>ダッシュボードとクイック設定</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>設定画面</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>セットアップウィザード</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>仮想キーボードによる nyaw の画面への文字入力</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>仮想キーボードによる他のアプリへのキー入力</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟡<a href="#note-7"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>OS の通知のトースト表示</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟡<a href="#note-9"><sup>*9</sup></a></td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>画面・ウィンドウの配信</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟡<a href="#note-7"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>配信中の画面・ウィンドウへの操作</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟡<a href="#note-7"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>アプリの一覧と起動</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🔴</td><td align="center">🔴</td><td align="center">🔴</td>
    </tr>
    <tr>
      <td>再生中のメディアの表示と操作</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢<a href="#note-8"><sup>*8</sup></a></td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>空間音響（Steam Audio の HRTF）</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>視野に合わせた HUD の配置</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>距離に応じた描画解像度の調整（LOD）</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>文字サイズの変更と太字化</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>表示言語の切り替え（日本語・英語）と OS の言語の検出</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
    <tr>
      <td>コントローラなどの電池残量の表示</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
    </tr>
    <tr>
      <td>ランタイムの起動に合わせた自動起動</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
    </tr>
    <tr>
      <td>ダッシュボード表示中のゲームへの入力遮断</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
      <td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-5"><sup>*5</sup></a></td>
    </tr>
    <tr>
      <td>アップデートの確認と適用</td>
      <td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td>
      <td align="center">🟢<a href="#note-6"><sup>*6</sup></a></td><td align="center">🟢</td><td align="center">🟡</td>
    </tr>
  </tbody>
</table>

## 注釈

- <a id="note-1"></a>**\*1 Linux の検証状況**: 共通実装はエミュレーターで検証済みです。OpenVR は HMD を接続しない SteamVR（null ドライバ）でのコンポジタ合成のみ確認しており、実機 HMD・コントローラを必要とする項目は `🟡` としています。
- <a id="note-2"></a>**\*2 OpenXR の要件と検証状況**: `XR_EXTX_overlay` 対応ランタイム（Monado など）が必要です。なお、SteamVR を使う場合は、`--openxr` を指定しても OpenVR で接続します。検証は Windows 版 Monado のシミュレーション環境のみで行っており、実機コントローラと Linux 環境は未検証です。
- <a id="note-3"></a>**\*3 Linux 版エミュレーター**: ウィンドウの表示のみ確認しており、マウス・キーボード入力は未検証です。
- <a id="note-4"></a>**\*4 OpenXR 拡張機能**: ランタイムが `XR_HTCX_vive_tracker_interaction`（トラッカー）または `XR_EXT_hand_tracking`（ハンドトラッキング）に対応している場合に動作します。
- <a id="note-5"></a>**\*5 OpenXR の仕様制限**: 電池残量の取得、自動起動の登録、他アプリへの入力遮断を行う標準 API が OpenXR に存在しません。
- <a id="note-6"></a>**\*6 アップデートの検証状況**: 隔離環境でテスト用リリースを用いた更新のみ確認しており、公開リリースからの更新と polkit 認証画面は未確認です。なお、`cargo build` でビルドして直接起動した場合は、アップデート機能が無効になります。
- <a id="note-7"></a>**\*7 Linux の画面配信・入力操作**: ディスプレイ全体の配信のみに対応しており、個別ウィンドウの配信には非対応です。詳細は後述の「[Linux 環境での実装と検証状況](#linux-環境での実装と検証状況)」を参照してください。
- <a id="note-8"></a>**\*8 Linux のメディア連携**: MPRIS (D-Bus) 経由で動作します。アプリの前面表示は要求の送信まで確認しており、ウィンドウが実際に前面に出るかは未検証です。
- <a id="note-9"></a>**\*9 Linux の通知連携**: D-Bus 経由で通知を取得します。環境ごとの挙動の違いは後述の「[Linux 環境での実装と検証状況](#linux-環境での実装と検証状況)」を参照してください。

## Linux 環境での実装と検証状況

### 画面配信・ポインタおよびキー入力（\*7）

- **対応範囲**: ディスプレイ全体の配信のみに対応し、個別ウィンドウの配信には非対応です。
- **検証済み環境**: X11、KDE Plasma、niri、Hyprland、ShojiWM
- **表示サーバーごとの方式と制限**:
  - **X11**: XSHM と XTest を使用します。
  - **wlroots 系コンポジタ**: `ext-image-copy-capture`（非対応時は `wlr-screencopy`）と仮想ポインタ・仮想キーボードを使用します。`wlr-screencopy` 利用時は OS のカーソル画像を取得できないため、nyaw 側のポインタを表示します。
  - **その他の Wayland（KDE Plasma / GNOME など）**: `xdg-desktop-portal` と PipeWire を使用します。初回はデスクトップ側の共有許可ダイアログでディスプレイを選択する必要があります。現在のキー配列に存在しない文字は入力できない場合があります。

### メディア表示と操作（\*8）

- **実装方式**: MPRIS (D-Bus) 対応プレイヤーと連携します。`.desktop` ファイルが指す PNG（絶対パス、hicolor テーマ、pixmaps）が存在する場合はアプリアイコンを表示します。
- **検証済み環境**: KDE Plasma 上で Spotify および Chromium 系ブラウザ（Helium）を用いて情報取得を確認済みです。再生・一時停止、シーク、曲送り・曲戻しは Spotify で検証しています。

### OS 通知の連携（\*9）

- **実装方式**: D-Bus の通信を監視して通知を取得します。
- **環境ごとの挙動の違い**:
  - **KDE Plasma / GTK 通知 / mako**: 通知のクリックおよびアクションボタンの操作をアプリへ送信できます。
  - **その他の環境（GNOME の一般通知、dunst、swaync など）**: アクションボタンは表示されず、本文クリックで D-Bus 起動対応アプリを開きます。
  - **通知の削除**: GNOME の一般通知および KDE のポータル通知では、nyaw 内の一覧からのみ削除されます。
- **検証済み環境**: KDE Plasma デスクトップ、および隔離環境の mako、dunst、swaync、Quickshell、GNOME Shell
