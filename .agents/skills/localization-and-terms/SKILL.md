---
name: localization-and-terms
description: 翻訳・ロケール・言語追加・用語辞書（locales/dictionary.json）を追加・変更・レビューするときに必ず使う。「翻訳を足して」「文言を追加して」「i18n」「ロケール」「言語を追加して」「言語メニュー」「locale」「用語を辞書に登録」「dictionary.json」「app.toml」「web.json」「testing.toml」「language-names」「zhcn ではなく zh-Hans」などの話題や、`locales/` 配下・アプリの `i18n::t`・Web の `useT` に関わるすべての作業で使う。
---

# localization-and-terms

利用者に届く文言と用語の追加・変更手順を定める。以下のパスはリポジトリルートを基準とする。

## 最初に読む正本

- 共通ルール: `locales/GUIDELINES.md`
- 言語別の文体・句読点・引用符: `locales/<言語>/GUIDELINES.md`（`ja`、`en`、`zh-Hans`、`zh-Hant`）— 対象言語のものを読む
- 用語辞書: `locales/dictionary.json`、言語一覧: `locales/languages.json`（構造は `{ "source": "en", "languages": [...] }`）
- アプリ側の仕組み: `apps/nyaw/crates/i18n/AGENTS.md` と `apps/nyaw/crates/languages/AGENTS.md`、Web 側: `apps/web/AGENTS.md` の「ページと言語」

## 1. 書く前の確認（キー名から推測しない）

大きな `app.toml` や `web.json` を 4 言語分すべて最初から最後まで読む必要はない。`grep` や行範囲指定で対象のセクション・キーと英語ソースの該当部分を先に特定し、その周辺と既存の命名パターンを読む（ガイドラインや `AGENTS.md`、表示の振る舞いが分からないときの呼び出し元コードは読む）。

1. 対象のソースを読むか、実際に機能を操作して、誰がどの画面で何をしたときに表示され、次に何が起きるかを確認する。同じキーを複数箇所で使っているならすべての呼び出し箇所を見る。
2. プレースホルダー `{name}` は呼び出し元までたどり、値の意味・型・単位・実表記を確認する。代表値を入れて読み、助詞・単位の重複・余分な空白が出ないか確かめる。
   - 例: 呼び出し側の値がすでに `"v2027.1.0"` のように `v` を含むなら、翻訳に `v{version}` と書くと表示が `vv2027.1.0` になる。`{count}` が件数なのか語数なのかも値の作られ方から確かめる。
3. まず `locales/dictionary.json` を検索し、同じ概念には既存の `use` を使う。新しい概念なら同じ変更で辞書に登録する。

## 2. ファイルとキーの決まり

| 対象 | ファイル | キー・参照の決まり |
| --- | --- | --- |
| アプリの製品文言・テスト画面でも使う文言 | `locales/<言語>/app.toml` | ドット区切りの階層。設定画面は `settings.<カテゴリ>`。Rust では `i18n::t`・`tf`・`date` で参照 |
| テスト画面（`crates/screens/testing`）だけが使う文言 | `locales/<言語>/testing.toml` | `testing.<画面>` 配下。テスト専用に限定する |
| Web サイトの文言 | `locales/<言語>/web.json` | JSON。Web では `useT(名前空間)` で引き、型は英語の `web.json` から決まる |
| プラグインの文言 | `apps/nyaw/plugins/<name>/locales/<言語>.toml` 等 | プラグイン側の構成に従う |

- `app.toml` と `testing.toml` は読み込み時に 1 つのテーブルへマージされるため、**同じキーを両方に書くとパニックする**。製品機能のキーを `app.toml` に入れつつ「検証用に同じキーも `testing.toml` へ入れる」ことはしない。`testing.toml` に置くのはテスト画面だけが使う別キーのみ。
- ソース言語は英語（`languages.json` の `source`）。すべての言語で英語ソースとキー集合・プレースホルダー名集合を一致させる。実行時に英語へフォールバックしても、整合性テストでは欠落が失敗になる。
- 言語名（`<言語>/language-names.toml`）とキーボード配列名（`<言語>/keyboard-names.toml`）は公開データ（Unicode CLDR・xkeyboard-config）から生成したファイルなので、手で翻訳・編集しない。元データに訳がない項目はアプリ側で英語を表示し、キーも全言語で揃っていなくてよい（整合性テストの対象外）。
- コードに存在しない翻訳キーを参照したままにしない。文言の追加に合わせて呼び出し側の `i18n::t`・`i18n::tf`・`useT` のキーとプレースホルダー名も一致させる（ただし依頼が翻訳ファイルのみの場合はコード変更範囲を勝手に広げず報告する）。
- 言語のコードや国コードを直接比較する分岐をコードに書かない。言語ごとの違いは `languages.json` のメタデータや汎用処理で表現する。

