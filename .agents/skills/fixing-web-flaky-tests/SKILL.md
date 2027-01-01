---
name: fixing-web-flaky-tests
description: nyaw のウェブサイト（apps/web）の Playwright E2E テストや Vitest の時間・タイミング依存テストがフレーキー（flaky、不安定、再試行すると通る、CI では落ちるがローカルでは通る、時々タイムアウトする）になる原因の調査・再現・修正を行うときに必ず使う。「E2E がフレーキー」「flaky test を直して」「再試行で通ったけど failOnFlakyTests で落ちる」「CI の e2e が時々落ちる」「waitForTimeout が多い」「アニメーションのテストが不安定」「NS_BINDING_ABORTED で page.goto が落ちる」「フォントの読み込みでクリックが外れる」「trace.zip から原因を調べて」などの依頼や、`apps/web/e2e/`・`playwright.config.ts`・`e2e/helpers.ts` のテスト修正・レビューで使う。
---

# fixing-web-flaky-tests

`apps/web` の E2E フレークを、テストを弱めて黙らせるのではなく、原因の分類・決定論的な待機・再現と陰性対照による検証で直す。パスは `apps/web/` またはリポジトリルート基準。

## 最初に読む正本

- `apps/web/AGENTS.md`（「構成」「ページと言語」「見た目」「アプリの撮影」「コマンド」「公開」）
- `apps/web/playwright.config.ts`・`apps/web/vitest.config.ts`・`apps/web/e2e/helpers.ts`
- 対象の `e2e/*.spec.ts` と、テスト対象のアプリ側コード（`src/`）。アプリのモーションやフォントの制約は `nyaw-web-conventions` スキルも参照する。

## 1. まず事実を集めて分類する（テストを変える前にやる）

再試行ボタンだけで流さず、落ち方の形で切り分ける。根拠がそろうまでは「推測で直して push」せず、再現条件を特定する。

| 観察される症状 | まず疑う原因 | 次の一手 |
|---|---|---|
| 再試行で通り、CI の `failOnFlakyTests` だけでジョブが赤になる | テストのタイミング依存（途中状態の取りこぼし、決め打ち sleep、実時間のコマ落ち） | 失敗したプロジェクト（`webkit`・`mobile-chromium`・`firefox` 等）とテスト名をそろえて CI の実行履歴を集計する |
| 同じ PR の実行内で 2〜3 回連続で落ちる／ローカルでも繰り返すと高確率で落ちる | テストだけの問題とは限らない。本体コードの不具合か環境条件の変化 | trace のスナップショット・スクリーンショット・エラー内容と `main` の実行結果を比較する |
| 1 回だけ落ちて再試行で通り、同じ箇所を他の PR でも頻繁に踏んでいる | 共通のフレーク源（フォント交換、ハイドレーション・ページ遷移の競合、閉じるアニメーション） | 共通ヘルパーと過去の修正パターン（後述）を当てはめて手元で負荷再現する |
| 毎回ほぼ同じ理由で落ちる（assertion の期待値と実値が常に同じ方向で違う） | 本体コードのリグレッション、またはテストの期待値が仕様変更に追随していない | `git log` で当該機能とテストの変更履歴を当たって仕様どちらが正しいか決める。本体が悪ければテストを緩めず本体を直す |
| 特定の手元マシンでのみ全回失敗し、CI では再現しない（DPI 2x やローカル GPU 固有の見た目など） | 環境固有の描画条件の違い | CI の環境（標準 DPI・CI の GPU/描画モード）で判定し、手元固有の環境差を無理にテストへ書き込まない |

CI の傾向を調べるときは、`gh run list --workflow=web.yml --limit ...` と `gh api repos/<owner>/<repo>/actions/runs/<id>/attempts/<n>/jobs`（または失敗した run の artifacts）で、直近の実行を「初回失敗・再試行で成功（flaky）」と「全リトライ失敗（一貫失敗）」に分けて、テストファイル×プロジェクト別の頻度を数える。**頻度の多いものから片付ける**（過去の調査では、直近 300 回程度の実行を集計して上位 4 件のフレーク源を特定してまとめて直す方法が有効だった）。現在の PR の変更がその画面に触れていないことも `git diff` で確認する。

