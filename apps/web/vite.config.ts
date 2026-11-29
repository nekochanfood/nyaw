import { cloudflare } from "@cloudflare/vite-plugin";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import react from "@vitejs/plugin-react";
import { fumadocsMdx } from "fumadocs-mdx/vite";
import { defineConfig } from "vite";

import { alias } from "./alias.ts";

export default defineConfig({
  resolve: { alias },
  plugins: [
    // MDX とコレクションの定義（fumadocs-mdx/macro）を変換する。ほかのプラグインより先に処理する
    fumadocsMdx({ index: false }),
    cloudflare({ viteEnvironment: { name: "ssr" } }),
    tailwindcss(),
    tanstackStart(),
    react(),
  ],
});
