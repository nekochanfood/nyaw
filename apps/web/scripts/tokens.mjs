// アプリのデザイントークンから、角丸（tokens.json）と時間（durations.json）を src/tokens.css に書き出す。
// 色は書き出さない（標準のテーマの色は、tokens.json の値を styles.css に写して持つ）。
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

export function tokensCss({ radius, "duration-ms": durations }) {
  return [
    "/* scripts/tokens.mjs が生成する。編集しない。 */",
    ":root {",
    ...Object.entries(durations).map(([name, ms]) => `  --duration-${name}: ${ms}ms;`),
    "}",
    "",
    "@theme inline {",
    // 角の形がスーパーエリプスのときは、styles.css の --corner-scale で半径を広げる（full は真円のまま）
    ...Object.entries(radius).map(([name, px]) =>
      name === "full"
        ? `  --radius-${name}: ${px}px;`
        : `  --radius-${name}: calc(${px}px * var(--corner-scale, 1));`,
    ),
    "}",
    "",
  ].join("\n");
}

const sources = [
  "apps/nyaw/crates/design/tokens.json",
  "packages/libpanther/foundation/animation/durations.json",
];

export function readTokens() {
  const read = (path) =>
    JSON.parse(readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8"));
  return Object.assign({}, ...sources.map(read));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  writeFileSync(new URL("../src/tokens.css", import.meta.url), tokensCss(readTokens()));
}
