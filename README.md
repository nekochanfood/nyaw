<div align="center">
  <img src="assets/animations/logo-full/logo-full-light.webp" alt="nyaw" width="364">
  <p>VR オーバーレイアプリ</p>
</div>

nyaw は、VR 空間にパネルを表示して操作するオーバーレイアプリです。

## 主な機能

- 手首の時計とダッシュボード
- 画面の配信と、配信中の画面の操作
- 再生中のメディアの表示と操作
- OS の通知の表示
- 仮想キーボードによる文字入力

使える機能は OS と VR ランタイムによって異なります。詳しくは[対応状況](docs/compatibility.md)を参照してください。

## 動作環境

SteamVR か、対応する OpenXR ランタイムが必要です。条件と使える機能の違いは [VR ランタイム](#vr-ランタイム)を参照してください。OS ごとの要件は次のとおりです。

### Windows

x64 版の Windows が必要です。

### Linux

x86_64 の環境と、Vulkan 対応の GPU ドライバが必要です。配布形式ごとの要件は[インストール](#インストール)を参照してください。

## インストール

[Releases](https://github.com/nekochanfood/nyaw/releases) から、環境に合うファイルをダウンロードしてください。ファイル名の `<版>` にはバージョン番号が入ります。

### Windows

`nyaw-<版>-setup.exe` を実行してください。現在のユーザーのフォルダ（`%LOCALAPPDATA%\Programs\nyaw`）にインストールされるため、管理者権限は不要です。インストール後はスタートメニューから起動できます。

### Linux

Linux 向けのファイルは、2026.0.5-beta.3 以降のリリースに添付されています。

| ファイル | 対象環境 | 動作要件 | 導入・起動方法 |
| --- | --- | --- | --- |
| `nyaw-<版>-x86_64.AppImage` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） | `chmod +x` で実行権限を付与して起動 |
| `nyaw-<版>-x86_64.tar.gz` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） | 展開して `nyaw/nyaw` を起動 |
| `nyaw-<版>-amd64.deb` | Debian / Ubuntu | Debian 12 以降 | `sudo apt install ./nyaw-<版>-amd64.deb` |
| `nyaw-<版>-x86_64.rpm` | Fedora など | Fedora 44 以降 | `sudo dnf install ./nyaw-<版>-x86_64.rpm` |
| `nyaw-<版>-x86_64.pkg.tar.zst` | Arch Linux | 更新済みの Arch Linux | `sudo pacman -U nyaw-<版>-x86_64.pkg.tar.zst` |

`deb`・`rpm`・`pkg.tar.zst` を使う場合は、パッケージマネージャーが依存ライブラリも自動で導入します。`AppImage` と `tar.gz` を使う場合は、次のライブラリを事前に導入してください。

- **必要なライブラリ**: ALSA、PipeWire、libxkbcommon、Vulkan ローダー、libX11、libXcursor、libwayland-client、libwayland-cursor
- **FUSE（`AppImage` のみ）**: 実行に FUSE が必要です。FUSE が使えない環境では、`--appimage-extract-and-run` オプションを付けて起動してください。

## 起動

起動方法は OS によって異なります。初回の起動では、セットアップウィザードが表示されます。

### Windows

スタートメニューから起動します。コマンドで起動する場合の実行ファイルは `%LOCALAPPDATA%\Programs\nyaw\nyaw.exe` です。

### Linux

| 配布形式 | 実行ファイル |
| --- | --- |
| `deb`・`rpm`・`pkg.tar.zst` | `nyaw`（アプリの一覧からも起動できます） |
| `AppImage` | ダウンロードした `AppImage` ファイル |
| `tar.gz` | 展開先の `nyaw/nyaw` |

以降のコマンド例にある `nyaw` は、お使いの環境の実行ファイルに置き換えて実行してください。

## VR ランタイム

起動時に、利用できる VR ランタイムを自動で選びます（SteamVR を優先します）。VR ランタイムが見つからない場合は、エラーを表示して終了します。優先する VR ランタイムは、次のオプションで指定できます。

| オプション | 優先する VR ランタイム |
| --- | --- |
| `--openvr` | SteamVR（OpenVR） |
| `--openxr` | OpenXR |

ランタイムと OS ごとの検証状況は、[対応状況](docs/compatibility.md)を参照してください。

### SteamVR（OpenVR）

SteamVR と同時に nyaw を起動する設定は、設定画面の「SteamVR と連動して起動」で切り替えます。SteamVR の実行中は、次のコマンドでも切り替えられます。

```sh
nyaw --steamvr-autostart=on   # 有効化
nyaw --steamvr-autostart=off  # 無効化
```

自動起動には、有効化した時点の実行ファイルのパスが登録されます。実行ファイルを移動・リネームした場合は、もう一度有効化してください。

### OpenXR

- `XR_EXTX_overlay` に対応したランタイム（Monado など）が必要です。
- SteamVR を使う場合は、`--openxr` を指定しても OpenVR で接続します。
- OpenXR に標準 API がないため、電池残量の表示、ランタイムと連動した自動起動、ダッシュボード表示中のゲームへの入力のブロックは使えません。

## アップデート

アプリの設定画面か、`nyaw --update` コマンドで更新できます。コマンドで更新すると、更新後に `--update` を除いた引数を引き継いで起動します。

プレリリース版も受け取る場合は、設定の「アップデートチャンネル」で「ナイトリー（プレリリース版を含む）」を選んでください。更新の適用方法は、OS によって異なります。

### Windows

nyaw が新しいインストーラーをダウンロードし、画面を表示せずに適用します。管理者権限は不要です。

### Linux

- **`AppImage`・`tar.gz`**: 実行ファイルを直接置き換えます（配置先への書き込み権限が必要です）。
- **`deb`・`rpm`・`pkg.tar.zst`**: パッケージマネージャーで更新します（polkit 認証エージェントが必要です）。

> [!TIP]
> 外部の `appimageupdatetool` を使う場合は、`--overwrite` を指定して同じファイルを上書きしてください。別名で保存すると、SteamVR の自動起動に古いファイルパスが残ります。

## 不具合の報告

不具合は [Issues](https://github.com/nekochanfood/nyaw/issues) で報告してください。報告には、次のログファイルの該当箇所を添付してください。

| OS | ログファイル |
| --- | --- |
| Windows | `%LOCALAPPDATA%\nyaw\logs\nyaw.log` |
| Linux | `~/.local/state/nyaw/logs/nyaw.log`（`XDG_STATE_HOME` を設定している場合は `$XDG_STATE_HOME/nyaw/logs/nyaw.log`） |

ログは起動のたびに作り直されます。直前の起動のログは、同じ場所の `nyaw-prev.log` に残ります。

## ドキュメント

詳しい情報と開発者向けの手順は、[docs](docs/README.md) にまとめています。

- [対応状況](docs/compatibility.md)
- [ビルドと起動](docs/development/build.md)（開発者向け）
- [配布物の作成](docs/development/packaging.md)（開発者向け）

## ライセンス

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/license-diagram/images/license-ja-dark.svg">
    <img src="assets/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</div>

対象ごとに適用されるライセンスが異なります。

- **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[追加許可](LICENSE-EXCEPTION)あり）
- **再利用可能な基盤クレート**: [MIT ライセンス](LICENSE-MIT) OR [Apache-2.0 ライセンス](LICENSE-APACHE)（各クレートの `Cargo.toml` に記載）
- **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](LICENSE-BRAND)

### 第三者の素材・ソースコード

同梱している第三者の素材・ソースコード（`apps/nyaw/vendor`、フォント、アイコンなど）には、各配置先のライセンスが適用されます。

- **絵文字グラフィック**: [Twemoji](https://github.com/jdecked/twemoji) v17.0.3 の SVG（Graphics: Twitter, Inc. and contributors / [CC BY 4.0](apps/nyaw/crates/design/twemoji/LICENSE-GRAPHICS)）
- **キーボード配列・Compose データ**: [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) 2.48（[COPYING](apps/nyaw/crates/subsystems/keyboard/data/COPYING)）および libX11 Compose データ（[COPYING-libX11](apps/nyaw/crates/subsystems/keyboard/data/COPYING-libX11)）
- **コントローラ画像（`assets/renders`）**: 上記ライセンスの対象外です。利用条件は [acknowledgements.md](assets/renders/acknowledgements.md) を参照してください。
