# libpanther/subsystems

層・依存方向・OS バックエンドの配置・再エクスポートを変えるときは [panther-architecture-boundaries スキル](../../../.agents/skills/panther-architecture-boundaries/SKILL.md) を読む。

`net`・`update`・`notifications`・`wm`・`ime` の外部通信・更新検証・D-Bus／OS 間の信頼境界を変えるときは [external-contracts-and-security スキル](../../../.agents/skills/external-contracts-and-security/SKILL.md) を読む。

層: 1 Subsystems

OS、VR ランタイム、コントローラ入力機器、および描画環境の差異を吸収するサブシステム群の入口となるクレート。カーネルが使うサブシステムを再エクスポートし、VR ランタイムの生入力を [`input`](input/AGENTS.md) の変換に通し、上位層に対して生入力を含まない正規化された共通フレーム（`Frame`）を供給する。

本クレートの `Subsystems` 構造体が所有するのは VR ランタイムと入力の状態に加え、音声（`audio::Engine`）、再生中のメディア（`media::Media`）、OS の通知（`notifications::Notifications`）、文字の変換（`ime::Ime`）である。これらのワーカーは `Subsystems::start_workers` が起動し、カーネルは起動時にそれを呼び、操作はフィールドへの委譲で行う（テスト用のカーネルは起動しない）。OS キーボード（`os::keyboard::Watcher`）とデスクトップ配信（`desktop::Stream`）は、使用開始時にカーネルが起動して保持する。

上位の設定管理、パネル管理、UI ロジックには一切依存しない。

## アーキテクチャ境界と責務分離

OS やハードウェアの差異を本クレートおよび配下のサブシステムクレート内に閉じ込めることで、上位層における環境別の条件分岐を排除する。

```text
アプリケーション
├ UI（GPUI による描画と入力変換）
├ オーバーレイ（3次元空間パネル管理・姿勢計算）
└ カーネル（設定・フレーム進行・全体統括）
    └ Subsystems（libpanther/subsystems）
        ├ apps/          アプリの解決（名前・実行ファイル名・アイコン。Windows では起動も）
        ├ os/            OS 差異（パス、高精度タイマー、OS 入力）
        ├ vr/            VR ランタイム（OpenVR / OpenXR / novr）
        ├ input/         コントローラ機種プロファイルと共通アクション変換
        ├ rendering/     GPUI オフスクリーン描画・ピクセル転送
        ├ audio/         音声出力・空間音響処理
        ├ desktop/       画面・ウィンドウキャプチャと OS 入力注入
        │  └ compositor/ desktop の内部部品（Linux の内蔵の Wayland コンポジタ。desktop だけが依存する）
        ├ wm/            Linux のコンポジタごとの差（ウィンドウの一覧・前面化・キーとポインタ。GNOME と KDE には注入する）
        ├ media/         再生中メディアの取得・制御
        ├ notifications/ OS 通知の監視と起動連携
        ├ keyboard/      仮想キーボード配列データ
        └ ime/           アプリの中の入力欄の文字の変換
```

`net/`（プラグインの通信）、`update/`（リリースの取得とインストーラーの検証・起動）、`diagnostics/`（起動時の環境情報）はカーネルが使わないため、本クレートは依存も再エクスポートもしない。使うクレートが直接依存する。変更したときに、カーネルより上のすべてが再ビルドされるのを避けるためである。

### 実装原則

- **共通フレームの供給**: `Subsystems::poll()` は、ランタイムの生入力取得、機種別プロファイル変換、およびヒステリシス計算を内部で完結させる。変換と履歴は `input::History` が持つ。生成される `input::Frame` は正規化された `ControllerState` 配列、デバイス姿勢、トラッカー情報、および終了要求のみを含み、生入力や機種プロファイル名は上位へ露出させない。
- **入力履歴の管理**: コントローラの接続切断や機種変更が発生した際は、内部で保持している入力履歴を即座に破棄する。
- **上位層の非関知**: オーバーレイ層は正規化された共通アクションのみを受け取り、光線交差判定やドラッグ操作を処理する。ハードウェア固有の閾値やプロファイル差分を意識することはない。
- **OS バックエンドの分離**: サブシステムは Windows と Linux のバックエンドを持ち、境界は特定の OS に依存しない設計を維持する。他の OS への対応も、上位層を変更することなくバックエンドの追加によって実現する。

## 主な公開 API

```rust
Subsystems::{
    with_backend,  // 指定バックエンドでの初期化
    poll,          // フレーム更新と共通 Frame の取得
};
Frame;             // HMD姿勢、コントローラ状態、終了要求を含む共通フレーム
ControllerState;   // 正規化されたコントローラ状態
os;                // OS サブシステムの再エクスポート
rendering;         // 描画サブシステムの再エクスポート
```

## 各サブシステムとの協調方針

- **ログ出力**: ログの保存先パスは `subsystems::os` が提供するが、ファイル出力、世代管理、およびローテーション方針は `logger` が所有する。
- **リソース解放**: パネル終了時のフェード完了を待ってリソースを解放する判断は `overlay` が担い、`subsystems::rendering` は指示された破棄要求のみを実行する。
- **ウィンドウの性質**: 非表示や透過といったウィンドウの運用方針は `panels` が決定し、オフスクリーン描画サイズの補正や LOD スケーリングの実装手段は `rendering` が吸収する。
