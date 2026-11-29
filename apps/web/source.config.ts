import { defineConfig } from "fumadocs-mdx/config";

// MDX 全体の設定。コレクションの定義は src/docs/collection.ts に置く
export default defineConfig({
  mdxOptions: {
    // コードの配色は、ページと同じ Catppuccin にする。どちらを使うかは styles.css がテーマで選ぶ
    rehypeCodeOptions: { themes: { light: "catppuccin-latte", dark: "catppuccin-frappe" } },
  },
});
