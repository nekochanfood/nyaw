# `notifications` の詳細リファレンス

`packages/libpanther/subsystems/notifications` を触るときに読む。OS の通知は「外部アプリが書いた内容」と「OS の通知サーバーが保持する状態」の両方であり、表示・ログ・クリック時の起動のすべてで信頼境界を意識する。

## 構成とスレッドモデル

- `src/lib.rs` に OS 非依存の処理（ワーカー、起動前から存在する通知の除外、内容変更時の置き換えと版管理、アプリごとのアイコンキャッシュ、公開 API）を置く。OS 依存は `Backend` トレイト（`read`・`plans`・`icon`・`activate`）を実装する `src/windows.rs`・`src/linux.rs` に置き、`backend()` で選ぶ。別 OS に対応するときは `Backend` を実装したファイルを足して `backend()` に登録する。
- `activate` は通知 ID とアプリ ID の両方を受け取る（OS によって通知 ID でしか対象を特定できないため）。通知の取得・内容の解析・アイコンのデコード・クリック時の対象アプリ起動は **すべてバックグラウンドスレッドで実行し、メインスレッドには最新の通知一覧のスナップショットだけを渡す**。アイコンはアプリごとに最初に得たものをキャッシュするので、通知ごとに送られる送信者の写真などをアイコンに出さない（SVG アイコンは非対応）。

## Windows の通知とボタンの選別

- 通知一覧は `UserNotificationListener` で取る（パッケージ ID を持たない Win32 アプリの通知も取れる）。アプリの起動前から存在した通知は初回走査で既読扱いにして新着として出さず、OS 側で消えたものは内部リストからも即座に消す（Linux は `lists_earlier` が `false` で初回から新着扱い）。
- リスナー API ではアクションボタンの詳細が取れないため、`%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` を `winsqlite3.dll` で **読み取り専用** に開いて元のトースト XML を読む（データベースを書き換えたりロックしたりしない）。
- **ボタンの選別ルール**:
  - 右クリックメニュー用のボタン・インライン入力欄・OS 固有のシステムボタンは除外する。
  - URL スキームを開くボタン（`activationType="protocol"`）は **`http://` または `https://` で始まる URL だけ**にする。`file:///` や `ms-settings:`、`shell:` 等のスキームを通知のボタンから開かせると、細工された通知から危険なプロトコルハンドラを呼べてしまうため。
  - `foreground` / `background` の引数付きアクションボタンは、対象アプリに COM アクティベーター（`INotificationActivationCallback`）がある場合だけ表示する。
- **クリック時の起動経路**: OS 標準と同じ経路でイベントを届ける。CLSID はレジストリの `AppUserModelId\<ID>\CustomActivator` かスタートメニューのショートカット（`.lnk`）内の `ToastActivatorCLSID` から特定し、専用アクティベーターが無いアプリは `shell:AppsFolder\<ID>` で起動・前面化を頼む。配送完了後は OS の通知センターからもその通知を削除する。

## Linux の D-Bus 監視と一覧の整合

- freedesktop の仕様には他アプリの通知一覧 API が無いので、セッションバスの監視接続（`BecomeMonitor`）でやり取りを受け取り、バックエンド側で一覧を保持する。
  - 監視・取得の対象は `org.freedesktop.Notifications` の `Notify` と `NotificationClosed`、`org.gtk.Notifications`、`org.freedesktop.impl.portal.Notification`、および **通知サーバー自身からの応答**に限定する。監視を許可しないサンドボックスのバスでは通知を取得できない（黙って空になるのでよい）。
  - 起動前の通知は監視の仕組み上現れない。`Notify` は **サーバーが成功の ID を返して初めて一覧に加える**（サーバー未応答の `Notify` は ID が決まらないので一覧に入れない。例外として、応答を要求しない `org.gtk.Notifications` への送信は直ちに加える）。GLib 経由で `--print-reply` なしの `dbus-send` 等で送られた `Notify` は ID を知る術が無いので加えない。
  - **置き換え（`replaces_id`、GTK・ポータルでは同じアプリの同じ ID）**: 一覧での位置と一覧上の ID を保つ。既に読んだ通知が置き換わっても未読に戻さない。同じ ID の内容や押下処理が変わった場合は版（`Raw::revision`）を上げる。
  - **一覧から外す・残す条件**: `NotificationClosed` の理由が「表示時間切れ（expired/timeout）」のものは **一覧に残す**（VR 内の利用者がまだ読んでいない可能性があるため）。ただし残った通知のアクション（ボタン）は使えなくする（期限切れの後の操作を本物のサーバーへ送らない）。`transient` 指定の通知と、利用者やアプリが明示的に閉じた通知は一覧から除外する。一覧の上限は **100 件**とする。
  - 重複の除去: GNOME が内部の通知サーバーへ転送した `Notify` は転送ヒント `x-shell-sender` を持つので無視する（受信と転送の二重計上を防ぐ）。ポータルの通知は呼び出し先が通知サーバー自身である場合（KDE の場合）だけ取得し、別の実装が中継するものは転送先のサーバー側で取得する。
  - **本文の書式**: `Notify` の本文に含まれる `b`・`i`・`u`・`a`・`img`・`br` のタグと文字参照を取り除いてプレーンテキスト化する（GTK・ポータルの本文は書式付き `markup-body` 指定のときだけ同じ処理をする）。タグの `<a href>` をクリック可能なリンクとしてそのまま生かさない。
  - **内容の秘密性**: 監視して得た通知の内容（タイトル・本文など）をログに記録しない。パスワードリセットのコードや個人的なメッセージが OS 通知には含まれる。