失敗時の証拠を先に読む: `playwright.config.ts` は `trace: "retain-on-failure"`・`screenshot: "only-on-failure"` を設定しており、`web.yml` の `e2e` ジョブは `if: failure()` で `playwright-report/` と `test-results/` を artifact として保存する（シャード `shard=1/2/3` ごと）。artifact をダウンロードして trace（操作タイムライン、DOM スナップショット、ネットワーク、スクリーンショット）で「押した位置と別の要素が反応したのか」「要素がまだ存在しなかったのか」「すでに消えた後だったのか」を確認する。`page.on("pageerror")` や `console.error` の記録（`watchErrors`）があるかも見る。

## 2. 絶対に守ること（フレークを「消す」のではない）

- **CI の検知網を緩めない**: `playwright.config.ts` の `retries: process.env.CI ? 2 : 0` と `failOnFlakyTests: !!process.env.CI` は、再試行で成功しても CI では失敗させてフレークを可視化するための設定である。`failOnFlakyTests: false` にする、`retries` を減らす・0 にする、`timeout` / `expect.timeout` を大幅に伸ばしてごまかす、を対策にしない（タイムアウト自体が不安定な場合も、まず待機方法を直す）。
- **テストを消して隠さない**: 原因未調査の `test.skip(...)`・`test.fixme(...)`・`test.only(...)`・条件なしのスキップ、テストのコメントアウト削除、アサーションを `expect(true)` や緩い regex だけに置き換えることはしない（※既存コードに残っている環境制約の `test.skip(browserName === "firefox", "...")` のような理由付き限定スキップは別物だが、新たな回避目的のスキップを真似しない）。
- **`watchErrors(page)` の最終検査（`assertNoErrors()`）を消さない**。ページの例外やコンソールエラーを拾えなくなると本体バグを見逃す。
- **陰性対照を取る**: 修正後のテストが「何を入れても通る空のテスト」になっていないか確かめる。アプリ側の対象挙動を一時的に壊す（例: モーション時間 `duration()` を 0 にする、対象プロパティを変更しない、検証対象の属性を変える）と **テストが必ず落ちる**ことを確認し、確認後はその一時的な変更を必ず元に戻す（コミットに混入させない）。過去には一時的に条件を緩めたテストをそのまま commit しかけた例や、テストが状況を作れていないのに通っていた例がある。
- **「CI で 1 回緑になった」だけを修正の証明にしない**。フレークの再発率が高いものから低いものまであり、まれなフレークは 1 回の成功では区別できない。手元の負荷再現での比較（例: 修正前に N 回中 k 回失敗 → 修正後に同条件で N 回 0 失敗）と陰性対照を根拠にする。
- **ワークツリーと PR の分離**: 別機能の PR の途中で無関係な E2E フレークに当たったときは、その PR の検証やマージを無理にフレーク直しと混ぜない（再実行で一度通す判断と、フレーク本体の修正は別ブランチ・別 PR で行う判断を分ける）。コミット・push・PR の作法は `shipping-nyaw-change` スキルに従う。

## 3. 再現させる手順（手元で失敗を見る）

1. **環境をそろえる**: `apps/web/playwright.config.ts` の `webServer` は開発サーバーではなく **本番ビルド＋`vite preview`**（`http://127.0.0.1:4174`・`--strictPort`）を使う（開発サーバーはページごとにモジュール変換して遅い）。ローカルで対象ケースだけ流すときも `apps/web/` で `pnpm e2e`（`playwright test`）を使い、初回はブラウザを取得する。対象ブラウザ（CI で落ちたのと同じ `webkit`・`firefox`・`chromium`・モバイル系）を指定する。
2. **負荷と繰り返しで再現する**: 1 回の実行は重くないと落ちない。Playwright の `--repeat-each=<回数>`（例: 10〜20 回）と `--workers=<高めの並列数>`（例: 8〜12）を組み合わせて負荷をかける。CPU や描画が混み合う状態を作ることで、0.2 秒しか続かない途中状態や「動き始める前の静止」を再現しやすい。
   ```bash
   cd apps/web
   pnpm e2e -- e2e/<対象>.spec.ts --project=<落ちたプロジェクト> --repeat-each=15 --workers=10
   ```
   修正前に同じ条件で何回中何回落ちるか（再現率）を記録してから直し、修正後に同条件またはさらに厳しい条件で 0 回になるかを比較する。直した後に別のブラウザで初めて落ちることもあるので（例: 途中状態の読み方を直したら Firefox で別の待ち条件が必要になった例）、関連するブラウザ 3 種とモバイル系で確認する。
