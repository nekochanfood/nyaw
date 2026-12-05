# apps/web

nyaw のウェブサイト。リポジトリ全体の構成と共有の規約はルートの [`AGENT.md`](../../AGENT.md) を参照する。

## 構成

- TanStack Start（React）を Cloudflare Workers で動かす（`vite.config.ts`、`wrangler.jsonc`）。サーバーの入口は `src/server.ts`。
- スタイルは Tailwind CSS、UI の部品は Base UI（`@base-ui/react`）、アイコンは Phosphor Icons を使う。ドキュメントのページは Fumadocs で作る（「ドキュメント」の節）。
- 動きは anime.js で付ける（ポップアップの出入り、ページの出入り、ヘッダーの項目の登場、要素の入れ替え）。CSS の animation（@keyframes）より anime.js を優先する。CSS で付けるのは、ホバーや状態の切り替えに合わせた色や不透明度の transition だけにする。スクロールは lenis で滑らかにする。動きを減らす設定（`prefers-reduced-motion`）では、どちらも使わない。
- フルロゴのイントロ（`assets/animations/logo-full` の Lottie）は、ランディングページだけで lottie-web で再生する（`src/layout/Loading.tsx`、`src/layout/IntroLogo.tsx`。ページへ移る動きは `src/layout/loadingTransition.ts`）。ランディングページを最初に開いたときは、HTML を読み終えたら読み込み画面で再生し、再生したロゴの DOM をそのままページの置き場所へ移して使い続ける。置き場所はページのハイドレーションの後に登録され、再生より遅れることがあるので、再生し終えたら登録を待ってから移す。ほかのページの読み込み画面は、イントロを出さずにフェードして消す。別のページからランディングページへ移ったときは、置き場所でイントロを再生する。再生し終えたロゴは、文字、耳、しっぽを押すと、その部品が反応する（Lottie の中の押せる範囲と反応の区間を使う。イントロの再生中は受け付けない）。動きを減らす設定では再生しない。
- ランディングページの本文の後ろには、背景の効果「Bubbles」を出す（「背景の丸（Bubbles）」の節）。
- ページの出入りは `PageTransition` が動かす。読み込み画面 → ページのフェードインの順に進め、遷移のときはフェードアウトしてから次のページの描画が落ち着くのを待つ（`src/motion/stage.ts` の `waitSettled`）。言語だけを替える移動と、ドキュメントの中の移動はフェードしない。動く要素は動きが始まるまで CSS で隠す（`.motion`）。
- 整形と静的解析は [Oxc](https://oxc.rs/) のツール（oxfmt、oxlint。それぞれ別のパッケージ）を使う。
- テストは Vitest（`src/**/*.test.ts`）と Playwright（`e2e/`）を使う。
- インポートは別名で書く（`@/` は `src/`、`@locale/` はルートの `locales/`、`@assets/` はルートの `assets/`）。別名は `alias.ts` と `tsconfig.json` の `paths` で揃える。

## ページと言語

- ページは言語ごとのパス（`/en/…`、`/ja/…`）に置く。言語のないパス（`/`、`/download` など）は、`src/server/localeRedirect.ts` が cookie（言語メニューで選んだ言語）か Accept-Language で選んだ言語へ 308 で転送する。
- 対応する言語は、ルートの `locales/languages.json` が一覧を持つ。コードに言語の一覧は書かず、言語を足すときは `locales/<言語>/web.json` を置く（文字組みは `src/typography.css` に言語のブロックを足す）。
- 文言は `locales/<言語>/web.json` に置き、`useT(名前空間)` で引く。すべての言語でキーと変数が元の言語と揃っていること、国旗の絵文字がないこと、日本語の和欧文の間隔はテストが確かめる。文言は翻訳の方針（ルートの `locales/GUIDELINES.md`）と、言語ごとのガイドライン（`locales/<言語>/GUIDELINES.md`）に従う。
- ページのタイトルは「（ページ名） / nyaw」。`head` は `src/seo.ts` の `seo` で、canonical、言語ごとの hreflang、OGP（画像を除く）を出す。robots.txt と sitemap.xml は `src/server/seoFiles.ts` が返す。

## 背景の丸（Bubbles）

アプリのセットアップウィザードの最初の画面（[`apps/nyaw/crates/setup`](../nyaw/crates/setup/AGENT.md)）が、イントロを含むこの演出を移植している。並び、動き、数値、配色を変えたら、アプリも合わせる。

`src/bubbles/` に置く。丸の並び（`circles.ts`）、描画（`Bubbles.tsx`）、見た目と CSS の動き（`bubbles.css`）、イントロの開始（`intro.ts`）、操作への反応（`interaction.ts`、計算は `field.ts`）に分ける。

- 使うのはランディングページの本文のカードの中だけ（`SiteLayout` が置く）。丸はカードの端まで描き、丸そのものは薄めたり切り抜いたりしない。端で丸が外枠に紛れないように、ライトの外枠の色（styles.css の `--frame`）は丸より濃くする。
- 丸の大きさと濃さはフルロゴの地の円をもとにし、位置は固定の値（`circles.ts`）。丸どうしは重ねない。丸は多いと不快に見えるので増やさず、縦長の画面では小さい丸を出さない。
- 常に動くので描画の負荷に注意する。常時の回転は毎秒 30 回の更新に間引き、丸の上に `backdrop-filter` を重ねない。
- 視差に見えないように、丸ごとに速さや大きさを変えない。常時のゆっくりした回転は、全体をまとめて回す。スクロールに合わせた動きは付けず、カードと一緒に流れる。回転の向きは、イントロとともに、出すたびにランダムに決める。
- イントロは、中央に近い丸から順に、カードの中央を軸に 90 度回り込みながら外から集まる。ロゴの斜めの帯と同時に始め、読み込み画面は、ロゴの再生と丸のイントロの両方が終わるまで残す。その間の丸は読み込み画面にも描き、画面いっぱいに見せる。終わったら、ロゴが置き場所へ移るのと一緒に、読み込み画面を画面全体から本文のカードの形に変える（背景は透かさず、丸は動かさない）。
- マウスを乗せると近くの丸が避け、クリックやタップで波が広がる。ロゴの押せる範囲の上の操作には応えない。
- 動きを減らす設定では、丸を止めて表示し、操作にも応えない。

## 機能ページ

`/<言語>/features`。ルートは `src/routes/$locale/features.tsx`、部品は `src/features/` に置く。

- 最初の画面は、帯と同じ色の地（`SiteLayout` がカードを `bg-frame` にする）の前に、アプリのダッシュボードを three.js の `CSS3DRenderer` と平行投影のカメラで組む（`DashboardStage.tsx`）。バーとナビゲーションバーはアプリのキャプチャの絵（「アプリのキャプチャ」の節、読み込みと並べ方は `scene.ts`）で、パネルにはランディングページの本文のカード（ブランドの地、丸、フルロゴ）を 3:2 で映す。パネルは別のレンダラーで描いてバーとナビゲーションバーの上に重ねる（場面ではバーとナビゲーションバーのほうが少し手前にあり、同じ 3D の中では、動き出しの大きなパネルに重なると前に出る）。下に見出しと、説明へ移るアイコン（下へだけ動き続ける）を置く。
- ランディングページから移るときは、ページをフェードせずに引き継ぐ（`handoff.ts`。`PageTransition` が呼ぶ）。ランディングページの下の見出しとボタンだけを下へフェードし、その間にカードの位置、丸の回転とイントロの途中の動き、再生中のロゴ（`takeIntroLogo`）を受け取る。機能ページは、カードと同じ位置と見た目のパネルを、3:2 にしながらダッシュボードの位置まで動かす（1〜2 秒、緩急は circ の inOut）。ロゴと丸の動きは止めずに続ける。パネルが落ち着く頃に、ナビゲーションバーとバー、見出しとアイコンが下から出てくる。
- 直接開いたときと動きを減らす設定では、動かさずにダッシュボードを置く。パネルの丸はイントロを済ませた並び、ロゴは静止画にする。
- スクロールすると、帯の内側の上端で中身を帯の色へ溶かす（`.scroll-fade`。不透明度は緩急のカーブで変える）。
- その下に、特徴のカルーセル（`Highlights.tsx`）を置く。スワイプとドラッグは Embla Carousel（`embla-carousel-react`）で、タッチパッドの横のスワイプはそのプラグイン（`embla-carousel-wheel-gestures`）で受け、スライドごとにぴったり止める（`skipSnaps` を切る）。選んだ絵（md 未満は列の幅いっぱいの 4:5、md から lg までは 1:1、lg 以上は 16:9。見出し、絵、説明が帯の内側に収まるように、低い画面では高さを抑えて 2:1 まで横長にする）は列の左端に止め、最後の絵も右に空きを出して列の左端に止める（`containScroll: false`）。列の外のスライドも画面の左右の端まで見せ（機能ページは本文のカードが横を切らず、画面を囲む帯も上辺だけにする。`[data-frame-band]`）、端で地の色へ溶かす（`.highlights-fade`）。選んでいないスライドは薄くし、押すと選ぶ（ドラッグの終わりは Embla が押したことにしない）。アイコン、題名、説明は絵の下に 1 組だけ置き、選んだスライドのものに替える。替えるときは、前の説明が進んだ向きと逆へ抜けてから、次の説明が進んだ向きから入る（anime.js。大きさは信条の段落とそろえる）。キーボードでは見出しの横の前後のボタン（主にタッチで操作する端末では、絵の並びの左右の端に重ね、端まで来た向きのものをフェードで消す）で動かし、動きを減らす設定では滑らせずに切り替える。特徴の 1 つ目は Rust で作っていること（Rust のロゴ、`RustLogo.tsx`。CC BY 4.0）、2 つ目はデスクトップを VR に映して操作できること（絵は、舞台と同じキャプチャから、ミラーリングのパネル、ナビゲーションバー、バーを正面から並べ、パネルに KDE Plasma のスクリーンショット（`assets/features/kde-desktop.webp`）を映したもの。`DashboardShot.tsx`）で、残りの絵と文言はまだ仮。
- 続いて信条の段落（ミッション、ビジョン、サポート）を置く。幅に余裕があれば、文章を右の列に置き、見出しの下端から 1 段下げて始める。文章の上には飾り（握手、動く OS のロゴ（`Platforms.tsx`）、ハート）を置き、高さをそろえる。サポートの段落は、見出しの下にサポートのページへのボタンを置く。

## ドキュメント

`/<言語>/docs/…` のページ。ルートは `src/routes/$locale/docs/$.tsx`、部品は `src/docs/` に置く。

### 書き方

- 本文はルートの `docs/<言語>/` の MDX で、目次の並びは同じディレクトリの `meta.json` の `pages` で指定する。
- カテゴリはディレクトリで作り、その `meta.json` の `title`、`icon`、`defaultOpen`（最初から開くか）、`pages` を指定する。名前を括弧で囲んだディレクトリ（`(users)` など）は、URL に含まれない。
- カテゴリは、利用者向け（`(users)`）と開発者向け（`(developers)`）の二つである。アプリを使う人に必要な内容は利用者向けに、ソースコードを扱う人に必要な内容は開発者向けに置く。
- OS や VR ランタイムによって内容が異なる事項は、事項ごとに一つの節を設け、その中で区別して記載する。特定の環境を基準にして、ほかの環境を補足として書き足さない。
- リポジトリのファイルは、`https://github.com/nekochanfood/nyaw/blob/main/…` の URL で参照する。テストはリンク先を確かめないため、参照するファイルを移動したら URL も直す。
- 対応状況の表は `(users)/compatibility.mdx` を正本とする。
- ライセンスのページの図は `license-diagram/` が生成する（手順は [`license-diagram/README.md`](license-diagram/README.md)）。
- frontmatter の `title`、`description`、`icon` は必須で、ビルド時に検査する（定義は `src/docs/collection.ts`）。
- `icon`（frontmatter とカテゴリの `meta.json`）は左の目次に並べるアイコンで、`src/docs/iconNames.ts` の名前から選ぶ。種類を増やすときは `src/docs/icons.tsx` にも足す。
- ページを追加するときは、すべての言語に同じ名前のファイルを作り、それぞれの `meta.json` に追加する。
- サイト内のリンクは、同じ言語のパス（`/ja/docs/…`）で書く。
- 本文で `import` せずに使える部品は `src/docs/mdx.tsx` にある。`Callout`、`Cards`、コードのタブ（コードブロックの `tab="…"`）などを使う。
- 文章は翻訳の方針とガイドラインに従う。ファイルの一致、リンク先、日本語の和欧文の間隔と文中の改行は `src/docs/content.test.ts` が確かめる。

### 構成

- fumadocs-core、Fumadocs MDX、fumadocs-ui を使う。`fumadocs-ui` の中身は、サイトの部品と同じ Base UI で作られた版（`@fumadocs/base-ui`）である。
- コレクションは Fumadocs MDX のマクロ API（`fumadocs-mdx/macro`）で定義するため、型検査の前のコード生成は要らない。Vite と Vitest の両方に `fumadocsMdx` のプラグインが要る。MDX 全体の設定（コードの配色など）は `source.config.ts` に置く。
- 目次はサーバー関数（`src/docs/getDocsPage.ts`）が組み立て、本文はブラウザがページごとに読み込む。本文はルートの `loader` に加えて `head` でも読み込む。ハイドレーションでは `loader` がブラウザで実行されず、読み込みを待たないと、サーバーが描画した本文がいったん消える。
- fumadocs-ui からは本文の配置と部品を使う。左の目次（`DocsNav.tsx`）、右の見出しの一覧（`DocsToc.tsx`）、右の一覧が出ない幅で本文の上に固定する帯（`DocsBar.tsx`）、狭い画面のページ一覧（`PageSheet.tsx`）は、サイトの部品である。
- 目次と見出しの一覧は、項目に点を並べ（`dot.ts`）、現在の位置まで Blue で塗って線でつなぐ。その先には線を引かない。点と線の形は左右でそろえる。帯（`DocsBar.tsx`）から開く一覧は、点と線を右に置き、見出しを右にそろえる。
- 文字と並べるアイコンは、枠の中央ではなく文字のベースラインにそろえる（`ui/variants.ts` の `textIconClass`）。本文の書体は閲覧者の環境で変わり（キットが読み込めない場合を含む）、中央にそろえると上下にずれる。
- テーマと言語の切り替えはサイトのヘッダーを使い、fumadocs-ui の同じ機能は止めている。検索はまだない。
- 部品の文言は `locales/<言語>/web.json` の `docs` に置き、`src/docs/translations.ts` で fumadocs-ui のキーに割り当てる。
- `/jp/…` は `/ja/…` へ転送する（`src/server/localeRedirect.ts`）。

### 見た目

- 色は `src/styles.css` の `@theme static` で、fumadocs-ui の色の役割（`--color-fd-*`）に標準のテーマの色の役割を割り当てる。左の目次の面は、帯と本文のカードの中間の色（`--panel`）にする。
- サイトの部品の見た目はクラスで指定し、fumadocs-ui の部品への指定は `src/styles.css` の末尾の「ドキュメント」の節に置く。fumadocs-ui の半透明の指定（背景のぼかし、薄く透ける面）は使わない。
- 狭い画面のページ一覧（`PageSheet.tsx`）には、背景のぼかしとぼかした影を使わない。スマートフォンでフレームが落ちる。
- 左右の余白は本文の左右の余白（`--content-pad-x`）にそろえる。目次が左に出る幅では、題名と右の見出しの一覧をカードの上端から `--docs-pad-top` の位置にする（左の目次は広げない）。カテゴリの名前は題名の上の余白に置き、題名の位置を変えない。本文の箱の角は `--radius-md` にする。
- 機能と状況を並べる表は `<div className="docs-matrix">` で囲み、状況の列を語の途中で折り返さない。
- fumadocs-ui への指定は要素の id と属性に当てているため、fumadocs-ui を更新したら E2E テストと画面で確かめる。
- 左右の固定した列（`column.ts`）は、高さの分の負の余白で固定の範囲の高さを 0 にし、本文のカードの下端で切り取らせる。スクロールのたびに JavaScript で高さを変えると、列が揺れる。

## 見た目

- 書体と文字組みは `src/typography.css` で指定する。言語ごとの違い（書体、禁則、折り返しなど）は、言語のブロック（`[lang|="ja"]` など）にまとめ、ほかのファイルに言語ごとの指定を書かない。言語や指定の種類を増やすときの手順は、ファイルの先頭に書く。
- 本文の書体は Adobe Fonts のヘルベチカ LT Pro（欧文）とヒラギノ角ゴ ProN（和文）を優先し、後ろに言語の標準の書体を並べる。キットの ID は環境変数 `VITE_ADOBE_FONTS_KIT_ID` でビルド時に渡す（手元は `.env`、CI は GitHub の Variables で、渡すのは E2E と公開の `deploy` ジョブ。`src/fonts.ts` がキットのスクリプトを読み込み（日本語の書体は CSS の URL では配信されず 412 になるため、JavaScript の埋め込みを使う）、`e2e/fonts.spec.ts` が読み込めることを確かめる。ローカルで確かめるときは、環境変数を渡して `pnpm e2e` を実行する）。未設定のときは読み込まず、標準の書体になる。キットのドメインの制限は設けない。ウェブだけで使い、アプリには入れない。等幅は 0xProto（OFL）で、アプリの `fonts/` のファイルを配信する（`--font-mono`）。
- 色は、アプリのデザイントークン（`tokens.json`）のライトとダークを標準にする。`src/styles.css` の `:root` に役割（`card`、`frame`、`neutral-text`、`accent`、`progress` など）の変数を置き、Tailwind にも同じ名前で登録する。ブランドのテーマ（Catppuccin。ライトは Latte、ダークはロゴと同じ Frappé。帯は Crust）は `[data-brand]` で同じ変数を上書きする。適用はオプトインで、要素に `data-brand` を付けるとその中だけに当たる。本文のカードに付けるのはブランディングページ（ランディングページ）だけで（`SiteLayout.tsx`）、ほかのページの本文のカードと読み込み画面は標準のテーマである。ランディングページでは、ロゴのイントロの斜めの帯が動き出すのと同時に、カードと読み込み画面の地の色だけが外枠と同じ色から斜めに中央から広がる丸で塗り替わり（`.brand-wipe`）、塗り替わった後で丸が入ってくる（`bubbles/intro.ts` の `enterBubbles`）。別のページから移ってきたときは塗り替えを見せず、再生の始めからブランドの色にする（`IntroLogoSlot`）。テーマの切り替え（ライトとダーク）はブランドの有無に関わらず効く。
- テーマは保存したもの（`localStorage`）か OS の設定に従う。`src/theme.ts` の `themeScript` が描画の前に `<html data-theme>` を付ける。切り替えは画面全体のクロスフェード（View Transitions API）で見せ、要素ごとの色のトランジションは使わない（継承した色の補間が毎フレーム作り直され、文字やアイコンがチカチカする）。
- 角はスーパーエリプス（`corner-shape`）。対応するブラウザでは、トークンの角丸に `--corner-scale` を掛けて広げる。中に項目を並べるパネルは、外側の半径を「中の半径＋余白」にして角を同心にする。
- ページは帯（外枠）で囲み、その内側に本文のカードを置く。ヘッダーは上辺の帯に、フッターはカードの下の帯に載る。帯の寸法（`--frame-*`）、帯の色（`frame`。ライトは白。ダークはアプリの background）、重なり順（`--layer-*`）は `src/styles.css` の `:root` にまとめ、ほかの場所に数値を書かない。帯の内側に置くものの幅は `frame-x` でそろえる。幅は、帯の内側の高さから作る 3:2（高さの 1.5 倍）までにする。画面の幅が足りないときは 3:2 を解いて画面の幅いっぱいにする（どのページも同じ。画面の高さは変わるので、幅の上限の値は持たない）。
- ヘッダーのページへのリンクは、開いているページと、その上位のページのものの下に Blue の点を出す。点は 1 つで、移るときは伸びてから縮む（`src/layout/NavDot.tsx`）。判定はルーターが付ける `data-status` を使う。
- 見た目のクラスの組み合わせは `src/ui/variants.ts` にまとめる。同じ組み合わせが 2 か所以上に出てきたら、`variants.ts` に名前を付けて足す。
- UI の状態の切り替え（ポップアップの出入り、パネルの切り替え）の時間は、トークンの時間（`src/motion/duration.ts` の `duration`）を使う。ページの演出（ページの出入り、ヘッダーの項目の登場）の時間は、それぞれの動きが持つ。

## アプリのキャプチャ

アプリの GPU テスト（`apps/nyaw/crates/ui/tests/gpu/site.rs`）は、パネルのキャプチャを `public/scene/<テーマ>-<言語>/<場面>/` に書き出す。機能ページは、ダッシュボードの場面（`mirroring/`。バーの `dashboard.png`、広がった形のナビゲーションバーの `nav-bar.png`、並びの `scene.json`）を使い、コミットしておく。アプリの見た目（ダッシュボード、ナビゲーションバー、文言）を変えたら、`apps/nyaw/` で次を実行して書き出し直す（Windows と GPU が要る）。

```sh
cargo test -p ui --test gpu -- --ignored site
```

キャプチャでは、ナビゲーションバーの題名を練習用のウィンドウの名前ではなく「nyaw」にする（`i18n` の `test-support` フィーチャーの `set_override`）。

OGP の画像はまだない。用意したら、`src/seo.ts` の `seo` に og:image と twitter:image を足す。

## コマンド

このディレクトリで実行する（ルートからは `pnpm --filter web <名前>`）。

| コマンド                                     | 内容                                         |
| -------------------------------------------- | -------------------------------------------- |
| `pnpm dev`                                   | 開発サーバー                                 |
| `pnpm build` / `pnpm preview`                | 本番ビルドと、その手元での確認               |
| `pnpm fmt` / `pnpm fmt:check`                | 整形と、その確認                             |
| `pnpm lint` / `pnpm typecheck` / `pnpm test` | 静的解析、型検査、単体テスト                 |
| `pnpm e2e`                                   | E2E テスト（ビルドしたサイトを配信して実行） |
| `pnpm run deploy`                            | Cloudflare Workers へのデプロイ              |

E2E テストを初めて実行するときは、`pnpm exec playwright install chromium firefox webkit` でブラウザを取得する。

CI（`.github/workflows/web.yml`）は整形の確認、静的解析、型検査、単体テスト、ビルド、E2E テストを、それぞれ別のジョブで並列に実行する。単体テストはカバレッジを計測し（`src/` と `scripts/` の全ファイルが対象）、結果を実行の概要に載せる。下限は設けない。実行するのは、ドラフトでない PR の更新と `main` への push だけである。

## 公開

サイトは <https://nyaw.chanfoo.net> で公開する（`wrangler.jsonc` のカスタムドメイン）。

- `web.yml` の `deploy` ジョブがデプロイする。実行するのは、`main` への push がウェブサイトに関係し（判定は `.github/scripts/changes.sh` の `web`）、検査がすべて成功したときである。検査が失敗した場合、公開中の内容は変わらない。公開の後に、サイトのページが応答することを確認する。この確認の失敗は公開の後に起きるため、公開した内容は元に戻らない。
- 認証には GitHub の `production` 環境のシークレット `CLOUDFLARE_API_TOKEN`（テンプレート「Edit Cloudflare Workers」で作り、対象をこのアカウントと `chanfoo.net` に絞る）と `CLOUDFLARE_ACCOUNT_ID` を使う。この環境は `main` からしか使えない。
- 失敗したデプロイは、Actions の画面で失敗したジョブを再実行する。

## デザイントークン

`scripts/tokens.mjs` がアプリの `tokens.json`（`design`）から角丸を、`durations.json`（`animation`）から時間を読み、`src/tokens.css` に書き出す（`dev`・`build`・`typecheck` が実行する。コミットしない）。

- 色は、標準のテーマの色以外はアプリと共有しない（例外として、アプリはセットアップウィザードの最初の画面にブランドのテーマの色を写して使う。`apps/nyaw/crates/design/src/brand.rs`。`[data-brand]` の色を変えたら合わせる）。色は `src/styles.css` が標準のテーマとブランドのテーマの値で持ち、役割の名前で Tailwind に登録する（`bg-card`、`text-neutral-text` など）。Tailwind の既定の色は使わない。ライトとダークは `light-dark()` で、`color-scheme`（テーマ）に従う。
- 余白は Tailwind の既定（4px の倍数）を使う。文字の大きさなど、アプリの画面向けの値は共有しない。
- ウェブサイトの色の組み合わせは、コントラストの検査を受けない（アプリのビルドが検査するのは `tokens.json` の色だけ）。

`src/routeTree.gen.ts` は TanStack Router が生成する。手で編集せず、コミットする。
