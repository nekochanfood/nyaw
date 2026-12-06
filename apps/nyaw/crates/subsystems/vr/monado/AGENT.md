# crates/subsystems/vr/monado

層: 1 Subsystems（`vr` の部品）

Monado 系の OpenXR ランタイム（Monado 本体と、libmonado の API を持つ派生。WiVRn など）専用の処理。ほかのランタイムの処理は入れない。

- **`open`**: `openxr_scene::Opener`。使用中のランタイムのライブラリのそばの libmonado（WiVRn は `libmonado_wivrn.so`）か、システムの `libmonado` を実行時に読み込んで接続し、`PrimaryProbe` を返す。読み込めなければ `None`（その場合、主アプリでの絞り込みは行わない）。
- **主アプリの判別**: クライアントの状態の bit 0（`MND_CLIENT_PRIMARY_APP`）が立つものを主アプリとする。識別子はプロセス ID ではないので、分かるのはアプリ名までである。
- **確認の範囲**: WiVRn（Linux、Meta Quest 3）で、主アプリ（VRChat）とオーバーレイ（nyaw、wayvr）が区別できることを確かめた。Monado 本体の `libmonado.so` は未確認。
- **今後**: 入力の遮断、電池、デバイス一覧など、libmonado でできる操作は issue #412 にまとめてある。
