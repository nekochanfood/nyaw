---
name: nyaw-web-conventions
description: nyaw のウェブサイト（apps/web、TanStack Start・React・Tailwind CSS・Base UI・anime.js・Fumadocs・Cloudflare Workers）のページ・ルート・コンポーネント・リンク・言語リダイレクト・SEO・スタイル・モーション・画像や動画・リリース取得・studio 撮影を追加・変更・レビューするときに必ず使う。「Web のページを追加」「リンクを貼って」「ExternalLink」「localeRedirect」「hreflang」「canonical」「web.json の文言」「英語固定の見出し」「 Tailwind の色」「typography.css」「prefers-reduced-motion / reducedMotion」「WebP / WebM」「releases.ts」「cargo studio」「apps/web のテスト」などの依頼や、`apps/web/src/`・`apps/web/studio/`・`locales/*/web.json` を編集するときに使う。
---

# nyaw-web-conventions

`apps/web` の実装規約をまとめる。パスは特に明記しない限り `apps/web/` 内を基準とする。公開ドキュメントの MDX・`meta.json` の執筆ルールは `writing-docs-mdx` スキルと `docs/GUIDELINES.md`、翻訳文の用語・文体は `localization-and-terms` スキルと `locales/GUIDELINES.md` を併せて読む。

## 最初に読む正本

- `apps/web/AGENTS.md`（構成、外枠とメニュー、ページと言語、背景の丸、About、ダウンロード、ドキュメント、見た目、画像と動画の形式、アプリの撮影、公開、デザイントークン）
- ページの実例: `src/routes/$locale/donate.tsx`、`src/routes/$locale/about.tsx`、`src/routes/$locale/download.tsx`
- 共通部品・ヘルパー: `src/ui/ExternalLink.tsx`、`src/ui/Button.tsx`、`src/ui/variants.ts`、`src/seo.ts`、`src/server/localeRedirect.ts`、`src/i18n/config.ts`、`src/i18n/index.ts`、`src/download/releases.ts`

## 1. ルート・head（SEO）・言語リダイレクト

- ページは言語ごとのパス `src/routes/$locale/<名前>.tsx`（入れ子は `src/routes/$locale/.../`）に置き、`createFileRoute("/$locale/<パス>")` で作る。`src/routeTree.gen.ts` は TanStack Router が生成するので手で編集せず、コミットする。
- ページの `head` は `src/seo.ts` の `seo({ origin, locale, path, title, description })` を使い、`title` には `pageTitle(translate(locale, "meta", "<キー>"))`（`（ページ名） / nyaw` 形式）を渡す。`path` は言語を除いたパス（例: `"/start"`）。canonical・各言語の `hreflang`・`x-default`・OGP タイトル等は `seo` が出すので、ページ側で `<link rel="canonical">` や hreflang を手書きしない（OGP 画像はまだないので勝手に `og:image` を足さない）。`robots.txt`・`sitemap.xml` は `src/server/seoFiles.ts` が返す。
- 対応言語の一覧の正本はルートの `locales/languages.json` で、`src/i18n/config.ts` が `code`・`aliases`・`source` を読む。**コードに `["en", "ja", ...]` のような言語配列や、特定言語だけの条件分岐（`locale === "ja"` 等）をページや `config.ts` に書かない**。言語の追加でページ側の分岐を増やさず、必要な言語差は `web.json` と `src/typography.css` に置く。
- `src/server/localeRedirect.ts` の規則:
  - 言語プレフィックスのないパス（`/`、`/download` など）は cookie（`locale`）を優先、なければ `Accept-Language`（`negotiateLocale`：`code`・`aliases` の最長プレフィックス一致）で選んだ言語へ **308** で転送する。
  - 国コードの別名パス（`/jp/...` -> `/ja/...`）は対応言語へ直接転送する。`ALIASES` や `MOVED` のキー判定には `Object.hasOwn` を使い、`/constructor` や `/toString` のようなプロトタイプ上の名前で誤反応しないようにする。
  - `MOVED`（例: `/support` -> `/donate`）に登録した古いパスは、言語付き・言語なしのどちらでも新しいパスへ直接転送し、2 段階のリダイレクトにしない。末尾スラッシュの有無をそろえて判定し、**クエリ文字列（`url.search`）を落とさない**。
  - 言語なし・別名のリダイレクトには **`Vary: cookie, accept-language`** を付ける（付けないと共有キャッシュが別言語の訪問者に同じ転送先を返す）。国コード別名のリダイレクトは cookie や Accept-Language に依存しないので `Vary` は付けない。
  - ファイルパス（`.` を含むパス）や内部パス（`_`・`@` で始まる先頭要素。`/_build/...`、`/@fs/...` など）は転送対象外で `undefined` を返す。`/jp/...` のような既存言語のパスで古い名前を踏まないものも `undefined`（ルーターに任せる）。