3. **応答やコード配信を意図的に遅らせて競合を再現する**: `page.route(...)` でモジュールの JS 応答や外部スクリプトを遅延・中断させると、タイミング競合（ページ遷移中の `goto`、フォント未適用クリック）を確実に作れることがある。過去にはコードの応答を遅らせることで Firefox の `NS_BINDING_ABORTED` を確実に再現できた。

## 4. 頻出の原因パターンと修正パターン（このリポジトリで実際に効いたもの）

### A. 固定時間の `waitForTimeout` や `new Promise(setTimeout)` に頼っている

- 100ms・200ms・400ms の決め打ち待ちは、混んだ CI では「まだ閉じ始めていない」「まだ開き終わっていない」ことがある。
- 直し方: 決まった時間を待つのではなく **状態条件を満たすまで待つ**。`expect(locator).toHaveCSS(...)`・`toHaveAttribute(...)`・`toHaveCount(0)`・`toBeHidden()` などの Web-first assertion か `expect.poll(...)`、あるいは `page.evaluate` 内の `while (条件未達) { if (期限超過や要素の切断) throw new Error(...); await new Promise(requestAnimationFrame); }` のように **必ず期限（deadline）を持った条件ループ**で待ってから測定する。

### B. アニメーション・モーションのテスト（実時間のフレーム落ち／`fixFrameTime` が効かない）

- 実時間で動かすと、負荷でコマが飛んで途中の値が一度も書かれなかったり、閉じるアニメーションが描かれる前に cleanup タイマーが要素を外したりする。
- **`fixFrameTime(page, 16)`（`stepFrames`）をページを開いた後に呼んでも、`anime.js` の時間には間に合わない**。`anime.js` はモジュール読み込み時点の `Date.now` を使い続けるためである（`stepFrames` 自体は `rAF`・`performance.now`・`Date.now` を固定刻みに書き換えるので、`page.addInitScript(stepFrames, 16)` で **ページを開く前**に注入すれば効く）。
- 時計を確実に止めて進める `helpers.ts` の **`gotoStopped(page, path)`** を使う:
  - `page.clock.install()` は **必ず `page.goto` の前**に実行される（`gotoStopped` はその順序になっている）。
  - `html[data-header-ready]` を待ってから `page.clock.pauseAt((await page.evaluate(() => Date.now())) + 5000)` で止める（pause 指定時刻は、停止処理までに実時間で経過する分より **未来** にする必要がある）。
  - 操作の後は `page.clock.runFor(ms)` で進めた分だけ `requestAnimationFrame` とタイマーが順に動くので、`const MENU_MS = 2000;` のようなアニメーション完了時間を定数で置き、`await page.clock.runFor(MENU_MS)` してから `expect(...)` で確かめる。
- **`gotoStill` は `reducedMotion: "reduce"` を設定する**。動きそのものを検査するテストに `gotoStill` や `emulateMedia({ reducedMotion: "reduce" })` を使うとアニメーションが走らず状況が再現しない（動きを減らす設定を検査するテスト専用と考える）。動きがあることを検査するテストでは `reducedMotion: "no-preference"` と `gotoStopped`／事前 `addInitScript(stepFrames, ...)` を使う。

### C. 短時間だけ現れる途中状態・行き過ぎの途中値を 1 回だけ測っている

- 例: 0.2 秒だけ続く雲の不透明度の段階差（`first > second > third`）、メニューが閉じる途中の中間 opacity、ボタンが行き過ぎて定位置を一瞬通過するコマ。混んだ CI ではその間に 1 コマも描かれない、またはクリック後に測り始めるまでに過ぎ去る。
- **行き過ぎのある最終位置のチェック**: 一度だけ `expect(await el.getBoundingClientRect()...)` で読まず、`expect.poll(() => ...).toBeLessThanOrEqual(0)` 等で「最終的に条件を満たす位置に収まるまで」待つ。
- **一瞬しか現れない途中状態の証明**: 後から読むのではなく、**ページを開く前の `page.addInitScript`（または操作の前の `evaluate`）で** `requestAnimationFrame` のループや監視を回しておき、条件を満たした瞬間に `window` 上のフラグや配列に記録する（例: `Object.assign(window, { cloudsStaggered: true })` や配列への push）。本編は後から `await page.waitForFunction(() => "cloudsStaggered" in window)` 等でその記録フラグを待ち、あわせて最終状態（最終的な CSS・要素数・位置）を通常の assertion で確かめる。
  - 記録用の `rAF` ループは、記録完了後や要素が `!el.isConnected`（切り離し後）になったら再スケジュールを止めるようにして、テスト後のページで無限ループが残らないようにする。
