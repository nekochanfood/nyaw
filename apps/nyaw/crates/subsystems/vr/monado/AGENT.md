# crates/subsystems/vr/monado

層: 1 Subsystems（`vr` の部品）

Monado 系の OpenXR ランタイム（Monado 本体と、libmonado の API を持つ派生。WiVRn など）専用の処理。ほかのランタイムの処理は入れない。

- **`open`**: `openxr_scene::Opener`。使用中のランタイムのライブラリのそばの libmonado（WiVRn は `libmonado_wivrn.so`）か、システムの `libmonado` を実行時に読み込んで接続し、`PrimaryProbe` を返す。読み込めなければ `None`（その場合、主アプリでの絞り込みは行わない）。
- **`connect_runtime` / `connect_loaded`**: 同じ探し方で [`Connection`] を返す。`connect_loaded` は、このプロセスが読み込んだランタイム（`openxr_scene::loaded_runtime_library`）から探す（Linux のみ）。`vr` の OpenXR バックエンドは、主アプリの判別を行う背景スレッドとは別に接続を持ち、読み取りと操作に使う。
- **主アプリの判別**: クライアントの状態の bit 0（`MND_CLIENT_PRIMARY_APP`）が立つものを主アプリとする。識別子はプロセス ID ではないので、分かるのはアプリ名までである。
- **読み取り**: クライアントの一覧（名前、主アプリ・オーバーレイ・フォーカスの状態、遮断中の入出力の種類）、デバイスの一覧（名前、役目、電池の残量）、トラッキング原点の一覧と補正。デバイスの役目は `mnd_root_get_device_from_role` で調べ、電池は `mnd_root_get_device_battery_status` で読む（申告しないデバイスは残量なし）。
- **書き込み**: 主アプリとフォーカスの切り替え（識別子でも、プロセス名でちょうど 1 つに一致するクライアントでも）、ローカル空間のリセンター、位置の基準とトラッキング原点への補正、パススルーのクロマキー。記号が無い古い libmonado では、その操作を行わない（失敗として `false` を返す）。
- **入力の遮断**: `mnd_root_set_client_io_blocks`（API 1.6 以上。無ければ何もしない）で主アプリの入力（`MND_IO_BLOCK_INPUTS`）だけを設定する。他の種類の遮断はクライアントの状態（bit 6〜9）から読み取って維持し、解除も入力のビットだけを戻す。遮断を設定したクライアントの識別子を覚えておき、主アプリが入れ替わったら古い側を解除して新しい側に設定し直す。接続を閉じる前にも、自分が設定した遮断を解除する（遮断はサーバー側の主アプリの状態で、接続を閉じても残ることを WiVRn で確かめた）。起動時に残っていた遮断の解除（`clear_leftover_input_block`）は、誰が設定したか区別できないため、入力のビットだけを戻す。
- **確認の範囲**: WiVRn（Linux、Meta Quest 3）で、主アプリ（VRChat）とオーバーレイ（nyaw、wayvr）が区別できること、デバイスの一覧、ヘッドセットの電池の残量（充電中、100%。コントローラは残量なしを返した）が読めることを確かめた。書き込み系（主アプリの切り替え、リセンター、補正、クロマキー）と入力の遮断は実機未確認である。Monado 本体の `libmonado.so` は未確認。
  - 偽の libmonado（`tests/fake_libmonado.rs`。C で書いた偽のライブラリをビルドして読み込み、すべての FFI を通す。C コンパイラが要るため `--ignored`）で、記号名・呼び出し規約・構造体の並びと、操作が偽の側の状態に反映されることを確かめる。`cargo test -p monado --test fake_libmonado -- --ignored` で実行する（偽のライブラリのパスを `FAKE_LIBMONADO` で指定することもできる）。記号の無い古い偽物と、取得に失敗する偽物で、読めない場合の扱いも確かめる。CI の Linux の test ジョブと、カバレッジの計測（`coverage.yml`）でも `--ignored` のケースとして実行する。本物のランタイムでの確認は、上のとおり別途行う。入力の遮断の設定・解除・残存・主アプリの入れ替わり・起動時の残存の解除も、この検証で確かめる。
