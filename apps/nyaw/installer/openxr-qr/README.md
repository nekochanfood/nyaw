# Linux の OpenXR で QR コードを読む

主アプリの左目に描画された QR コードを nyaw の両手の枠で読み取れます。別アプリのオーバーレイ、パススルー、投影レイヤー以外に描いた UI は写りません。

## 使い方

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:914c536fff00c1d9d1302c058c0c4a15bcaf62ecf5ef0a46c12c2dd720827d20 -->

1. nyaw を OpenXR のオーバーレイとして使える環境を用意します。主アプリと nyaw を同じ Linux ユーザー、同じ `XDG_RUNTIME_DIR` で動かします。このディレクトリはそのユーザーが所有するモード `0700` の絶対パスで、両方のプロセスから同じパスで見える必要があります。nyaw の配布版は `$XDG_RUNTIME_DIR/nyaw-qr-v1.sock` で待ち受けます（デバッグビルドは `nyaw-dev-qr-v1.sock`）。
2. 撮影を許可する主アプリ **1 本だけ** に次の環境変数を指定して起動します。`OPENXR_QR_SOCKET` には nyaw が待ち受けるパスと同じ値を指定します。シェル全体や nyaw には指定しません。

   ```sh
   XR_API_LAYER_PATH=/usr/lib/nyaw/openxr-qr \
   XR_ENABLE_API_LAYERS=XR_APILAYER_NYAW_qr \
   OPENXR_QR_SOCKET="$XDG_RUNTIME_DIR/nyaw-qr-v1.sock" \
   hello_xr -g Vulkan2
   ```

   `hello_xr -g Vulkan2` を対象のコマンドに置き換えます。tar.gz 版は展開先の `nyaw` ディレクトリの絶対パスを指定します。AppImage 版は `--appimage-extract usr/lib/nyaw/openxr-qr` で取り出し、`squashfs-root/usr/lib/nyaw/openxr-qr` の絶対パスを使います。更新後は取り出し直してください。
3. 主アプリがステレオの描画を始めると、nyaw のダッシュボードに QR コードのボタンが現れます。ボタンを押し、両手のグリップで QR コードを囲んでから放します。

<!-- /coderabbit-ai-generated:v1 -->
4. 無効にするには環境変数を外して主アプリを起動し直します。

API Layer は主アプリのプロセス内で動きます。外部レイヤーの利用が認められているアプリに限って有効にしてください。有効な間は同じユーザーのプロセスが撮影を要求できます。要求時だけ画像を GPU から読み、無名のメモリファイルで受け渡します。撮影時には GPU の完了を待つため、描画が一時的に止まる場合があります。

## 対応範囲

- Linux x86_64 の OpenXR ローダーと Vulkan。ランタイムには nyaw のオーバーレイ用の `XR_EXTX_overlay` が必要です。
- 最初の Vulkan セッションで、最初のステレオ投影レイヤーの左目を使います。アプリが独自の視野角や姿勢を使うと枠の位置がずれる場合があります。
- 通常の RGBA8 / BGRA8（UNORM または sRGB）、サンプル数 1、転送元として使える動的なカラー画像が対象です。保護された画像は扱いません。追跡するスワップチェーンは最大 16 本、各 32 枚まで、切り出しは各辺 4096 ピクセルまでです。
- OpenVR ゲーム、Proton、VRChat、WiVRn での動作は未確認です。

## 開発時の検証

OpenXR SDK（`openxr_loader_negotiation.h` を含む版）、Vulkan の開発パッケージ、C++17 コンパイラを用意し、`apps/nyaw` から実行します。

```sh
dir=installer/openxr-qr
mkdir -p target/openxr-qr
c++ -std=c++17 "$dir/tests.cpp" -lvulkan -o target/test-openxr-qr
target/test-openxr-qr
c++ -std=c++17 -O2 -fvisibility=hidden -fPIC -shared "$dir/layer.cpp" -lvulkan -o target/openxr-qr/libnyaw_qr.so
cp "$dir/nyaw.json" target/openxr-qr/
cargo test -p vr --no-default-features --features openxr
cargo test -p kernel capture
```

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:01eec4377b00fab942b22386401a18add8a804dcd57bd4415161e706c5cd4aeb -->

実動作のテストでは、主アプリに `XR_API_LAYER_PATH`（上の `target/openxr-qr` の絶対パス）、`XR_ENABLE_API_LAYERS=XR_APILAYER_NYAW_qr`、`OPENXR_QR_SOCKET="$XDG_RUNTIME_DIR/app-dev-qr-v1.sock"` を指定して起動します。テストはアプリ識別子 `app` で待ち受けるので、主アプリとテストで同じ `XDG_RUNTIME_DIR` を使います。左目の中央半分に文字列 `openxr-capture` の QR コード全体を余白込みで描き、nyaw を終了した状態で別の端末から次を実行します。テスト側には API Layer 用の環境変数を設定しません。

<!-- /coderabbit-ai-generated:v1 -->

```sh
cargo test -p vr --no-default-features --features openxr reads_openxr_qr -- --ignored --nocapture
```
