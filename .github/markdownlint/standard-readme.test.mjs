// standard-readme.mjs の判定の確認。`pnpm run readme:test`
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import rule from "./standard-readme.mjs";

const { description } = JSON.parse(readFileSync(new URL("../../package.json", import.meta.url), "utf8"));

const valid = `<h1 align="center">
  <img src="logo.webp" alt="nyaw">
</h1>

<p align="center">${description}</p>

## 目次

-   [インストール](#インストール)
-   [使い方](#使い方)
-   [VR ランタイム](#vr-ランタイム)
-   [コントリビューション](#コントリビューション)
-   [ライセンス](#ライセンス)

## インストール

\`\`\`sh
## コードの中の行は見出しにしない
\`\`\`

## 使い方

### コマンドライン

\`\`\`sh
nyaw
\`\`\`

## VR ランタイム

## コントリビューション

## ライセンス

GPL-3.0-or-later © 2026 nekochanfood
`;

// markdownlint-cli2 と同じく、ファイル名は絶対パスで渡す
const path = (file) => fileURLToPath(new URL(`../../${file}`, import.meta.url));

function errors(text, name = path("README.md")) {
  const found = [];
  rule.function({ name, lines: text.split("\n") }, (error) => found.push(error.detail));
  return found;
}

/** `valid` の `from` を `to` に置き換えると、`expected` を含む指摘が出る。 */
function rejects(from, to, expected) {
  assert.ok(valid.includes(from), from);
  const found = errors(valid.replace(from, to));
  assert.ok(
    found.some((detail) => detail.includes(expected)),
    `${expected}: ${JSON.stringify(found)}`,
  );
}

test("仕様に従う README は指摘しない", () => assert.deepEqual(errors(valid), []));
test("ルート以外の README は対象にしない", () => assert.deepEqual(errors("# x", path("docs/README.md")), []));
test("相対パスで渡されたルートの README も対象にする", () => assert.notDeepEqual(errors("# x", "README.md"), []));
test("ロゴの代替テキスト", () => rejects('alt="nyaw"', 'alt="logo"', "題名"));
test("題名がない", () => rejects('<h1 align="center">', '<div align="center">', "題名"));
test("文字の題名", () => assert.deepEqual(errors(valid.replace(/^<h1[\s\S]*?<\/h1>/, "# nyaw")), []));
test("バナー", () => rejects('src="logo.webp"', 'src="https://example.com/logo.webp"', "バナー"));
test("短い説明の一致", () => rejects(`>${description}</p>`, ">別の説明</p>", "package.json"));
test("短い説明の長さ", () => rejects(`>${description}</p>`, `>${"あ".repeat(120)}</p>`, "120 文字未満"));
test("短い説明がない", () => rejects(`<p align="center">${description}</p>\n`, "", "短い説明を"));
test("目次のリンク", () => rejects("-   [使い方](#使い方)\n", "", "目次に「使い方」"));
test("長い README の目次", () => {
  const long = valid.replace(/## 目次[\s\S]*?(?=## インストール)/, "") + "\n".repeat(100);
  assert.ok(errors(long).some((detail) => detail.includes("目次")));
});
test("追加の節の位置", () =>
  rejects("## インストール", "## 主な機能\n\n## インストール", "「インストール」は「主な機能」より前"));
test("ライセンスは最後", () => rejects("GPL-3.0-or-later ©", "## 付録\n\nGPL-3.0-or-later ©", "「付録」は"));
test("必須の節", () => rejects("## コントリビューション\n", "", "必須の節"));
test("インストールのコード", () =>
  rejects("```sh\n## コードの中の行は見出しにしない\n```", "", "コードブロック"));
test("コマンドラインの節", () => rejects("### コマンドライン", "### CLI", "コマンドライン"));
test("SPDX の識別子", () => rejects("GPL-3.0-or-later ©", "GPL ©", "SPDX"));
test("著作権者", () => rejects("© 2026 nekochanfood", "", "著作権者"));
