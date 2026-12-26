// scripts/check-comments.mjs の単体テスト。

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

import {
  checkComments,
  extractComments,
  isTargetFile,
  loadDictionary,
  parseGitDiffAddedLines,
  validateDictionary,
} from "./check-comments.mjs";

const ROOT = resolve(fileURLToPath(new URL("..", import.meta.url)));

describe("comment-dictionary.json の検証", () => {
  it("辞書スキーマ・正規表現・自己衝突に問題がない", () => {
    const { data, compiled } = loadDictionary();
    assert.ok(data.entries.length > 0);
    assert.ok(compiled.length > 0);
  });

  it("重複する use と自己衝突を検出する", () => {
    const bad = {
      entries: [
        { category: "test", use: "コントローラー", note: "テスト", avoid: ["コントローラ(?!ー)"] },
        { category: "test", use: "コントローラー", note: "重複" },
        { category: "test", use: "コントローラ", note: "自己衝突" },
      ],
    };
    const errs = validateDictionary(bad);
    assert.ok(errs.some((e) => e.includes("重複")));
    assert.ok(errs.some((e) => e.includes("自己衝突")));
  });
});

describe("コメント抽出", () => {
  it("Rust の文字列・生文字列・ネストブロックコメントを正しく扱う", () => {
    const src = [
      'const URL: &str = "https://example.com // 配信";',
      'const RAW: &str = r#"// 配信 ではない"#;',
      "/// コントローラーの初期化",
      "/* 外側 /* 内側 */",
      " * 2行目のコメント",
      " */",
      "fn main() {} // 行末コメント",
    ].join("\n");
    const comments = extractComments("apps/nyaw/src/main.rs", src);
    assert.deepEqual(comments, [
      { line: 3, text: "コントローラーの初期化" },
      { line: 4, text: "外側 /* 内側 */" },
      { line: 5, text: "2行目のコメント" },
      { line: 7, text: "行末コメント" },
    ]);
  });

  it("TypeScript の正規表現リテラルと文字列リテラルを誤検出しない", () => {
    const src = [
      'const s = "http://example.com";',
      "const re = /https?:\\/\\/foo/;",
      "// ポインターの座標を計算する",
      "/* ブロックコメント */",
    ].join("\n");
    const comments = extractComments("apps/web/src/test.ts", src);
    assert.deepEqual(comments, [
      { line: 3, text: "ポインターの座標を計算する" },
      { line: 4, text: "ブロックコメント" },
    ]);
  });

  it("Luau の文字列内で改行をエスケープしてもコメントの行番号を保つ", () => {
    const src = ['local s = "a\\', 'b"', '-- 説明'].join("\n");
    assert.deepEqual(extractComments("test.luau", src), [{ line: 3, text: "説明" }]);
  });

  it("Luau の行コメントとブロックコメントを抽出する", () => {
    const src = [
      'local s = "-- 配信"',
      "-- プラグインの初期化",
      "--[[",
      "複数行コメント",
      "]]",
    ].join("\n");
    const comments = extractComments("apps/nyaw/plugins/test.luau", src);
    assert.deepEqual(comments, [
      { line: 2, text: "プラグインの初期化" },
      { line: 4, text: "複数行コメント" },
    ]);
  });

  it("シェルスクリプトのシェバンを除外しコメントのみ抽出する", () => {
    const src = [
      "#!/usr/bin/env bash",
      'echo "# 配信ではない"',
      "# ビルド確認",
    ].join("\n");
    const comments = extractComments(".github/scripts/test.sh", src);
    assert.deepEqual(comments, [{ line: 3, text: "ビルド確認" }]);
  });
});

describe("用語およびスペース規則の検査", () => {
  const { compiled } = loadDictionary();

  it("禁止語と長音抜けを検出し、バッククォート内識別子は無視する", () => {
    const comments = [
      { line: 1, text: "コントローラで配信を操作し、絵を画素へ読み戻す" },
      { line: 2, text: "コントローラーでミラーリングを操作し、画像をピクセルへリードバックする" },
      { line: 3, text: "`gpui` クレートの `novr` で `true` を返す" },
    ];
    const issues = checkComments("apps/nyaw/src/lib.rs", comments, compiled);
    assert.ok(issues.some((i) => i.line === 1 && i.expected === "コントローラー"));
    assert.ok(issues.some((i) => i.line === 1 && i.expected === "ミラーリング"));
    assert.ok(issues.some((i) => i.line === 1 && i.expected === "画像"));
    assert.ok(issues.some((i) => i.line === 1 && i.expected === "ピクセル"));
    assert.ok(issues.some((i) => i.line === 1 && i.expected === "リードバック"));
    assert.equal(issues.filter((i) => i.line === 2).length, 0);
    assert.equal(issues.filter((i) => i.line === 3).length, 0);
  });

  it("except に一致するパスでは該当ルールを除外する", () => {
    const comments = [{ line: 1, text: "配信を開始する" }];
    const issuesObs = checkComments("apps/nyaw/plugins/examples/obs/init.luau", comments, compiled);
    const issuesOther = checkComments("apps/nyaw/src/lib.rs", comments, compiled);
    assert.equal(issuesObs.length, 0);
    assert.equal(issuesOther.length, 1);
  });

  it("和欧文間スペースと和数間スペースを正しく判定する", () => {
    const comments = [
      { line: 1, text: "2 回押して切り替える" },
      { line: 2, text: "VR空間で表示する" },
      { line: 3, text: "2回押して VR 空間で16px の幅と3D 空間を使う（x86_64、Apache-2.0）" },
      { line: 4, text: "1. 最初の項目を確認する" },
    ];
    const issues = checkComments("apps/nyaw/src/lib.rs", comments, compiled);
    assert.equal(issues.filter((i) => i.line === 1 && i.kind === "spacing_number").length, 1);
    assert.equal(issues.filter((i) => i.line === 2 && i.kind === "spacing_latin").length, 1);
    assert.equal(issues.filter((i) => i.line === 3).length, 0);
    assert.equal(issues.filter((i) => i.line === 4).length, 0);
  });

  it("対象外パス（vendor と生成ファイル）を除外する", () => {
    assert.equal(isTargetFile("packages/libpanther/vendor/gpui/src/lib.rs"), false);
    assert.equal(isTargetFile("apps/web/src/routeTree.gen.ts"), false);
    assert.equal(isTargetFile("apps/nyaw/src/main.rs"), true);
  });

  it("git diff の追加・変更行番号を正しく解析する", () => {
    const diff = [
      "diff --git a/apps/nyaw/src/main.rs b/apps/nyaw/src/main.rs",
      "--- a/apps/nyaw/src/main.rs",
      "+++ b/apps/nyaw/src/main.rs",
      "@@ -10,0 +11,3 @@",
      "+// line 11",
      "+// line 12",
      "+// line 13",
      "@@ -20 +23 @@",
      "+// line 23",
    ].join("\n");
    const map = parseGitDiffAddedLines(diff);
    assert.deepEqual([...map.get("apps/nyaw/src/main.rs")], [11, 12, 13, 23]);
  });

  it("チェッカー自身のファイルが辞書と表記ルールに違反していない", () => {
    for (const rel of ["scripts/check-comments.mjs", "scripts/check-comments.test.mjs"]) {
      const content = readFileSync(resolve(ROOT, rel), "utf8");
      const comments = extractComments(rel, content);
      const issues = checkComments(rel, comments, compiled);
      assert.deepEqual(issues, [], `${rel} にコメント規約違反がある`);
    }
  });
});
