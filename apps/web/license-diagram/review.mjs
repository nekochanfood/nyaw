// 図のレビュー用ページを提供する。生成スクリプト、文面、デザイントークン、ウェブサイトの配色を保存すると、
// 図を再生成してページを更新する。
// 実行: `node license-diagram/review.mjs [ポート]`

import { spawnSync } from "node:child_process";
import { readdirSync, watch } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";

import { STYLES_URL, theme, TOKENS_URL } from "./theme.mjs";

const HERE = new URL("./", import.meta.url);
const OUT = new URL("images/", HERE);
const clients = new Set();
let error = "";

// モジュールの変更を反映させるため、生成は別のプロセスで行う
function build() {
  const result = spawnSync(process.execPath, [fileURLToPath(new URL("build.mjs", HERE))], {
    encoding: "utf8",
  });
  error = result.status === 0 ? "" : result.stderr;
  console.log(error || result.stdout.trimEnd());
}

// ファイル名や生成のエラーを、HTML の文字や属性値として埋め込める形にする
const escapeHtml = (text) => text.replace(/[&<>"']/g, (char) => `&#${char.charCodeAt(0)};`);

// テーマごとの背景色は、ウェブサイトの本文カードの色
function page() {
  const names = error
    ? []
    : readdirSync(OUT)
        .filter((file) => file.endsWith("-light.svg"))
        .map((file) => file.slice(0, -"-light.svg".length));
  const version = Date.now();
  const figures = names
    .map(escapeHtml)
    .map(
      (name) =>
        `<section><h2>${name}</h2>${["light", "dark"]
          .map(
            (mode) =>
              `<figure class="${mode}"><img src="/images/${name}-${mode}.svg?${version}" alt="${name}（${mode}）"></figure>`,
          )
          .join("")}</section>`,
    );
  return `<!doctype html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ライセンスの図（レビュー）</title>
<style>
  :root { color-scheme: light dark; font-family: system-ui, sans-serif; --width: 840px; }
  body { margin: 0; padding: 24px; display: grid; gap: 24px; justify-content: center; }
  section { display: grid; gap: 12px; }
  h2 { margin: 0; font-size: 16px; }
  figure { margin: 0; padding: 16px; width: var(--width); max-width: calc(100vw - 80px); }
  figure.light { background: ${theme("light")("card")}; }
  figure.dark { background: ${theme("dark")("card")}; }
  img { display: block; width: 100%; }
  pre { white-space: pre-wrap; color: #c62828; }
</style>
</head>
<body>
<label>本文の幅 <select id="width"><option value="840px">840px（パソコン）</option><option value="360px">360px（スマートフォン）</option></select></label>
${error ? `<pre>${escapeHtml(error)}</pre>` : figures.join("\n")}
<script>
  const select = document.getElementById("width");
  select.value = sessionStorage.getItem("width") ?? "840px";
  const apply = () => {
    document.documentElement.style.setProperty("--width", select.value);
    sessionStorage.setItem("width", select.value);
  };
  select.addEventListener("change", apply);
  apply();
  new EventSource("/events").addEventListener("message", () => location.reload());
</script>
</body>
</html>`;
}

const server = createServer(async (req, res) => {
  const { pathname } = new URL(req.url, "http://localhost");
  if (pathname === "/") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
    return res.end(page());
  }
  if (pathname === "/events") {
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
    res.write(": connected\n\n");
    clients.add(res);
    return req.on("close", () => clients.delete(res));
  }
  const file = pathname.match(/^\/images\/([\w-]+\.svg)$/)?.[1];
  try {
    if (!file) throw new Error("not found");
    const body = await readFile(new URL(file, OUT));
    res.writeHead(200, { "content-type": "image/svg+xml", "cache-control": "no-store" });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
});

// 保存の途中で何度も通知されるため、少し待ってからまとめて再生成する
let timer;
const changed = () => {
  clearTimeout(timer);
  timer = setTimeout(() => {
    build();
    for (const client of clients) client.write("data: reload\n\n");
  }, 150);
};
watch(HERE, (_, file) => file?.endsWith(".mjs") && file !== "review.mjs" && changed());
watch(
  new URL("../../../locales/", HERE),
  { recursive: true },
  (_, file) => file?.endsWith("license-diagram.json") && changed(),
);
watch(new URL("./", TOKENS_URL), (_, file) => file === "tokens.json" && changed());
watch(new URL("./", STYLES_URL), (_, file) => file === "styles.css" && changed());

build();
server.listen(Number(process.argv[2] ?? 4174), "127.0.0.1", () => {
  console.log(`http://localhost:${server.address().port}/`);
});
