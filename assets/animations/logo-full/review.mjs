// レビュー用のページをホストする。JSON を fetch で読み込むため、ファイルを直接開かずサーバー経由で閲覧する。
// 実行: node assets/animations/logo-full/review.mjs [ポート]
// 開く: http://localhost:4173/animations/logo-full/review.html
// `assets` を丸ごと提供するのは、比較用に `assets/logos` の静止画も読み込むため。

import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "../..");
const TYPES = { ".html": "text/html", ".json": "application/json", ".svg": "image/svg+xml", ".js": "text/javascript", ".webp": "image/webp" };

// `assets` を提供するサーバーを起動する。`handle(req, res)` が `true` を返したリクエストはそちらに委譲する。
// `port` に0を渡すと空いているポートを使用する。起動完了後にサーバーを返す
export function serve(port, handle = () => false) {
  const server = createServer(async (req, res) => {
    if (await handle(req, res)) return;
    const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname));
    const file = join(ROOT, path);
    // `assets` の外は公開しない
    if (!file.startsWith(ROOT)) return void res.writeHead(404).end();
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream", "cache-control": "no-store" });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => resolve(server)));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const server = await serve(Number(process.argv[2] ?? 4173));
  console.log(`http://localhost:${server.address().port}/animations/logo-full/review.html`);
}