## 3. 言語と国の中立性

- 言語コードは地域ではなく言語・文字体系で決める（`en`、`ja`、`zh-Hans` のように文字体系で分ける。`zh-CN` のような国コードを言語コードにしない）。別名タグの対応は `languages.json` の `aliases` で持つ。
- 国旗は絵文字（U+1F1E6〜U+1F1FF）、画像、アイコンのどれでも言語の表示に使わない。言語名はその言語での自称（`English`、`日本語` など）で示す。
- 国や地域で機能・内容・価格・表示を変えない。IP アドレスで国を判定しない。国固有の祝日・慣用句・比喩・通貨や単位の前提を翻訳に入れない。

## 4. 用語辞書 `locales/dictionary.json` のルール

`dictionary.json` は要素の配列で、1 要素 = 1 概念を表す。

- 同じ意味と訳語なら活用形や画面ごとに項目を増やさない（動詞は原形・辞書形で登録し、ボタンでは「再試行」などの形に使う）。綴りが同じでも品詞・意味・対象によって訳語が変わるときは別項目にし、`note` に対象・結果・対応キーを書く（例: 「ピン留めする」と「固定する」の `Pin`）。
- 各項目のフィールド:
  - `note`: 日本語で意味と採用・回避の理由を書く。原表記を保つ語（`VR`、`SteamVR` 等）は各言語に同じ `use` を登録する。
  - 言語コードごとの項目: `use`（推奨表記）と `partOfSpeech` を全言語分入れる。
  - `partOfSpeech` は次の 16 分類のどれか（`—` は不可）: `Noun`, `Proper noun`, `Pronoun`, `Numeral`, `Verb`, `Auxiliary`, `Adjective`, `Adverb`, `Adposition`, `Determiner`, `Particle`, `Coordinating conjunction`, `Subordinating conjunction`, `Interjection`, `Symbol`, `Other`。
  - `avoid`: 正規表現の配列。**どの文脈でも誤り**で、別の正しい `use` に部分一致しない表記だけ入れる。
  - `avoidInContext`: 別の文脈では正しい語を入れる。**機械検査はされずレビューで判断する**ので、自動で置換・排除したい誤表記とは混ぜない。
  - `except`: 検査から除外するファイルパスの前方一致配列。文書専用の用語には `"except": ["locales/", "apps/"]` などを指定する。
  - `appKey`: 指定した `app.toml` のキーの全言語ラベルと、辞書の各言語 `use` の**完全一致**をテストする。複数の推奨表記（`" / "` 区切り等）や説明を含む `use` には付けない。付ける場合は `app.toml` の値がすべての言語で `use` と完全に同じ文字列になっていることを確認する。

## 5. 文体と言語ごとの注意点

詳細は必ず `locales/GUIDELINES.md` と各言語 `GUIDELINES.md` を読む。以下は頻出の要約。

- 共通: ほどよく落ち着いた語調。堅苦しい敬語・内輪の言い回し・利用者を責める表現を避け、エラーでは原因を決めつけず次の行動を伝える。データ消失などの重要な影響は明記する。「変更（`change`）・保存（`save`）・反映/生效（`take effect`）」を区別する。`tutorial.try` と `tutorial.did` だけはフレンドリーな語調を保つ。
- 日本語（`ja`）: 「です・ます」調（コードコメントの常体とは別）。和文と欧文の間に半角スペースを 1 つ入れ、和文と数字の間（`{count}回` のように差し込み後も含む）と句読点・括弧の内側には入れない。短いラベルには操作名だけを置き、文末に句点を付けない。画面に現れることを「出る」ではなく「表示」と書く。
- 英語（`en`）: British English を使う（`colour`, `behaviour`, `centre`, `minimise` など。例外は `dialog` と他社製品名）。`I` / `we` を避け、見出し・ラベルは Sentence case。短縮形の扱いは既存の辞書エントリ（`Couldn't / Can't` の `avoid` 等）に従う。
- 中国語（`zh-Hans`・`zh-Hant`）: OpenCC 等の機械変換だけで済ませず語義を確認する（`界面` / `介面`、`信息` / `資訊` など）。主語の「你／您」と過剰な「请／請」を省いた動詞中心の文にする。漢字と半角英数字の間には半角スペースを入れ、`%` の前には入れない。引用符は簡体字が `“…”`、繁体字が `「…」` で、句読点や `？` の詳細は各言語ガイドラインに従う。

