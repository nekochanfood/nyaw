# `net` と `update` の詳細リファレンス

`packages/libpanther/subsystems/net` と `packages/libpanther/subsystems/update` を触るときに読む。両クレートとも OS API・ファイル・プロセス・`ureq` を使ってよい層 1 だが、だからこそ通信先・保存先・入力サイズの検査はこのクレート内で完結させる。

## 目次

- `net`: 接続先 IP の許可ルール
- `net`: HTTP・WebSocket・OSC・OSCQuery の上限
- `update`: `Package`・`UpdateInfo`・URL の検証
- `update`: リリース一覧の取得・ページ送り
- `update`: ダウンロード検証と適用・再起動

## `net`: 接続先 IP の許可ルール（`src/address.rs`）

ホスト名がインターネットの名前なのに解決先がこの PC や LAN を指すケース（DNS リバインディング）を `net` 自身で防ぐ。実装の形は `allowed_with(host, ip, mine)` と、確認したアドレスだけを `ureq` に渡す `Guard` である。

1. **正規化**: ホストを `to_ascii_lowercase()` にし、末尾のルートドットを 1 つ取る（`localhost.` -> `localhost`、`.local.` も正規化後に `.local` 判定される）。`[::1]` のような角括弧は外してから `IpAddr` のリテラル判定を行う。
2. **明示指定は許可**: `host == "localhost"` または IP リテラルにパースできる場合は、その先（loopback・private・自分の PC の IP でも）つなぐ。書いた人が宛先を直接選んでいるため。
3. **スコープ判定**:
   - IPv4: `is_loopback()` または先頭オクテット `0`（`0.0.0.0/8` は Linux でこの PC に届く）-> `Loopback`。`is_private()`・`is_link_local()`・`is_multicast()`・`is_broadcast()`・`100.64.0.0/10`（CGNAT・Tailscale 等）-> `Private`。それ以外（`198.18.0.0/15` を含む）-> `Public`。
   - IPv6: `is_loopback()` または `is_unspecified()` -> `Loopback`。埋め込み IPv4（`to_ipv4_mapped()` または `64:ff9b::/96`・`64:ff9b:1::/96` のセグメント `[0x64, 0xff9b, 0|1, 0, 0, 0, hi, lo]`）があればその IPv4 のスコープに従う。埋め込みがない `64:ff9b:1::/48` は組織内 NAT64 なので `Private`（`opaque_nat64`）。`is_unique_local()`・`is_unicast_link_local()`・`is_multicast()` -> `Private`。残り -> `Public`。
4. **スコープとホスト名の組み合わせ**:
   - ホスト名が LAN 用か: ドット（`.`）を含まない、または `.local`・`.lan`・`.internal`・`.home.arpa` で終わる。
   - `Loopback` スコープ: ホスト名からは **常に拒否**（`localhost` か IP リテラルで書いてもらう）。
   - `Private` スコープ: LAN 用のホスト名 **かつ** `opaque_nat64` でない **かつ** `!mine(ip)`（この PC のアドレスでない）ときだけ許可。名前からはこの PC 自身にはつながない。
   - `Public` スコープ: `!mine(ip)` なら許可（自分の PC のグローバル・LAN アドレスを名指しの別ホスト名で迂回させない）。
   - `this_pc`（`mine`）はインターフェースのアドレス一覧（`if_addrs`）と比較する際に IPv6 埋め込み IPv4 を正規化して比べ、**一覧を取得できなかったときは `true`（この PC とみなして拒否）を返す**。
5. **確認後の接続**: `Guard` は確認を通った `SocketAddr` のみを `ureq` の resolver に返し、`ureq` がそのアドレスへ直接接続する。確認後に再解決させると、確認と接続の間に DNS 応答を書き換えられる。

## `net`: HTTP・WebSocket・OSC・OSCQuery の上限

