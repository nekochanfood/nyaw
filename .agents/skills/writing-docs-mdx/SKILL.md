---
name: writing-docs-mdx
description: nyaw の公開ドキュメント（`docs/` 配下の MDX）や `meta.json` を作成・更新・翻訳・レビューするときに必ず使う。「ドキュメントを書いて」「docs にページを追加して」「ヘルプページ」「Q&A を追加」「機能紹介ページを更新」「4言語で docs を同期」「MEDIA-TODO」「設定経路を docs に書いて」などの依頼や、アプリの手順・設定画面・対応状況・ライセンスの変更に伴って `docs/` を更新する必要がある場合に使う。`apps/web` のドキュメント表示コードだけを触る場合は `apps/web/AGENTS.md` を読みつつ、本文の規約部分にこのスキルを使う。
---

# writing-docs-mdx

公開ドキュメント（`docs/`）の配置・構成・MDX・言語間同期の手順を定める。以下のパスはリポジトリルートを基準とする。

## 正本と必読ファイル

- 構成・執筆の正本: `docs/GUIDELINES.md`
- 翻訳・文体・用語の共通ルール: `locales/GUIDELINES.md` と各言語の `locales/<言語>/GUIDELINES.md`
- 共通の用語辞書: `locales/dictionary.json`
- 画面・設定の表示名の正本: `locales/<言語>/app.toml`（Web の部品文言は `web.json`）
- 書けるアイコン名: `apps/web/src/docs/iconNames.ts`（新しい名前を使うときは `apps/web/src/docs/icons.tsx` にも登録する）
- 自動検査の実体: `apps/web/src/docs/content.test.ts`、`apps/web/src/docs/source.test.ts`、`apps/web/src/i18n/dictionary.test.ts`

作業前に `docs/GUIDELINES.md` の該当節と、対象言語のガイドラインを読む。

## 1. 配置・言語間同期・`meta.json`

- 公開する現在の言語は `locales/languages.json` の `languages`（現状 `en`・`ja`・`zh-Hans`・`zh-Hant`）。ページを追加・削除・改名するときは、**すべての言語で同じ相対ファイル構成と `meta.json`** にする。
- 本文は `docs/<言語>/**/*.mdx`。カテゴリは利用者向け `docs/<言語>/(users)/` と開発者向け `docs/<言語>/(developers)/` で、括弧付きディレクトリ名は URL に含めない。ルート直下に置けるのは入口・リリースノート・ブランドガイドラインなどに限られる。
- `meta.json` の `pages` には、そのディレクトリ内のページ・サブディレクトリのスラッグを**すべて**並べる（`index` や `"(users)"` や `"updates"` のように `.mdx` を付けない形。実際の既存 `meta.json` に合わせる）。`title`・`icon`・`defaultOpen` は `pages` と同じトップレベルに置く。
- `features/` は概念ごとに 1 ページで、これ以上深くネストさせない。既存の概念ページに節を足せるなら新規ページを乱立させず、詳しく書くページを 1 つ決めて既存の回答・一覧を先に直し、別ページには結論とリンクだけを置く。
- リポジトリ向けの文書は `.md` で公開コレクション（`.mdx`）から外す。人間向け文書から `AGENTS.md` へ誘導せず、ルート `README.md` に手順や説明を足さない。

## 2. フロントマター・リンク・自動テスト用の一覧

- フロントマターには `title`・`description`・`icon` を必ず入れる。`icon` は `iconNames.ts` にある名前から選ぶ（`meta.json` の `icon` も同じ）。`description` は検索・OGP 用の `<meta>` 説明であり、タイトル直下には表示されないことを意識して書く。
- サイト内のドキュメントリンクは、同じ言語の絶対パス `/ja/docs/…`、`/en/docs/…` 形式にする（存在するページへリンクする。`content.test.ts` が検査する）。リポジトリ内ファイルへの参照は `https://github.com/nekochanfood/nyaw/blob/main/...` を使う。
- **新規ページ追加時に同じ変更で更新するテスト内リスト**（CI が検査する手書きの期待値。忘れると CI が落ちる）:
  1. `apps/web/src/docs/source.test.ts` の `PAGES`: 追加したページの URL パス（括弧ディレクトリを除いた `/updates` のような形）を、`meta.json` の目次順に合わせて追加する。`PAGES` だけでなく、同ファイルにカテゴリ直下の項目数などを直書きしている検査（`expect(categories).toEqual([...])` の数値など）もあるため、カテゴリ直下やトップレベルの構成を変えたときはテスト内の他の固定値も実構成と照合する。
  2. 文書に新しい nyaw の設定画面経路（例: 「設定」→「一般」→「アップデート」）を書く場合は、`apps/web/src/i18n/dictionary.test.ts` の `settingsPaths` にその経路の翻訳キー配列を順に追加する（既に登録済みの経路やその途中までの経路を書く場合は追加不要。`settingsPaths` の既存キー配列と照合してから判断する）。
