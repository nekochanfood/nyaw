# VR ランタイム

[← ドキュメントの目次](README.md)

起動時に、利用できる VR ランタイムを自動で選びます（SteamVR を優先します）。VR ランタイムが見つからない場合は、エラーを表示して終了します。優先する VR ランタイムは、次のオプションで指定できます。

| オプション | 優先する VR ランタイム |
| --- | --- |
| `--openvr` | SteamVR（OpenVR） |
| `--openxr` | OpenXR |

ランタイムと OS ごとの検証状況は、[対応状況](compatibility.md)を参照してください。

## SteamVR（OpenVR）

SteamVR と同時に nyaw を起動する設定は、設定画面の「SteamVR と連動して起動」で切り替えます。SteamVR の実行中は、次のコマンドでも切り替えられます。`nyaw` は、[使い方](usage.md)に示す実行ファイルに置き換えてください。

```sh
nyaw --steamvr-autostart=on   # 有効化
nyaw --steamvr-autostart=off  # 無効化
```

自動起動には、有効化した時点の実行ファイルのパスが登録されます。実行ファイルを移動・リネームした場合は、もう一度有効化してください。

## OpenXR

-   `XR_EXTX_overlay` に対応したランタイム（Monado など）が必要です。
-   SteamVR を使う場合は、`--openxr` を指定しても OpenVR で接続します。
-   OpenXR に標準 API がないため、電池残量の表示、ランタイムと連動した自動起動、ダッシュボード表示中のゲームへの入力のブロックは使えません。