## 押下の配信と削除（サーバーごとの能力と同一性）

- 送信元ではないプロセスは `ActionInvoked` を正規の送信者として送れない。したがって、**ボタンを出してよいのは下の表でアクション配送 API を持つサーバー・通知種別の場合だけ**とし、届けられない場合は **ボタンを表示せず**、本文を押したときは `org.freedesktop.Application.Activate` でアプリを開くフォールバックにする（アプリ ID が D-Bus のバス名の形式でない・`Activate` インターフェースを持たないアプリは開けず、通知は一覧に残る）。

| 通知の種類・サーバー | 本文・ボタンの押下 | 削除 |
|---|---|---|
| KDE Plasma | `org.kde.NotificationManager.InvokeAction` | `CloseNotification` |
| mako（画面に表示中のもの） | `fr.emersion.Mako.InvokeAction` | `CloseNotification` |
| dunst | アクションなし（本文フォールバック） | `CloseNotification` と履歴からの削除 |
| GNOME | アクションなし（本文フォールバック） | 自分の一覧からのみ（送信元以外の OS 通知削除は拒否される） |
| そのほか（swaync・Quickshell 等） | アクションなし（本文フォールバック） | `CloseNotification` |
| GTK の通知（`app.` のアクション） | `org.freedesktop.Application.ActivateAction` | `org.gtk.Notifications.RemoveNotification` |
| ポータルの通知（`app.` のアクション・KDE） | 同上 | 自分の一覧からのみ |

- アプリの前面化は activation token を監視側が取得できないので保証されない（仕様として許容する）。
- **サーバーの再起動対策**: 通知の ID はサーバーが再起動すると再利用される。操作や削除の依頼を出す相手が、現在応答しているサーバーかどうかを `GetServerInformation` 等の名前・所有者で確かめ、通知を記録したときのサーバーと異なる場合は **アクション実行も削除要求も行わない**（別の利用者の新しい通知を誤って消したり操作したりするのを防ぐ）。
- デバッグ・テスト用の `send` でアプリ自身が出した通知に付ける `x-<id>-urls` ヒント（本文・ボタン URL の指定）は、**このアプリ自身が送信した通知のときだけ**解釈する。外部アプリの通知に紛れ込んだ同名のヒントを信用すると、任意の URL を利用者の信頼する通知文脈から開けられてしまう。
- 通知センターの一覧が表示されているかどうかはアプリ側の `ui::notification::center_shown` で決まり、表示中はトースト側が通知を保留・段階移動させる。フォーカスモードやチュートリアルの案内中、ロックダウン中はトーストを出さず保留する（`notifications` サブシステムの一覧自体は維持される）。

## 検証の作法

- 単体テスト（`cargo test -p notifications`）では OS 共通の一覧更新に加え、Windows はトースト XML のボタン抽出・許可スキームの絞り込み・インプロセス COM サーバーへの引数配送、Linux は D-Bus 引数の解析と一覧の組み立てを検査する。新しいスキーム拒否・ヒント拒否・置き換え時の既読保持を足したら該当テストにケースを追加する。
- Linux の結合テスト（`src/linux/tests.rs`）は **テスト専用に起動した `dbus-daemon` 上に模擬通知サーバーと模擬アプリを立てて**実行し、利用者のセッションバスには接続しない（実行には `PATH` に `dbus-daemon` が必要）。
- Windows の実機検証テスト（`cargo test -p notifications -- --ignored --nocapture`）は PowerShell 経由で実際のトーストを出すため CI の通常ジョブには入れない。`cargo run -p notifications --example watch` は実際の通知に押下と削除を届けるので、動作確認の対象と影響を理解して使う。
