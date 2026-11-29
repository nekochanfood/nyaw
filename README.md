<p align="center">
  <img src="assets/animations/logo-full/logo-full-light.webp" alt="nyaw" width="364">
</p>
<p align="center">VR オーバーレイアプリ</p>

## ビルドと起動

### 前提環境

ビルドには以下の環境が必要です。

- Rust (stable)
- cmake（OpenXR ローダーおよび OpenVR バインディングのビルドに使用）
- C++ コンパイラ

> [!NOTE]
> Windows 環境で cmake が `PATH` に通っていない場合は、環境変数 `CMAKE` に実行ファイルの絶対パス（例: Visual Studio 同梱の `cmake.exe`）を指定してください。

Linux 環境では、上記に加えて以下が必要です。

- pkg-config と ALSA の開発用ファイル（音声出力に使用。Arch Linux では `alsa-lib`、Debian / Ubuntu では `libasound2-dev`）
- Vulkan に対応した GPU ドライバ（パネルの描画とランタイムへの転送に使用）
- fontconfig と Xlib の開発用ファイル（fontconfig は書体を指定しない文字に使う書体の選択に、Xlib は OpenXR ローダーのビルドに使用。Arch Linux では `fontconfig`、`libx11`、Debian / Ubuntu では `libfontconfig1-dev`、`libx11-dev`）
- curl と unzip（ビルド時に Steam Audio を取得するために使用。取得できない場合、空間音響は左右のパンニングで代替されます）
- PipeWire と libxkbcommon の開発用ファイル、および libclang（画面の配信と OS キーボードに使用。Arch Linux では `pipewire`、`libxkbcommon`、`clang`、Debian / Ubuntu では `libpipewire-0.3-dev`、`libxkbcommon-dev`、`libclang-dev`）

### 起動コマンド

```sh
cd apps/nyaw

# VR ランタイムを自動検出して起動
cargo run --release

# SteamVR (OpenVR) を指定して起動
cargo run --release -- --openvr

# OpenXR を指定して起動
cargo run --release -- --openxr

# VR 機器を使わずエミュレーター（novr）で起動
cargo run --release -- --novr
```

## Linux の配布物

Linux（x86_64）向けには、次の形式をリリースに添付します。

| ファイル | 対象 | 導入と起動 |
|---|---|---|
| `nyaw-<版>-x86_64.AppImage` | 各ディストリビューション | `chmod +x` で実行権限を付けて起動します |
| `nyaw-<版>-x86_64.tar.gz` | 各ディストリビューション | 展開して `nyaw/nyaw` を起動します |
| `nyaw-<版>-amd64.deb` | Debian、Ubuntu | `sudo apt install ./nyaw-<版>-amd64.deb` |
| `nyaw-<版>-x86_64.rpm` | Fedora など | `sudo dnf install ./nyaw-<版>-x86_64.rpm` |
| `nyaw-<版>-x86_64.pkg.tar.zst` | Arch Linux | `sudo pacman -U nyaw-<版>-x86_64.pkg.tar.zst` |

AppImage、tar.gz、deb は Debian 12 でビルドしていて、動作には Debian 12 相当以降の環境（glibc 2.36 以降）が必要です。rpm は Fedora 44、pkg.tar.zst は更新済みの Arch Linux でビルドするため、それより古い glibc の環境にはインストールできません。いずれも Vulkan に対応した GPU ドライバが必要です。deb、rpm、pkg.tar.zst は、必要なライブラリをパッケージの依存関係として導入します。AppImage と tar.gz を使う場合は、次のライブラリが導入されている必要があります。

- ALSA、PipeWire、libxkbcommon、Vulkan のローダー
- libX11、libXcursor、libwayland-client、libwayland-cursor（エミュレーターのウィンドウで使います）

AppImage の起動には FUSE（`fusermount3` または `fusermount`）も必要です。FUSE を使えない環境では、`--appimage-extract-and-run` を付けると展開してから起動します。

### アップデート

どの形式でも、設定のアップデート画面から更新できます。画面を起動せずに更新する場合は、`nyaw --update` を実行します。更新後は、`--update` を除いた引数で起動し直します。

- **AppImage、tar.gz**: ファイルを置き換えます。置き場所への書き込み権限が必要です。AppImage はファイル名を変えずに内容を置き換えるため、ファイル名の版は更新されません。
- **deb、rpm、pkg.tar.zst**: パッケージマネージャーでインストールします。デスクトップに表示される認証の画面で許可してください。polkit の認証エージェントが必要です。apt などのリポジトリは提供していません。

AppImage には、AppImageUpdate などの外部ツール向けの更新情報も埋め込んでいます。他の形式には、同じ書式の更新情報を `update-info` ファイルとして同梱しています。

コマンドライン版の `appimageupdatetool` は、既定では新しい版を別の名前のファイルとして保存します。この場合、SteamVR の自動起動には古いファイルが登録されたままになります。登録を保つには、`--overwrite` を指定して同じファイルを置き換えてください。

### SteamVR の自動起動