## 2. リンク（内部・外部・ファイルのダウンロード）

- **サイト内のページへのリンクはルーターの `<Link>`（または `ButtonLink`）** で書く。言語付きルートへは `<Link to="/$locale/download" params={{ locale }}>` のように `locale` を渡す（`locale` は `useLocale()` から取れる）。生の `<a href="/...">` は `defaultPreload`（乗せる・触れる・フォーカスで先読み）が働かず、ページ全体を読み込み直すため使わない。
- **外部サイトへのリンクは `src/ui/ExternalLink.tsx` の `<ExternalLink>`** を使う。新しいタブ（`target="_blank"`）、`rel="noopener"`、`ArrowSquareOut` アイコン、読み上げ用のラベル（`nav.new_tab`）、行折れ防止の単語結合子 U+2060 が入っている。アイコンだけの外部リンク（フッターの GitHub 等）では `iconClass="sr-only"` を渡してアイコンが 2 つ並ばないようにする。MDX 内の外部 URL リンクは `src/docs/mdx.tsx` が自動で `ExternalLink` にする。
- **ファイルの直接ダウンロードのリンクだけは `<a>` か `<ButtonAnchor>` を使う**（配布物の `.exe` などはページを離れないため、新しいタブ用の外部ページリンクにはしない）。

## 3. 文言（`web.json`）と英語固定の見出し

- 画面に出す一般の文言は `locales/<言語>/web.json` に置き、`useT("<名前空間>")` または `translate(locale, "<名前空間>", "<キー>", vars)` で引く。`web.json` の型はソース言語（`locales/languages.json` の `source`、現在 `en`）の型から決まる。
- **4 言語（`en`・`ja`・`zh-Hans`・`zh-Hant`）すべての `web.json` に同じ名前空間・同じキー集合を追加し、`{name}` 形式の差し込み変数名も全言語で揃える**。言語一覧に言語を足したら、その言語の `locales/<コード>/web.json` を置く（`messages` は `import.meta.glob("@locale/*/web.json")` で読む）。国旗の絵文字は使わず、和欧文間の半角スペースなど言語ごとの規約（`locales/<言語>/GUIDELINES.md`）に従う。
- **見た目の理由で全言語英語に固定する見出しは `web.json` に入れない**。About ページの信条の小見出し（`Mission`・`Vision`・`Support`）、ダウンロードページと寄付ページの見出し（例: `Help keep nyaw free`）は、ページに直接英語文字列で書き、`lang="en"` を付ける（`ActionPage` の `title` プロパティに渡せば `ActionPage` が `<h1 lang="en">` にしてくれる）。About の見出しやダウンロード／寄付の見出しを翻訳ファイルに足すと規約違反になる。
- ページタイトル用の `meta.<name>_title`・`meta.<name>_description` は SEO 用の文字列なので、上の英語固定の表示見出しとは別に各言語へ翻訳して置く。

## 4. 色・角丸・外枠・余白・文字組み

- 色は `src/styles.css` の `@theme static` と `:root` にある役割変数（`bg-card`、`bg-frame`、`text-neutral-text`、`text-neutral-text-low`、`bg-accent`、`border-neutral-border-subtle` など）と `variants.ts` のクラスを使う。**Tailwind の既定パレット色（`bg-blue-500`、`text-gray-600`、`bg-white` の直指定等）を新たに使わない**。標準の色はライトが既定で、ブランドの色は `data-brand` を付けた要素の内側だけに効くオプトイン（`[data-brand]`）である。
- **テーマ領域は固定**（利用者が選ぶテーマ切り替えや OS の dark mode 追従はない）:
  - 本文のカードと、その中から開くポップアップ・ドキュメントの目次の面はライト（`--card` や標準の色）。
  - 外枠・フッター・読み込み画面・角のボタンとそこから広がる面はダーク（`--outer` = `#000000` や固定の `fixed` バリアント）。黒い外枠の上に文字や部品を置くときは `.on-outer` の範囲に入れ、ロゴには `onOuter` を使う。
