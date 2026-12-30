# ライセンスの図

ライセンスの構成を示す図を生成する。図は、MPL-2.0、MIT OR Apache-2.0、nyaw のブランド資産の三つを説明する。同梱する第三者の素材とコントローラ画像は、図に含めず、ドキュメントのライセンスのページの本文で説明する。

三つを層に積み、アプリが基盤を利用する向きと、ブランド資産が上の二つのライセンスの対象外であることを示す。`locales/` の言語ごとに `images/` へ生成してコミットする。ドキュメントのライセンスのページが、表示言語とテーマに合う画像を `LicenseDiagram`（`src/docs/LicenseDiagram.tsx`）で表示する。

## 生成とレビュー

`apps/web` で実行する。依存するパッケージはない。

```sh
node license-diagram/build.mjs    # images/ の SVG を作り直す
node license-diagram/review.mjs   # http://localhost:4174/ で確認する
```

レビューのページは、ライトとダークの図をウェブサイトの本文のカードの色の上に並べる。このディレクトリのスクリプトと文面、`tokens.json`、ウェブサイトの `styles.css` のいずれかを保存すると、図を作り直してページを更新する。

`images/` は自動では作り直されない。このディレクトリのスクリプトや文面のほか、`tokens.json`、`styles.css`、書体、アイコンを変えたときは、生成し直してコミットする。

## 構成

| ファイル                                        | 内容                             |
| ----------------------------------------------- | -------------------------------- |
| `build.mjs`                                     | 図の内容と構図                   |
| `locales/<言語>/license-diagram.json`（ルート） | 翻訳する文面                     |
| `svg.mjs`                                       | 角丸、文字、アイコンの描画部品   |
| `theme.mjs`                                     | 配色とデザイントークンの読み込み |
| `font.mjs`                                      | フォントの字形をパスにする処理   |
| `images/`                                       | 生成した SVG                     |

色はウェブサイトと同じ Catppuccin（ライトは Latte、ダークは Frappé）を `src/styles.css` から読む。角丸、余白、文字の大きさは `apps/nyaw/crates/design/tokens.json` から、書体は同じクレートの `fonts/` の Gen Interface JP（中国語は Noto Sans SC / TC、いずれも OFL）、アイコンは `icons/` の Phosphor Icons（MIT）から読む。項目の印は fill、矢印は bold を使う。`<img>` で表示する SVG は外部のフォントを読めないため、文字はパスにして埋め込む。中国語は可変フォントの既定アウトラインで組み、ウェイトによる輪郭の太さの差は付けない。

## 翻訳

文面は、アプリとウェブサイトの翻訳と同じガイドライン（ルートの `locales/GUIDELINES.md` と `locales/<言語>/GUIDELINES.md`）に従う。日本語はです・ます調で書き、読み手への依頼は「〜してください」とし、短い文に句点を付けず、数字の前後に空白を入れない。

出力は `images/license-<言語>-<テーマ>.svg` になる。言語を増やすときは、ルートの `locales/languages.json` に足し、`locales/en/license-diagram.json` を複製して `locales/<言語>/license-diagram.json` を作る。キーが足りなければ、生成が失敗する。

- 改行: `|` を含む文は `|` の位置で、含まない文は空白の位置で改行する。日本語のように空白で区切らない言語では、改行してよい位置に `|` を置く。
- 差し込み: `{name}` のような波括弧の部分は、生成時に値へ置き換わる。名前を変えずに残す。
- 翻訳しない語: ライセンス名とクレート名は `build.mjs` に直接書いてある。
- 文字: その言語の書体（中国語は Noto Sans SC / TC、それ以外は Gen Interface JP）にない文字があると、生成が失敗する。

ライセンスの内容や対象を変えたら、`build.mjs` の内容と文面を、`LICENSE.md` と各クレートの `Cargo.toml` の `license` に合わせて直す。ライセンスのページの本文と、図の代替テキストも確認する。