- **時計を止めた状態での 1 ステップずつサンプリングも等価に有効**: `gotoStopped` や `page.clock.install` で時計を止めたページでは、`for` ループで `await page.clock.runFor(16)` を繰り返しながら都度 `page.evaluate` で値を読み、テスト側の `samples` 配列に `push` してから `expect(samples.filter(...)).not.toHaveLength(0)` のように検証できる。この方式なら負荷で観測が間に合わない心配がなく、`addInitScript` の注入や `window` への記録フラグが不要になる。

### D. 「動きが止まった」と誤認してしまう（フェーズ待ちの順序）

- パネルが開き始める前は `height` が 0 で、その間は内側の線の高さも変わらない。負荷でこの開始待ちが長引くと、値の 2 回比較だけでは「動きが止まった」と誤判定する。
- 直し方: **先に「開ききる」条件（`Math.abs(rect.height - scrollHeight) < 1` 等）を `expect.poll` で待ち、その後に「値が安定するまで」の poll を行う**、という 2 段階の待機にする。寸法やスタイルの途中値は、動きの完了を示す属性（`style=""` への復帰や `data-extend` 等の完了フラグ）と組み合わせて確かめる。

### E. ページ遷移・ハイドレーション・スケジューラの競合（`NS_BINDING_ABORTED`・状態を作れない）

- **`page.goto` の待機に `load` を使わない**: 動画を含むページでは Windows の WebKit が `load` イベントを発火せずタイムアウトする。`page.goto(path, { waitUntil: "domcontentloaded" })` にし、その後 `html[data-hydrated]` / `html[data-header-ready]` / `#loading-screen` が消えること（`toBeHidden`）/ `[data-page]` の opacity など、目的に応じた準備完了の印を待つ。
- **リンククリック後の次の `page.goto` で Firefox が `NS_BINDING_ABORTED` になる**: サイト内リンクでは URL とナビゲーションの点（`data-status`）は移動先のコードを読み込む前に変わる。URL が変わっただけで次の `page.goto` を呼ぶと、読み込み途中のモジュール取得が Firefox で中断され、TanStack Router が配布更新（ビルド差し替え）と誤認して元のページを再読み込みし、それが次の `goto` を打ち消す。`helpers.ts` の **`waitForShown(page, path)`**（表示中のページを示す `[data-page]` の `data-page` 属性がパスと一致するまで待つ）を挟んで、**コードの読み込みと描画が終わってから**次の遷移を行う。
- **ハイドレーションを遅らせるテストで状況が作れなくなる**: `MutationObserver` で `data-hydrated` を検知して予約を止める方式だと、通知は属性を付けたタスクの終わりに届くため、React が同じタスクの終わりに続きの予約（`MessagePort.postMessage`）を出した分が止まらず、ページまでハイドレーションされてしまう。`page.addInitScript` で `MessagePort.prototype.postMessage` を先に差し替え、**予約（postMessage）を実行する時点で `document.documentElement` の `"hydrated" in dataset` を確認して保持する**（値が `""` でも属性が存在すれば有効なので `dataset.hydrated` の真偽値ではなくキーの存在で見る）。保持した処理は `window` に公開した `releaseScheduler()` のような関数で `released = true` にした後にまとめて流し、テスト後のページを凍ったままにしない。

### F. Web フォント（Adobe Fonts）の読み込みとレイアウト変化