## 6. 表示言語を追加するときの手順

`languages.json` の `languages` 配列と各リソースが対応するので、次の順に揃える。

1. `locales/languages.json` の `languages` に `{ "code": "<code>", "name": "<自称名>" }` を追加する。`Accept-Language` 等の別名が必要なら `aliases`、アプリで優先するフォントのファミリー名が必要なら `fonts`（優先順の配列）を追加する。既存の `zh-Hans`・`zh-Hant` の書き方を参考にする。
2. `locales/<言語>/app.toml`、`locales/<言語>/testing.toml`、`locales/<言語>/web.json` を作成し、英語ソースと同じキー・プレースホルダーをすべてそろえる。既存言語の TOML 構造（ネストしたテーブル）を崩さない。
3. `locales/<言語>/GUIDELINES.md` をその言語の現地語・文体で書く（共有の `locales/GUIDELINES.md` や `AGENTS.md` は日本語、言語別 Markdown は現地語という決まり）。
4. `docs/<言語>/` も公開対象にするなら、既存言語と同じ相対パス構成と `meta.json` で作る。`docs/GUIDELINES.md` に従い、本文・`meta.json` の `title`・`MEDIA-TODO` の説明をその言語で書く。
5. 言語名とキーボード配列名の表を手で作らず、生成スクリプトを実行し直す:
   - `node locales/language-names.mjs <展開した cldr-localenames-full のディレクトリ> <CLDR のバージョン>`（スクリプト先頭の使い方も確認する）
   - `node locales/keyboard-names.mjs <展開した xkeyboard-config のディレクトリ> <バージョン>`（バージョンは `packages/libpanther/subsystems/keyboard/data` に合わせる。生成元の `rules/` にある `evdev.xml` 等が必要なのでリポジトリ配置を前提に実行する）
   - CLDR / xkeyboard-config の元データがローカルになく実行できない場合は、その旨を未完了項目として明示し、生成物を手書きで偽装しない。
6. Web の文字組み: `apps/web/src/typography.css` に `[lang|="<code>"]` ブロックを追加し、ブロック内の指定の種類（`--font-sans` やプロパティ名の集合）を全言語のブロックと一致させる。`src/i18n/typography.test.ts` がブロックと指定種類の過不足を検査する。Web の欧文先頭は全言語 `helvetica-lt-pro` を基本とする（ファイルの既存ブロックに合わせる）。
7. アプリのフォント: `apps/nyaw/crates/languages/AGENTS.md` と `apps/nyaw/crates/design/AGENTS.md` に従い、`languages.json` の `fonts` と `apps/nyaw/crates/design/fonts/`（＋フォントのライセンス）を対応させる。アプリは `Inter` 等を `fonts` で指定する既存の形を使う。Web 側で中国語などを専用 Web フォント読み込みにしない既存方針は崩さない。
8. 言語選択の解決は `code` と `aliases` のハイフン区切り単位での最長プレフィックス一致（アプリ `Language::from_locale`、Web `src/i18n/config.ts`）で行われ、一致しなければ英語に戻る。`zh` 単独のようなタグを勝手に特定の文字体系へ割り当てない。言語コードの直接分岐をコードに足していないことを確認する。

## 7. 検証コマンドの使い分け

`pnpm run locales:check` は **用語辞書テスト（`src/i18n/dictionary.test.ts`）しか実行しない**。これだけでキーの網羅性が保証されたと判断してはいけない。変更内容に応じて次を実行する。

```bash
# リポジトリルートで: 用語辞書と設定経路の検査
pnpm run locales:check

# リポジトリルートで: Web のキー・プレースホルダー一致・国旗絵文字・日本語の間隔など
pnpm --filter web exec vitest run src/i18n/i18n.test.ts src/i18n/dictionary.test.ts

# 言語の追加や typography.css を変えたとき
pnpm --filter web exec vitest run src/i18n/typography.test.ts

# アプリの app.toml / testing.toml（キー一致・プレースホルダー一致・重複・コード内キー存在・国旗等）
cd apps/nyaw && cargo test -p i18n
```

手元の環境で依存パッケージ未導入などによりテストを実行できない場合は、少なくとも TOML/JSON がパースできることと、全言語のキー集合・`{...}` プレースホルダー集合が英語と一致することをスクリプト等で確認し、正式なテスト未実行である旨を報告に明記する。
