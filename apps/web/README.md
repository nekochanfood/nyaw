# nyaw ウェブサイト（`apps/web`）

nyaw の公式ウェブサイトおよびドキュメントサイトです。TanStack Start（React）で構築し、Cloudflare Workers 上で動作します。スタイリングには Tailwind CSS、UI コンポーネントには Base UI（`@base-ui/react`）、ドキュメント基盤には Fumadocs を使用しています。

リポジトリ全体の開発方針は、ルートの [`CONTRIBUTING.md`](../../CONTRIBUTING.md) を参照してください。

## ディレクトリと共有資産の構成

ウェブサイトは、このディレクトリ内のコードとリポジトリルートの共有資産を組み合わせて動作します。

| 場所 | 内容 |
|---|---|
| `src/` | ルーティング、レイアウト、ランディング・概要・ダウンロード各ページの実装、Fumadocs 連携、単体テスト（`*.test.ts`）です。 |
| `e2e/` | Playwright による E2E テストです。 |
| `studio/` | アプリの UI スクリーンショットや動画を自動撮影する `cargo studio` 用の台本（`*.toml`）です。 |
| `../../docs/` | 利用者向け・開発者向けのドキュメント本文（言語別の MDX）です。執筆ルールは [`docs/GUIDELINES.md`](../../docs/GUIDELINES.md) を参照してください。 |
| `../../locales/` | ウェブサイトとアプリで共有する翻訳ファイルおよび用語辞書（`dictionary.json`）です。規約は [`locales/GUIDELINES.md`](../../locales/GUIDELINES.md) を参照してください。 |
| `../../assets/`、`../nyaw/crates/design/` | ロゴ・アイコン、およびカラーやアニメーション時間のデザイントークン・等幅フォントの共有データです。複製をコミットせず、直接参照またはビルド時生成（`scripts/tokens.mjs`）で読み込みます。 |

## セットアップとコマンド

依存パッケージの取得はリポジトリのルートで `pnpm install` を実行します。各開発コマンドはこのディレクトリ（`apps/web/`）で実行するか、ルートから `pnpm --filter web <コマンド>` で実行します。

| コマンド | 内容 |
|---|---|
| `pnpm dev` | デザイントークンを生成し、ローカル開発サーバーを起動します。 |
| `pnpm build` / `pnpm preview` | 本番ビルドの作成と、ローカルでの動作確認を行います。 |
| `pnpm fmt` / `pnpm fmt:check` | `oxfmt` によるコード整形と、その検査を実行します。 |
| `pnpm lint` | `oxlint` による静的解析を実行します。 |
| `pnpm typecheck` | TypeScript の型検査を実行します。 |
| `pnpm test` | Vitest による単体テスト（用語辞書、ドキュメントのリンク・表記規則・`<Env>` タグ整合性の検査を含む）を実行します。 |
| `pnpm e2e` | ビルドしたサイトを配信し、Playwright で E2E テストを実行します（初回のみ `pnpm exec playwright install chromium firefox webkit` が必要です）。 |

## 開発時の主な規約

- **サイト内リンク**: ホバーやフォーカス時の先読みを有効にし、ページ全体の再読み込みを避けるため、サイト内ページへの移動には素の `<a>` ではなくルーターの `<Link>`（または `ButtonLink`）を使用します。
- **画像と動画の形式**: `public/` に配置するラスター画像は WebP（UI 画像は可逆 WebP）、動画は WebM（VP9）に統一しており、PNG、JPEG、GIF、MP4 は配置しません（SVG は使用可能です。`src/media.test.ts` が検査します）。
- **アプリ UI 素材の撮影**: ドキュメントや紹介ページに掲載する nyaw の画面画像・動画は手作業で作成せず、`studio/*.toml` の台本を使って `apps/nyaw/` から `cargo studio` で撮影します。
- **多言語対応**: 対応言語の一覧はルートの `locales/languages.json` で一元管理し、コード内に言語一覧をハードコードしません。文言やドキュメントを更新した際は `pnpm test` で辞書・表記検査を通過させてください。
- **モーション配慮**: アニメーションを追加・変更する際は、OS やブラウザの「視差効果を減らす（`prefers-reduced-motion`）」設定時に動きを抑制する実装を維持してください。

## ライセンス

`apps/web/` のソースコードは [MPL-2.0](LICENSE) で提供されています。名称「nyaw」やロゴ・アニメーションなどのブランド資産には [`LICENSE-BRAND`](../../LICENSE-BRAND) が適用されます。