- **HTTP**: 送信・受信本文 `MAX_BODY` = 1 MiB（`1 << 20`）、1 回の通信 `TIMEOUT` = 15 秒。リダイレクトはたどらず 3xx も呼び出し側へ返す。`http` は同期で呼んだスレッドを止めるのでメインスレッドから呼ばない。
- **WebSocket**（ws / wss、wss は rustls と同梱ルート証明書）:
  - 接続ごとにスレッドを作り、接続・読み書きをそのスレッドで行う。接続完了（名前解決からハンドシェイクまで）の全体期限は 10 秒で、見張りスレッドが期限または中止要求で打ち切る。
  - 名前解決はスレッドを止められないため、プロセス全体で同時に実行する名前解決を 8 つまでに数える。
  - イベント（接続完了・受信・クローズ）の受け口キューは 8 件まで。いっぱいなら取りに来るまで読み取りを止め、キューの後ろに別のイベントを積み直さない。どの終わり方でも **最後に必ずクローズ通知を 1 件入れる**。
  - 相手がクローズコード 1000 以外で閉じたら異常終了としてコードと理由をクローズ通知に渡す（例: obs-websocket の認証失敗 4009）。
  - 送信待ちキューは 16 件までで溢れたら接続を閉じる。メッセージとフレームのサイズはどちらも `MAX_BODY` まで。`WebSocket` を drop すると送信待ちを捨てて閉じる。
- **OSC**（`osc`）: 1 メッセージ `osc::MAX_PACKET` = 8 KiB まで。`encode` は `i`・`f`・`s`・`T`・`F` を作り、`decode` はバンドルや `h`・`d` も読む（時刻の遅延指定は見ない）。UDP で送る。
- **OSCQuery**（`oscquery`）:
  - プロセスで 1 つの mDNS を使って `_osc._udp` を継続的に探索し、`serve` で OSC 用 UDP とツリー返却用 HTTP を **`0.0.0.0` の空きポート**に開いて LAN に mDNS で知らせる。
  - HTTP は 1 接続ずつ処理し、接続の開始から全体で 2 秒以内に答えて接続を閉じ、読み取り中も停止要求を見る。`/?HOST_INFO` の `OSC_IP` は要求が届いた IP アドレスを返す。
  - 受け取った OSC メッセージは 8 KiB まで、登録済みアドレスのものだけを受け口に入れる（256 件まで、あふれたら新しいものを捨てる）。`Server` を drop すると mDNS の登録を取り下げて停止する。
  - mDNS が使えない・知らせられない環境でもサーバーは開いたままにする（ポート番号を直接指定すれば届く）。mDNS に出すホスト名は `os::app().id` から作る。`loopback_only` は試験専用で、その後に開くサーバーを `127.0.0.1` のみの待ち受けにして mDNS 通知も止める。

## `update`: `Package`・`UpdateInfo`・URL の検証