- `content.test.ts` は言語ごとのファイル集合（`.mdx` と `meta.json` の両方）が全言語で一致することと、すべてのディレクトリの `meta.json` が直下の全ページ・全サブディレクトリを漏れなく列挙していることを検査する。サブディレクトリごと新設するときは 4 言語すべてに `meta.json` を置く。

## 3. 画面名・設定経路の正確な写し方

- 設定の項目名やボタン名は `locales/<言語>/app.toml` の実際の文字列に合わせる。記憶や英語の直訳で項目名を作らない。
- 経路の表記は言語ごとに異なる:
  - 日本語: `「設定」→「一般」→「アップデート」` のように各項目を `「」` で囲んで `→` でつなぎ、太字にしない。
  - 英語・中国語: 経路全体を太字にして `**Settings → General → About**`、`**设置 → 常规**` のように書く。
- nyaw 以外の設定画面（OS や GNOME など）の経路を書くときは、`dictionary.test.ts` が nyaw の設定経路と誤認しないよう太字内の `→` 連結を避け、箇条書き・`>`・文章で表す。

## 4. 環境差分（`<Env>` と `target`）

- 4 つの軸: `os`（`windows`, `linux`）、`wm`（`kde`, `gnome`, `wlroots`, `x11`。`os="linux"` のみ表示）、`runtime`（`steamvr`, `openxr`）、`device`（`touch`, `index`, `vive`, `steam-frame`, `hand`）。
- OS・WM・ランタイム・デバイスによる切り替えには **`<Tabs>` ではなく `<Env>`** を使う（`<Tabs>` は OS 軸以外のディストリビューション別コマンドなどに使う）。
- 同じ機能は 1 ページにまとめ、共通手順は 1 回だけ書き、環境で異なる箇所だけを `<Env>` で囲む。片方の環境の末尾に括弧で他環境を補足する書き方はしない。
- 本文の `<Env>` で使った軸と frontmatter の `env: [...]` は**完全に一致**させる（`content.test.ts` が検査）。例: `<Env os="windows">` を使うなら `env: [os]`、`<Env wm="gnome">` も使うなら `env: [os, wm]`。
- 属性内の半角スペース区切りは OR、複数属性の併記は AND、文中の一部分だけなら `inline` を付ける。ある軸で分岐したら全選択肢をカバーし、切り替えても文が欠けたり不自然な空白が出たりしないようにする。
- ページ全体が特定環境だけの内容（例: Linux だけのトラブル解決 Q&A）なら frontmatter に `target: { os: linux }` を指定する。

## 5. 内容の選び方と書式ルール

- 読者の目的（初めに答え・操作後の状態・完了の目印が分かる順序）で情報を並べ、実装順や変更履歴の順にしない。操作の可否・権限・上書きや消去の注意は、操作の直前に置き、折りたたまない。取り消せない操作は確定前に取り消し方を示す。
- **設定の範囲・刻み・選択肢・標準値は書かない**（`docs/GUIDELINES.md` の明記ルール。`<Spec>` も設定の範囲と刻みには使わない）。API の上限などの仕様値だけを `<Spec>` の 1 行ブロックで示す。
- 内部 API 名や実装上の言い訳、開発専用モードの説明を利用者向けページに入れない。1 段落は 1〜2 文を目安にする。
- `apps/web/src/docs/mdx.tsx` に登録されたコンポーネントは `import` せずそのまま使う。代表的な使い分け:
  - `<Steps>` / `<Step title="...">`: 順序のある手順 2〜5 ステップ。各ステップ 1〜2 文。
  - `<Details title="...">`: 通常は不要な例外・細かい制約を折りたたむ。重要な注意は `<Callout>`（1〜2 文。ただし操作前の必須注意は折りたたまず本文に置く）。
  - `<Env>`: 環境差分（上記のとおり `import` 不要）。