設定画面のほか、SteamVR の実行中に `nyaw --steamvr-autostart=on`（無効にする場合は `off`）を実行して切り替えられます。登録されるのは、有効にした時点のファイルのパスです。AppImage や tar.gz の置き場所を移動した場合や、別の名前のファイルに差し替えた場合は、一度無効にしてから有効にし直してください。

### 配布物の作成

`apps/nyaw/` で `cargo build --release` を実行してから、`installer/linux.sh` を実行します。引数で形式（`appimage`、`tar`、`deb`、`rpm`、`pacman`）を指定でき、省略するとすべて作成します。AppImage の作成には `mksquashfs` と `zsyncmake` が必要です。作成した配布物が要求する glibc の版は、ビルドした環境によって決まります。

## 対応状況

🟢 は対応済み、🟡 は一部のみ対応または未検証、🔴 は未対応、- は仕様上対応できないことを表します。各 OS の「共通実装」は VR ランタイムに依存しない部分（画面、ロジック、OS との連携）の対応状況を、「OpenVR」と「OpenXR」はその OS でそのランタイムを使用したときの対応状況を表します。

<table>
<thead>
<tr><th rowspan="2">機能</th><th colspan="3">Windows</th><th colspan="3">Linux<a href="#note-linux"><sup>*1</sup></a></th></tr>
<tr><th>共通実装</th><th>OpenVR</th><th>OpenXR<a href="#note-openxr"><sup>*2</sup></a></th><th>共通実装</th><th>OpenVR</th><th>OpenXR<a href="#note-openxr"><sup>*2</sup></a></th></tr>
</thead>
<tbody>
<tr><td>オーバーレイとしてのパネルの表示</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>VR 機器なしでの動作（novr エミュレーター）</td><td align="center">🟢</td><td align="center">-</td><td align="center">-</td><td align="center">🟡<a href="#note-novr"><sup>*3</sup></a></td><td align="center">-</td><td align="center">-</td></tr>
<tr><td>コントローラによるパネルの操作（レーザー・クリック・スクロール）</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>パネルの掴み移動と、手・HMD への取り付け</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>パネルのトラッカーへの取り付け</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-openxr-ext"><sup>*4</sup></a></td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡<a href="#note-openxr-ext"><sup>*4</sup></a></td></tr>
<tr><td>ハンドトラッキングによる操作</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-openxr-ext"><sup>*4</sup></a></td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡<a href="#note-openxr-ext"><sup>*4</sup></a></td></tr>
<tr><td>手首の時計</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟢</td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>ダッシュボードとクイック設定</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>設定画面</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>セットアップウィザード</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>仮想キーボードによる nyaw の画面への文字入力</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>仮想キーボードによる他のアプリへのキー入力</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-linux-desktop"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>OS の通知のトースト表示</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-linux-notifications"><sup>*9</sup></a></td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>画面・ウィンドウの配信</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-linux-desktop"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>配信中の画面・ウィンドウへの操作</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡<a href="#note-linux-desktop"><sup>*7</sup></a></td><td align="center">🟡</td><td align="center">🟡</td></tr>
<tr><td>アプリの一覧と起動</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🔴</td><td align="center">🔴</td><td align="center">🔴</td></tr>
<tr><td>再生中のメディアの表示と操作</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢<a href="#note-linux-media"><sup>*8</sup></a></td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>空間音響（Steam Audio の HRTF）</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>視野に合わせた HUD の配置</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>距離に応じた描画解像度の調整（LOD）</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>文字サイズの変更と太字化</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>表示言語の切り替え（日本語・英語）と OS の言語の検出</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟡</td></tr>
<tr><td>コントローラなどの電池残量の表示</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td><td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td></tr>
<tr><td>ランタイムの起動に合わせた自動起動</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td><td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td></tr>
<tr><td>ダッシュボード表示中のゲームへの入力のブロック</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td><td align="center">🟢</td><td align="center">🟡</td><td align="center">-<a href="#note-runtime-api"><sup>*5</sup></a></td></tr>
<tr><td>アップデートの確認と適用</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢</td><td align="center">🟢<a href="#note-update"><sup>*6</sup></a></td><td align="center">🟢</td><td align="center">🟡</td></tr>
</tbody>
</table>

<a name="note-linux"></a>\*1 Linux では、HMD を接続しない SteamVR（null ドライバ）にオーバーレイとして接続し、パネルが SteamVR のコンポジタに合成されることを確認しました。共通実装の列は、エミュレーターを用いたテストで検証しています。実機の HMD とコントローラは未検証であり、OpenVR の列ではそれらを必要とする機能を 🟡 としています。🔴 の機能は、OS との連携（アプリの一覧と起動）を Windows でのみ実装しています。

<a name="note-openxr"></a>\*2 OpenXR のオーバーレイには `XR_EXTX_overlay` に対応したランタイム（Monado など）が必要です。SteamVR の OpenXR ランタイムはこの拡張に対応していないため、SteamVR では `--openxr` を指定しても OpenVR で接続します。OpenXR は Windows の Monado（HMD のシミュレーション）でのみ検証しており、実機のコントローラと Linux での動作は未検証です。