- フォントが当たると文字幅や行高が変わり、**押してから離す間に要素がずれてクリックが別要素に当たる**（メニューが開いた直後に閉じる、カルーセルの選択が外れる）。また、本文の高さが変わって一度だけ測ったスクロール位置や `boundingBox()` が無効になる。
- 通常の操作テストでは `gotoStill` または `waitForFonts(page)` でフォントの確定を待つ（`html` に `wf-active` か `wf-inactive` が付くまで。スクリプトが無ければ即座に通る）。外部のフォントキット（`use.typekit.net`）が応答しない・不要なテストでは `page.route("https://use.typekit.net/*.js", (route) => route.abort())` で遮断してネットワーク待ちをなくす（※`e2e/fonts.spec.ts` はキット自体の読み込みを確かめるテストなので遮断しない）。`VITE_ADOBE_FONTS_KIT_ID` が CI の E2E ジョブに設定されている点も把握する。
- **1 回のタイムアウトをワーカー内に覚える**: キットが応答しない場合に 10 秒のフォント待ちをやめただけだと、ページを 5 回開くテストでは 5×10 秒＝50 秒となりテストの `timeout`（30 秒）を超える。`helpers.ts` の `waitForFonts` はモジュール変数 `fontsUnanswered` に失敗を覚えて後続のページオープンでは待たないし、`src/fonts.ts` はスクリプトの `onerror` で `html` に `wf-inactive` を付けて即座に分かるようにしている。この仕組みを壊したり、テスト内でさらに無制限に待ち直したりしない。
- **位置関係を比べる 2 つの矩形は同じ時点で測る**: `text = await p.boundingBox()` の後に `button = await btn.boundingBox()` と別々に呼ぶと、その間にフォントや画像で上の高さが変わり、整合しない座標同士を比べる。まず両方に `toBeVisible()` を掛け、測定は **1 回の `locator.evaluate((el) => ...)` の中で両方の `getBoundingClientRect()` を読んでまとめて返す**（純粋な `getBoundingClientRect` の読み出しを 1 つの JS 実行にまとめる）。
- **スクロールの目標位置は測り直しながら待つ**: スクロールして一番下の見出しまで点灯するかを確かめるテストで、一度だけ測って送った後にフォントが届くと末端が画面外に戻る。`expect.poll(async () => ({ ...スクロールしつつ残り距離や現在見出しを返す })).toEqual(...)` のように、**poll のたびに再計測・スクロールして状態を確認する**形にする。

## 5. 設定・テスト配置の確認点

- Playwright の設定（`playwright.config.ts`）: `testDir: "./e2e"`、`timeout: 30_000`、`expect.timeout: 10_000`、`fullyParallel: true`、ブラウザプロジェクトは `chromium`・`firefox`・`webkit`・`mobile-chromium`・`mobile-webkit` の 5 つ。専用ポート `4174`（開発用の 4173 や `vite preview` 既定と衝突させないためのもの）を変えない。ローカルでの `reuseExistingServer: !process.env.CI` は残しつつ、自分で別ポートを占領してテストを不安定にしない。
- Vitest（`vitest.config.ts`）の対象は **`scripts/**/*.test.mjs` と `src/**/*.test.{ts,tsx}`** である。`e2e/*.test.ts` に書いた unit テストは Vitest の実行対象にならないので、E2E とは別の純粋な時間計算・判定ロジックの単体テストは `src/` 配下に置く（`src/**/*.test.ts`）。ブラウザ不要の純粋関数（フレームの刻み計算、待機判定の状態機械など）は分離して単体テストで固めると速く確実に検証できる。
- コメントや判断のメモ: フレークの原因（なぜ 1 回だけ測ると駄目だったか、なぜ負荷でコマが飛ぶか）をテストの該当箇所に 1〜3 行の日本語コメントで残す（コメントの用語・長さは `code-comment-conventions` に従い、コメントから `AGENTS.md` への参照は書かない）。詳細な調査結果は依頼されたメモファイルや PR 本文に書く。

## 6. 完了前チェックリスト

1. テストの変更だけで済む問題か、本体のコードバグかを切り分けて説明できている（本体バグならテストを緩めずコードを直して回帰テストを追加している）。
2. `waitForTimeout` の新規追加がなく、待機は `gotoStopped` + `page.clock.runFor` / 事前注入の `stepFrames` / Web-first assertion / `expect.poll` / 期限付き条件ループのいずれかになっている。
3. `failOnFlakyTests`・`retries`・`trace`・`screenshot`・`watchErrors` の最終チェック・既存のアサーションの意図が維持されている。
4. 同条件の反復・負荷テスト（`--repeat-each`・`--workers`）と複数ブラウザでの確認を行い、陰性対照（意図的な不具合でテストが落ちること）も確認して一時変更を戻した。実行できなかったブラウザや環境がある場合は「直った証明」ではなく未検証として明記する。
