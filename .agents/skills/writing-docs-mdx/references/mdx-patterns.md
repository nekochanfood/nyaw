# Q&A・機能ページ・撮影コンポーネントの詳細パターン

`docs/GUIDELINES.md` の第 4〜6 節を要約した参照用メモ。迷ったら正本の `docs/GUIDELINES.md` と実際の既存ページ（例: `docs/ja/(users)/features/keyboard.mdx`、`docs/ja/(users)/support/` 配下）を確認する。

## Q&A（`docs/<言語>/(users)/support/<カテゴリ>/<質問>.mdx`）

- 1 つの質問につき 1 ページ。カテゴリ名は分類を表す名前（「〜関連」、英語は名詞句）にし、症状の文にしない。
- frontmatter の `title` は常体の質問文（「〜？」）か症状（「〜ない」「〜される」で句点なし）。`icon` も必須。
- 本文の先頭は質問への答えを囲む `<Answer>`。補足・コマンド・注意書き（`<Callout>`）も `<Answer>` の内側に書く。`<Answer>` の後ろに置けるのは `<Check>`・`<Steps>`・`##` 見出しの節だけ。環境で答えが変わる場合は `<Env>` ごとに `<Answer>` を置く。
- 順序のある手順だけを `<Steps>` に入れる。順序のない確認・対処は `<Check title="SteamVR は起動していますか？">...</Check>` のように、確認する問いを `title` に付ける（右の目次には載らない）。
- ページ末尾に `## 関連する情報`（英語など他言語ではその言語の見出し）を置き、関連する質問・機能ページを `<Questions>` で囲んで列挙する。
- 質問を追加したら、同じ言語の `support/index.mdx` にも一覧項目（`<Questions>` で囲んだ箇条書き等、既存形式に合わせる）を追加する。

## 機能ページ（`docs/<言語>/(users)/features/`）

- 流れ: 概要（1〜2 文）→ 種類やしくみ → 表示のしかた・始め方（`<Steps>` や `<Shot>`）→ 使い方（番号付き見出し）→ 設定（設定経路と番号項目。範囲・刻み・標準値は書かない）。
- 番号付き見出しの形式は厳密に守る:

  ```mdx
  ### <Mark n={1} /> 項目名 [!toc] [#anchor1]
  ```

- `<Shot>` には `anchor="anchor"` と `marks={[[1, x, y]]}` を渡し、同じ番号 `n` の `<Mark>` 見出しと `anchor` / `[#anchor1]` が対応するようにする（`content.test.ts` が `#<anchor><番号>` の存在を検査する。座標などの引数形式は既存ページの実例に合わせる）。
- `<ShotCarousel>` 内の絵には `marks` を付けない。
- 絵に写っている要素（見るだけの要素も含む）は漏れなく番号項目にする。「下で切り替えます」「絵の番号は下の見出しに対応します」のような構造を説明するメタ文は書かない。
- `<Shot name="..." alt="..." width={...} height={...} />` はテーマ別の WebP を自動で選ぶ。`alt` は絵の内容をその言語で説明する。

## 撮影と素材の置き場

- UI 撮影は `apps/nyaw/` で `cargo studio` を使う。台本は `studio/*.toml`（書き方は `studio/README.md`）。
- 書き出した画像・動画はコミットする対象（例: `apps/web/public/scene/`、`public/wrist/`、`public/features/` など既存の配置に従う）。Web 側の画像は WebP、動画は WebM（`src/media.test.ts` が検査する）。
- ランチャーや通知センターを撮るときは、個人のアプリや通知が写らないよう台本に見本データ（`apps`、`windows`、`notifications`）を入れる。