<a name="note-novr"></a>\*3 Linux ではエミュレーターのウィンドウの表示までを確認しています。エミュレーターのウィンドウへのマウスとキーボードの入力は未検証です。

<a name="note-openxr-ext"></a>\*4 ランタイムが対応する拡張（トラッカーは `XR_HTCX_vive_tracker_interaction`、ハンドトラッキングは `XR_EXT_hand_tracking`）を提供する場合に限り動作します。

<a name="note-runtime-api"></a>\*5 OpenXR には、デバイスの電池残量の取得、ランタイムへのアプリの自動起動の登録、他のアプリへの入力の遮断を行う標準の API がありません。

<a name="note-update"></a>\*6 Windows はインストーラーで、Linux は配布物の形式ごとの方法で適用します（「Linux の配布物」の「アップデート」を参照）。`cargo build` の成果物など、配布物から起動していない Linux のビルドは更新を確認しません。Linux の更新は、エミュレーターと各ディストリビューションの隔離環境で、検証用のリリース一覧を使って確認しました。公開されたリリースからの更新と、polkit の認証の画面は未確認です。

<a name="note-linux-desktop"></a>\*7 Linux で配信できるのはディスプレイ（画面）のみで、個別のウィンドウは配信できません。表示サーバーに応じて、X11 では XSHM と XTest、wlroots 系のコンポジタでは ext-image-copy-capture（無ければ wlr-screencopy）と仮想ポインタ・仮想キーボード、その他の Wayland（KDE Plasma、GNOME など）では xdg-desktop-portal と PipeWire を使います。portal では初回にデスクトップに表示される確認画面で、共有するディスプレイを選んで許可する必要があります（パネルには許可待ちである旨を表示します）。X11、KDE Plasma、niri、Hyprland、ShojiWM で検証しました。wlr-screencopy で取り込む場合は OS のカーソルの画像を取得できないため、nyaw のポインタを表示します。portal ではキー配列に無い文字を入力できない場合があります。

<a name="note-linux-media"></a>\*8 Linux では、MPRIS（D-Bus）に対応したプレイヤーを表示して操作します。KDE Plasma で Spotify と Chromium 系のブラウザ（Helium）を使い、情報の取得を検証しました。再生・一時停止、シーク、曲送り、曲戻しは Spotify で検証しました。アプリの画面を前面に出す操作は、プレイヤーへの要求が届くことまでを確認しており、ウィンドウが前面に出ることは未検証です。アプリのアイコンは、`.desktop` ファイルが指す PNG（絶対パス、hicolor テーマ、pixmaps）がある場合に表示します。

<a name="note-linux-notifications"></a>\*9 Linux では D-Bus の通信を監視して通知を取得します。通知のクリックとボタンの操作は、KDE Plasma、GTK の通知、mako（画面に表示中の通知）でアプリに届けます。それ以外の環境（GNOME の一般の通知、dunst、swaync など）ではボタンを表示せず、本文のクリックで、D-Bus からの起動に対応したアプリを開きます。通知の削除は、GNOME の一般の通知と KDE のポータルの通知では nyaw の一覧にだけ反映します。受信、操作、削除は、KDE Plasma のデスクトップと、隔離した環境の mako、dunst、swaync、Quickshell、GNOME Shell で確認しました。

## ライセンス

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/license-diagram/images/license-ja-dark.svg">
    <img src="docs/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</p>

対象ごとに適用されるライセンスが異なります。各ライセンスの全文はリンク先を参照してください。

- **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[追加許可](LICENSE-EXCEPTION)あり）
- **再利用可能な基盤クレート**: [MIT ライセンス](LICENSE-MIT) OR [Apache-2.0 ライセンス](LICENSE-APACHE)
  - 各クレートのライセンスは、それぞれの `Cargo.toml` の `license` フィールドに記載しています。
- **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](LICENSE-BRAND)

過去に MIT または Apache-2.0 で公開した版は、引き続きその条件で利用できます。

### 第三者の素材・ソースコード

同梱している第三者の素材やソースコード（`apps/nyaw/vendor`、フォント、アイコンなど）には、それぞれの配置先に記載したライセンスが適用されます。

- **絵文字グラフィック**: [Twemoji](https://github.com/jdecked/twemoji) v17.0.3 の SVG を同梱しています（Graphics: Twitter, Inc. and contributors / [CC BY 4.0](apps/nyaw/crates/design/twemoji/LICENSE-GRAPHICS)）。
- **キーボードの配列データ**: [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) 2.48 の配列データと、libX11 の Compose データを同梱しています。利用条件は、それぞれ [COPYING](apps/nyaw/crates/subsystems/keyboard/data/COPYING) と各ファイルの表記、[COPYING-libX11](apps/nyaw/crates/subsystems/keyboard/data/COPYING-libX11) を参照してください。
- **コントローラ画像（`assets/renders`）**: 上記のライセンス（GPL-3.0-or-later / MIT / Apache-2.0 / ブランド資産の利用条件）の対象外です。利用条件は [acknowledgements.md](assets/renders/acknowledgements.md) を参照してください。