- Q&A（`(users)/support/`）や `features/` の詳しい構成（`<Answer>`・`<Check>`・`<Questions>`、`### <Mark>` と `Shot` の対応など）は `references/mdx-patterns.md` を読んで従う。特に Q&A の本文先頭の `<Answer>`、Q&A 追加時の `support/index.mdx` への追記、`ShotCarousel` 内の絵に `marks` を付けない点を外さない。
- UI の絵や動画は手で作った再現画像を使わず、studio（`apps/nyaw/` の `cargo studio` と `studio/*.toml` 台本）でアプリを撮影して作る。個人情報が写らないよう台本に見本データを入れる。未撮影の素材が必要なら `MEDIA-TODO` を使う。

## 6. `MEDIA-TODO` の書き方

未撮影素材は独立した段落に次の形で置く。

```mdx
{/* MEDIA-TODO video <共通ID> — <その言語での撮影内容の説明> */}
```

- 種類は `image`（位置・形・状態の比較）か `video`（手の動き・タイミング・遷移）を選ぶ。
- **種類と識別子（`<共通ID>`）は全言語で完全に同じ値・同じ箇所に置き、`—` の後ろの説明文だけを各言語の現地語で書く**。掲載後は全言語からフラグを外す。環境固有なら該当する `<Env>` の内側に置く。

## 7. 文体と機械検査される改行・スペース

- 日本語: です・ます調。「目の前に」「あなたは」などの利用者の視点・心情表現や「たとえば」での例示を避け、操作と結果を直接書く。画面に現れることは「表示」と書き、「出す」「出る」を避ける。短い文を句点で細かく刻まない。和文と英字・インラインコードの間に半角スペース、和文と数字の間にはスペースを入れない（句読点・括弧の内側は除く）。
- 英語: British English（`colour` 等。`dialog` と製品名を除く）、`I`/`we` を使わず、`Sentence case` の見出し。
- 中国語: 主語の「你／您」と過剰な「请／請」を省き、動詞中心で簡潔に書く。`zh-Hans` と `zh-Hant` は語彙も確認する。
- **文中改行の禁止（実テスト `content.test.ts` の検査範囲）**: `ja`・`zh-Hans`・`zh-Hant` のすべてで、CJK 文字どうしの間の改行が検査される（ガイドラインの節見出しには「日本語」とあるがテストは日本語と中国語に効く）。JSX タグ（`<Env>`・`<Step>`・`<Answer>` など）の内側も含め、**1 つの段落・1 つのリスト項目はソース上の 1 行で書く**。ブロック要素の間の空行は残してよい。フロントマターや JSX の属性行を無理に段落へ繋げる必要はない（検査はテストの `prose` 抽出と正規表現に基づくので、迷ったら `content.test.ts` を確認する）。
- 中国語の本文では漢字と半角英数字の間に半角スペースを入れる（`content.test.ts` は `{...}` の差し込みを置き換えた本文に対して `漢字[A-Za-z0-9]`・`[A-Za-z0-9]漢字` がないかを調べる）。`%` の前には入れない。

## 8. アプリの変更に伴う docs の追従と検証

アプリの手順・動作条件・対応状況・設定画面・ライセンスを変えたら、該当する `docs/` ページを探して同じ変更で更新する。文言や見た目を変えた場合は撮り直しが必要な絵の対象（`studio` 台本や `MEDIA-TODO`）も報告に明記する。

変更後の検証は `apps/web` ディレクトリ（またはルートから `pnpm --filter web ...`）で実行する。

```bash
# 対象を絞った確認（ルートから実行する例）
pnpm --filter web exec vitest run src/docs/content.test.ts src/docs/source.test.ts src/i18n/dictionary.test.ts

# リポジトリルートから（辞書の設定経路検査も含む）
pnpm run locales:check

# apps/web での一式確認（ガイドラインのチェックリスト）
cd apps/web
pnpm fmt:check
pnpm lint
pnpm typecheck
pnpm test
pnpm build
```

環境やスコープの都合で一式を回さない場合は、少なくとも 4 言語のファイル構成・`meta.json` の一致、`content.test.ts` が見る `env` と `<Env>` の一致・CJK 改行・スペース規則を自分で照合し、実行できなかったテストを明記する。Windows ローカルでは `meta.json` 関連テストがバックスラッシュのパスで失敗する既知の環境差があるため、失敗の内容がパスの区切り文字由来か確認して報告する。
