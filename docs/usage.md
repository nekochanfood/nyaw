# 使い方

[← ドキュメントの目次](README.md)

起動方法は OS によって異なります。初回の起動では、セットアップウィザードが表示されます。

## Windows での起動

スタートメニューから起動します。コマンドで起動する場合の実行ファイルは `%LOCALAPPDATA%\Programs\nyaw\nyaw.exe` です。

## Linux での起動

| 配布形式 | 実行ファイル |
| --- | --- |
| `deb`・`rpm`・`pkg.tar.zst` | `nyaw`（アプリの一覧からも起動できます） |
| `AppImage` | ダウンロードした `AppImage` ファイル |
| `tar.gz` | 展開先の `nyaw/nyaw` |

## コマンドライン

以降のコマンド例にある `nyaw` は、お使いの環境の実行ファイルに置き換えて実行してください。

```sh
nyaw                          # 利用できる VR ランタイムを自動で選んで起動します
nyaw --openvr                 # SteamVR（OpenVR）を優先して起動します
nyaw --openxr                 # OpenXR を優先して起動します
nyaw --update                 # 更新を確認して適用します
nyaw --steamvr-autostart=on   # SteamVR と連動した起動を有効にします
nyaw --steamvr-autostart=off  # SteamVR と連動した起動を無効にします
```