- 角丸はスーパーエリプス（`corner-shape`）を前提とし、**中に項目を並べるパネルは外側の半径を「内側の項目の半径＋余白」にして同心にする**（`variants.ts` の `popupRadiusClass`・`POPUP_INSET` を参照）。
- 同じクラスの組み合わせが 2 か所以上に出てきたら **`src/ui/variants.ts` に名前を付けた export を足してそこから参照する**。`buttonClass({ variant, size, className })` を使い、呼び出し側の `className` は配置・幅など `variants` が持たない性質だけを末尾に足す（色や variant の上書きに使わない）。
- **テキストと並べるアイコンは文字のベースラインに揃える**: `variants.ts` の `textIconClass` をアイコン側に付け、親に `items-baseline` を付ける（枠の中央に揃える `items-center` は、フォントによって上下にずれるので使わない）。帯の内側の幅は `frame-x`（`containerClass`）でそろえ、外枠の太さ `--frame-gutter`（8px）などの値を各所にハードコードしない。

## 5. 文字組み（`src/typography.css`）と `Accept-Language`

- 言語ごとの書体・禁則・折り返しの違いは **`src/typography.css` の `[lang|="<コード>"]` ブロック内にだけ**書く。ページの `.tsx` や他の CSS に言語ごとのフォント指定を散らかさない。
- ブロックを足したり指定プロパティを足したりするときは **全言語ブロックが同じ種類のプロパティを持つこと**を保つ（`src/i18n/typography.test.ts` が `declared` プロパティ一覧の一致を検査する）。全言語の `--font-sans` は `"helvetica-lt-pro",` から始め、中国語（`zh-Hans`・`zh-Hant`）の漢字には Web フォントを追加読み込みせず OS の標準フォントセットを並べる。`--font-mono` は `0xProto` を先頭にし、和文ページでは後ろに和文フォントも並べる（0xProto に和文グリフがないため）。

## 6. モーション・メニュー・背景の丸・イントロ

- **動きは anime.js を優先し、CSS の `@keyframes` アニメーションは新たに使わない**。CSS で書いてよいのは、ホバーや状態切り替えに合わせた色・不透明度の transition だけ。スクロールには lenis を使う。UI の状態切り替えの時間は `src/motion/duration.ts` の `duration` トークンを使い、ページ演出など独自の時間はその動きの定数に持つ。
- **`prefers-reduced-motion`（コード上は `src/motion/reducedMotion` の `reducedMotion`）では動きを出さない**（anime.js の移動・回転・伸縮、lenis の滑らかなスクロール、イントロ再生、丸の回転や操作への反応、カルーセルの滑走を止め、即座に最終状態にする）。動いている要素の初期状態を CSS で隠す `.motion` の扱いを壊さない。
- メニュー（`MobileMenu.tsx` / `menuMotion.ts` / `MenuStack.tsx`）を触るときの制約:
  - ネストは新しい面を開かず、開いている面の中をスライドさせる（`MenuStack`）。選んだ言語の行はチェックのみで、行の背景を変えない。Esc や「戻る」は一つ戻るだけで面を閉じない。閉じている間は表示中の一覧のまま縮め、次に開くときにルートへ戻す（閉じる動きと入れ子スライドを重ねない）。
  - 面の大きさ変化は幅・高さと `overflow`・`border-radius` で切り抜き、**`clip-path` のアニメーションは使わない**（Android Chrome で変わり続ける `clip-path` マスクの描画が間に合わず面が消えることがある）。背後の黒いベールは `transform` を持つ面の箱の外（Portal 直下）に置き、面にドロップシャドウを付けない。触覚中心の端末ではぼかしを省く。寸法は開閉の開始やサイズ変更時だけ測り、毎フレームの描画途中で読まない。
- 背景の丸（Bubbles）はランディングの本文カードの内側だけに出し、丸は増やさず・速さや大きさを丸ごとに変えず・重ねず・`backdrop-filter` を重ねず、常時回転は 30fps に間引く。スクロール連動の動きは付けず、縦長画面では置いた向きでカードの左右外にある丸を足す（アプリのパネルは横長なので持たない）。**丸の並び・動き・数値・配色を変えたらアプリのセットアップ最初の画面（`apps/nyaw/crates/screens/setup`）も同じ内容に合わせる**（Web だけ変えて終わりにしない）。
- フルロゴのイントロ（`Loading.tsx`・`IntroLogo.tsx`）はランディングを最初に開いたときだけ読み込み画面で再生し、再生後のロゴの DOM をそのままページの置き場所へ移す（置き場所のハイドレーションを待ってから移す）。他ページからの遷移では `loader` で事前にコードとデータを読み、黒からブランド色へのワイプは背景だけを変える（ロゴ自体は最初から色付き）。読み込み画面の地は `#000000`、輪の地は `#282828` で固定し、About の先読みはイントロと丸の動きが終わるまで始めない。元の Lottie や動きを変えたら `node scripts/bake-intro.mjs` で `intro.webp` を焼き直し、ワイプ開始コマ（`design::RIGHT_EAR_FRAME` 相当）も確認する。

