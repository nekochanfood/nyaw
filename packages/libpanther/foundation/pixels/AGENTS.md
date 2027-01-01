# libpanther/foundation/pixels

層: 0 基盤

表示サーバーや UI の描画が書き込んだ画像を、CPU で並べ替えずに GPU へ取り込むための型を定義する。画面を取り込む [`desktop`](../../subsystems/desktop/AGENTS.md) と UI を描く [`rendering`](../../subsystems/rendering/AGENTS.md) が作り、VR ランタイムへ送る [`vr`](../../subsystems/vr/AGENTS.md) が読み出す。作る側と読む側が互いに依存しないよう、依存を持たないクレートに分ける。

層 0 のクレートの中で OS 限定の型を持つのはこのクレートだけである。`Memory::DmaBuf` は Linux の DMA-BUF、`Memory::OpaqueFd` は Linux で別の Vulkan デバイスが描いた絵、`Memory::D3d11` は Windows の D3D11 の共有テクスチャを表し、`#[cfg(...)]` で切り替える。共有する型に fd やハンドルを含める必要があるため、基盤層の例外とする。

## 主な公開 API

```rust
PixelFormat;    // 画素の並び（DRM の fourcc との対応）
Memory;         // 画像の置き場所（DMA-BUF、共有メモリ、別のデバイスが描いた絵）
HostMemory;     // 共有メモリ上の画像の位置
ExternalImage;  // 書き込み元へ返すまで保持する画像
ImportFormats;  // GPU が取り込める形式
GpuId;          // GPU とドライバーの識別子（別のデバイスが描いた絵を渡せるかを決める）
Icon;           // アイコンの絵（RGBA）。`apps` と `desktop` が再エクスポートする
Cursor;         // OS のカーソルの絵と指す点。`desktop` が作り、`overlay` が描く
```

`vr` は外部の画像の型を再エクスポートする。上位層は `vr`（`kernel` の再エクスポート経由）から参照する。

## 共有メモリの安全性

共有メモリは生ポインタで受け渡す。指す先の有効期間と、返却まで内容が変わらないことは型で表せないため、`HostMemory::new` を `unsafe` にし、呼び出し側がその約束を負う。`ExternalImage` の項目は非公開で、生成後に位置や大きさを変えられない。`ExternalImage::new` は画像が共有メモリの範囲に収まることを確かめ、収まらない画像は直ちに返却して `None` を返す。この検査により、CPU の読み出し（`host_bytes`）と GPU の取り込みは範囲外を読まない。