- **`Package` の suffix と `matches`**（`src/package.rs`）:
  - `WindowsSetup` -> `-setup.exe`、`AppImage` -> `-x86_64.AppImage`、`Tar` -> `-x86_64.tar.gz`、`Deb` -> `-amd64.deb`、`Rpm` -> `-x86_64.rpm`、`Pacman` -> `-x86_64.pkg.tar.zst`。
  - `matches` は `name` が `os::app().id` + `"-"` で始まり suffix で終わり、その間のバージョン部分が **空でなく、`/` と `\` をどちらも含まない**こと。`of` は `ALL` の中で合致するものを返す。Linux 用の `update-info` のパターンに Windows の `-setup.exe` が指定されても `UpdateInfo::parse` は `None` を返す。
- **`UpdateInfo::parse` の厳密さ**: `text.trim()` を `|` で分割して **ちょうど 5 要素**（`gh-releases`、owner、repo、3 番目が `"latest"` か `"latest-all"`、pattern）であること。owner・repo は ASCII 英数字・`-`・`_`・`.` のみで、空・`"."`・`".."` を拒否する。`repository` は `"{owner}/{repo}"`。4 番目の値を保持してアプリのチャンネル判定に使わない。
- **環境変数での取得元差し替え（`loopback`）**: `url.strip_prefix("http://127.0.0.1:")` の後ろを最初の `/` で分割し、ポート部分が **空でなくすべて ASCII 数字**なら `Some(url)` を返す。それ以外（`https`、別ホスト、`127.0.0.1` 以外の IPv6・IPv4、ポートが空・英数字混じり等）は `None`。この関数の条件を緩めない。

## `update`: リリース一覧の取得・ページ送り

- `notes_build(notes)` はリリースノート中の `<!-- {app_id}-build:` のうち **最後の出現（`rsplit_once`）** の後ろを `-->` まで取り、`trim()` して `u32` にパースする（ノート本文に過去のビルド番号の引用があっても末尾の公式注釈を優先する）。末尾注釈が無い・閉じタグが無い・数字以外なら `None`。
- `parse_releases(json, package)` は `serde` で読み、`!draft` のリリースだけを残しつつ、次の 3 つをすべて満たすものだけを `Release` にする:
  - `body` から `notes_build` でビルド番号が取れること
  - `assets` の中に `package.matches(&asset.name)` を満たすアセットがあること
  - そのアセットの `digest` が `"sha256:"` プレフィックス付きであること（文字列は `sha256:` を外した 16 進文字列）
  `prerelease` は `Release.prerelease` に保持され、更新チャンネルによる絞り込みは上位の `crates/updater` が行う（`parse_releases` で prerelease を一律に捨てない）。`tag_name` の先頭 `v` は外して `version` に入れる。
- ページ取得の挙動:
  - 1 ページの上限は 4 MiB。上限超過のページは `per_page` を `100` から `25` -> `5` -> `1` と段階的に下げ、開始位置（取得済み件数のオフセット）を保って取り直す。縮めた `per_page` は後続のページでも使い続ける（元の 100 に戻すと同じ上限超過を繰り返す）。`per_page = 1` でも超過するなら失敗する。
  - 次ページの有無は `Link` ヘッダの `rel="next"` だけで判断し、同じ取得元の URL だけをたどる。再試行を含む累計リクエスト数 100 回・一覧取得全体の期限 30 秒を超えたらエラーとし、**途中まで集めた部分のリストは返さない**。
  - 複数ページを読んだ場合は最後にもう一度先頭ページを取得し、取得開始時の先頭と一致するか（および同じリリースが複数ページに重複して出ていないか）を確かめる。一致しなければ取得中に一覧が更新されたとみなして返さない（未認証クォータを使い切った場合は検証せず返す既存の分岐がある）。
  - 残量ゼロ（`x-ratelimit-remaining: 0` のリセット時刻）や制限応答の `Retry-After`（秒）を受けたら、その時刻までは同じプロセスから API を再取得しない。

## `update`: ダウンロード検証と適用・再起動

- **サイズ・ハッシュ・保存先**: インストーラーのダウンロード上限は 512 MiB・タイムアウト 30 分。`download` は自己更新可能な形式（`self_updating()`）で、ファイル名が配布形式に合うものだけを受け付ける。保存先 `download_dir()` は Windows では一時ディレクトリの下の専用フォルダー、Linux では `os::data_dir()` の下の `update`（共有の `/tmp` に直接置くと別利用者との競合・先着悪用の温床になるため）。ダウンロード後に宣言サイズと実サイズ、および SHA-256（16 進・大文字小文字無視）を照合し、不一致ならファイルを削除してエラーを返す。途中で中断・失敗した部分ファイルも残さない。既存のダウンロード済みファイルを再利用する前にも必ず再検証する。
- **Windows の適用と side-by-side**:
  - 画面からの適用では `/STAGE=1` で `<実行ファイル名（拡張子なし）>-versions/<ビルド番号>` に展開してから `current` を切り替え、最初にインストールされた固定名の実行ファイルを常に起動先にする。固定実行ファイルはログや設定を開く前に `update::redirect(build)` で新版へ引き継ぐ。
  - コマンドラインのサイレントインストール引数は `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /WAITPID=<pid> /RELAUNCH=1 /ARGS=<再起動時の引数> /LOG=<.../installer.log>` の規則に従う。インストーラーはアプリ終了を待って置換・再起動するので、呼び出し側は起動を頼んだらアプリを終了する。
  - 再起動時の引数は `/ARGS=` 内で空白区切りになるため、空白や引用符を含む引数は `installer_args` で事前に拒否する。
  - 失敗時の分類: `InstallError::Download` なら再ダウンロードから、`InstallError::Apply` なら適用の再試行から行う。`record_attempt(dir, build)` をインストーラー起動の直前に書き、正常起動できたら `remove_attempt` で消す。
- **Linux AppImage の適用と再起動**: 実行中の AppImage 本体を直接開いて上書きせず、同じディレクトリに一時ファイルとして複製してパーミッションを整えてからリネームで元の名前に置き換える（マウントや実行中 inode を壊さず、パスが変わらないので SteamVR の自動起動登録もそのまま使える）。完了するまで戻らないので別スレッドから呼ぶ。再起動は別のプロセスグループに切り離したシェルがアプリの PID の終了を待ってから元の引数で行い、更新直後の失敗を追えるようにする。Linux の自動起動に登録するパスは常に `os::launch_path()` 経由にする。