## 7. ダウンロードのリリース選びと GitHub API バックオフ

- 最新の安定版（`src/download/releases.ts` の `pickReleases`）は `!draft && published_at && !prerelease` で絞り、**リリースノート末尾の `<!-- nyaw-build: <番号> -->` から読むビルド番号の最大値**で選ぶ。`tag_name` の文字列比較や semver の大小比較で選ばない（ビルド番号が同じなら API の並びで先にあるもの）。これはアプリの更新確認と同じ基準。
- 配布物の選び方は名前の末尾で行う: Windows のインストーラーは `-setup.exe`（他の `.exe` に一致させない）、Linux は `LINUX_PACKAGES` の順に `.AppImage`・`.deb`・`.rpm`・`.pkg.tar.zst`・`.tar.gz` を探し、形式名とディストリビューション名を表示する。配布物の名前の規則は `.github/workflows/release.yml`（`publish` ジョブの asset 名）とセットで、片方を変えたらもう片方も確認する（アプリ側の `update::Package` も同じ規則を使う）。
- `GITHUB_TOKEN` は Workers のシークレット（未設定なら未認証 60 回/時、設定すれば 5000 回/時）として使い、レスポンスは Workers の Cache API に 10 分キャッシュする（`getDownloads.ts`）。API 取得失敗時は配布ボタンの代わりに GitHub Releases へのリンク（`ExternalLink`）を出す。
- 失敗時の再問い合わせ待機 `backoffSeconds` は `Retry-After`（秒）を最優先し、なければ `x-ratelimit-remaining` が `0` のとき `x-ratelimit-reset - now/1000`、どちらもなければステータス 401 で 600 秒・それ以外で 60 秒を基準にし、**結果を 60〜3600 秒の範囲に切り詰める**（1 分未満で詰まったまま再試行しない）。認証失敗もキャッシュして問い合わせを止める。

## 8. 画像・動画・studio 撮影

- `public/` に置く画像は **WebP**（文字や縁がある UI の絵は可逆 WebP）、動画は **WebM（VP9）** にする。PNG・JPEG・GIF・MP4 などは置かない（SVG は例外）。`src/media.test.ts` が `public/` 以下を再帰的に検査するので、新しいファイルを置いたらパスと拡張子を確認する。
- UI の絵や動画を手作業で作らず、撮影ツール `studio` の台本（`apps/web/studio/*.toml`）に撮影を足して `apps/nyaw/` で `cargo studio`（または `cargo studio -- features`）で撮る。台本には撮影用の見本データ（`apps`、`windows`、`notifications`）を差し込み、開発者の PC のアプリや通知など個人の情報を映さない。書き出した成果物（`public/scene/`・`public/wrist/`・`public/about/`・`public/features/`）はコミットする。アプリの UI や文言を変えたら既存の絵も撮り直す。
- 機能ページの絵は `public/features/<名前>-light.webp`（`studio/features.toml` が英語ライトで撮る）を MDX の `<Shot>` で載せる。

## 9. インポート・整形・検証コマンド

- インポートは別名（`@/` = `src/`、`@locale/` = ルートの `locales/`、`@assets/` = ルートの `assets/`）で書く。別名を足すときは `alias.ts` と `tsconfig.json` の `paths` の両方を揃える。アイコンは `@phosphor-icons/react/dist/csr/<名前>` から読み込む。Phosphor の `ArrowSquareOut` は `ExternalLink` が持っているので、外部リンク内にさらに手で足さない。
- `apps/web/` で実行（ルートからは `pnpm --filter web <名前>`）:

```bash
pnpm fmt:check   # oxfmt（直すときは pnpm fmt）
pnpm lint        # oxlint --deny-warnings
pnpm typecheck   # tokens 生成後に tsc --noEmit
pnpm test        # vitest（単体テストとカバレッジ、文言・文字組み・ドキュメント・media の検査を含む）
pnpm build
```

- テストは Vitest（`src/**/*.test.ts`。pure な関数やロジックは unit テストで固める）と Playwright（`e2e/`）に分ける。`embla` の滑走計算や fumadocs-ui 依存の id・属性セレクタ、角やレイアウトの幅指定を変えたときは関連する E2E（`e2e/highlights.spec.ts` やフォント・ドキュメントの E2E）も確認する。
- 公開（`web.yml` の `deploy`）は `main` への push でウェブサイトに関係する変更があり、fmt・lint・typecheck・test・build・e2e の検査がすべて成功した場合だけ行われる。公開後の疎通確認が失敗しても公開済みの内容は自動で戻らない。
