import { fumadocsMdx } from "fumadocs-mdx/vite";
import { defineConfig } from "vitest/config";

import { alias } from "./alias.ts";

// vite.config.ts（Cloudflare と TanStack Start のプラグイン）はテストに使わない。ドキュメントのコレクションを
// 読み込むテストがあるので、fumadocs-mdx のプラグインは使う
export default defineConfig({
  resolve: { alias },
  plugins: [fumadocsMdx({ index: false })],
  test: {
    include: ["scripts/**/*.test.mjs", "src/**/*.test.{ts,tsx}"],
    coverage: {
      // テストが読み込まないファイルも数える
      include: ["scripts/**/*.mjs", "src/**/*.{ts,tsx}"],
      exclude: ["src/routeTree.gen.ts", "**/*.test.*"],
      // 表はログに出し、同じ内容を coverage/coverage.txt に書く（CI が実行の概要に載せる）
      reporter: ["text", ["text", { file: "coverage.txt" }]],
    },
  },
});
