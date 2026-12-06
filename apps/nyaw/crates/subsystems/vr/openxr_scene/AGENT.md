# crates/subsystems/vr/openxr_scene

層: 1 Subsystems（`vr` の部品）

OpenXR の実行中のゲーム（主アプリ）の候補を、ランタイムによらず推定する。仕様の全体は [`../AGENT.md`](../AGENT.md) の「実行中のゲーム」にある。

- **`Clients`**: 使用中のランタイムのライブラリを読み込んでいる、自分以外のプロセスを、背景のスレッドで探し続ける（Linux のみ。ほかは常に空）。`pids()` が候補を返す。
- **`PrimaryProbe` / `Opener`**: ランタイムが主アプリの有無と名前を知らせる手段を持つ場合の差し込み口。`Clients::watch` へ `Opener` を並べて渡し、最初に作れたものを使う。
- **ランタイム固有の処理は、このクレートに入れない**。ランタイムごとのクレートに分ける（Monado 系は [`../monado`](../monado/AGENT.md)）。
