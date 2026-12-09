// 「ゲームに転送」セクションの 3D 合成動画（public/features/mirroring-forward-{dark,light}.{webm,webp}）を書き出す。
// 事前に `cargo run -p studio -- forward` で UI 素材（plates/）を撮影しておき、このスクリプトで Three.js 合成 → ffmpeg エンコードを行う。
//
// 実行（apps/web/ から）:
//   node studio/forward/export.mjs              # dark と light の両方を書き出す
//   node studio/forward/export.mjs dark         # dark のみ書き出す
//   node studio/forward/export.mjs --keyframes  # 検証用に代表フレームのみ書き出す（WebM は作らない）

import { spawn } from "node:child_process";
import { createReadStream, existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

import { chromium } from "@playwright/test";

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = resolve(HERE, "../..");
const THREE_BUILD = join(WEB_ROOT, "node_modules/three/build");
const FONTS_DIR = resolve(WEB_ROOT, "../nyaw/crates/design/fonts");
const OUT_DIR = join(WEB_ROOT, "public/features");

const WIDTH = 1280;
const HEIGHT = 720;
const FPS = 60;
const DURATION = 13.0;
const POSTER_TIME = 3.25;
const TOTAL_FRAMES = Math.round(DURATION * FPS);
const POSTER_FRAME = Math.round(POSTER_TIME * FPS);

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".webp": "image/webp",
  ".png": "image/png",
  ".ttf": "font/ttf",
};

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    keyframes: { type: "boolean", default: false },
    outDir: { type: "string" },
  },
});

const themes = positionals.length > 0 ? positionals : ["dark", "light"];
for (const theme of themes) {
  if (theme !== "dark" && theme !== "light") {
    throw new Error(`Unknown theme: ${theme} (expected dark or light)`);
  }
  const plateDir = join(HERE, "plates", theme);
  if (!existsSync(join(plateDir, "scene.json"))) {
    throw new Error(
      `Missing studio plates in ${plateDir}. Run "cargo run -p studio -- forward" in apps/nyaw/ first.`,
    );
  }
}

function run(command, args) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(command, args, { stdio: ["ignore", "ignore", "pipe"] });
    let stderr = "";
    child.stderr.on("data", (chunk) => (stderr = (stderr + chunk).slice(-4000)));
    child.on("error", reject);
    child.on("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error(`${command} exited with code ${code}\n${stderr}`)),
    );
  });
}

function startServer() {
  return new Promise((resolvePromise) => {
    const server = createServer((req, res) => {
      const url = new URL(req.url ?? "/", "http://127.0.0.1");
      const pathname = decodeURIComponent(url.pathname);
      let filePath;
      if (pathname.startsWith("/three/")) {
        filePath = resolve(THREE_BUILD, pathname.slice("/three/".length));
        if (!filePath.startsWith(THREE_BUILD)) {
          res.writeHead(403).end();
          return;
        }
      } else if (pathname.startsWith("/fonts/")) {
        filePath = resolve(FONTS_DIR, pathname.slice("/fonts/".length));
        if (!filePath.startsWith(FONTS_DIR)) {
          res.writeHead(403).end();
          return;
        }
      } else {
        const rel = pathname === "/" ? "index.html" : pathname.slice(1);
        filePath = resolve(HERE, rel);
        if (!filePath.startsWith(HERE)) {
          res.writeHead(403).end();
          return;
        }
      }
      if (!existsSync(filePath)) {
        res.writeHead(404).end();
        return;
      }
      res.writeHead(200, { "Content-Type": MIME[extname(filePath)] ?? "application/octet-stream" });
      createReadStream(filePath).pipe(res);
    });
    server.listen(0, "127.0.0.1", () => resolvePromise(server));
  });
}

const server = await startServer();
const { port } = server.address();
const browser = await chromium.launch({
  headless: true,
  args: ["--use-gl=angle", "--enable-webgl", "--ignore-gpu-blocklist", "--disable-gpu-sandbox"],
});

try {
  await mkdir(OUT_DIR, { recursive: true });
  for (const theme of themes) {
    const page = await browser.newPage({
      viewport: { width: WIDTH, height: HEIGHT },
      deviceScaleFactor: 1,
    });
    page.on("pageerror", (err) => {
      throw err;
    });
    await page.goto(`http://127.0.0.1:${port}/index.html?theme=${theme}`, {
      waitUntil: "networkidle",
    });
    await page.waitForFunction(() => Boolean(window.__forward));

    if (values.keyframes) {
      const kfDir = values.outDir ? resolve(values.outDir) : join(tmpdir(), "forward-keyframes");
      await mkdir(kfDir, { recursive: true });
      const times = [9.1, 10.85, 11.45];
      for (const sec of times) {
        await page.evaluate((t) => window.__forward.render(t), sec);
        const buf = await page.screenshot({ type: "png" });
        const name = `${theme}-${sec.toFixed(2)}s.png`;
        await writeFile(join(kfDir, name), buf);
        console.log(`wrote ${join(kfDir, name)}`);
      }
      await page.close();
      continue;
    }

    const work = await mkdtemp(join(tmpdir(), `nyaw-forward-${theme}-`));
    const framesDir = join(work, "frames");
    await mkdir(framesDir);

    try {
      console.log(`${theme}: rendering ${TOTAL_FRAMES} frames (${DURATION}s @ ${FPS} FPS)...`);
      for (let i = 0; i < TOTAL_FRAMES; i++) {
        const t = i / FPS;
        await page.evaluate((sec) => window.__forward.render(sec), t);
        const dataUrl = await page.evaluate(() =>
          document.getElementById("stage").toDataURL("image/png"),
        );
        const base64 = dataUrl.slice(dataUrl.indexOf(",") + 1);
        await writeFile(
          join(framesDir, `${String(i).padStart(4, "0")}.png`),
          Buffer.from(base64, "base64"),
        );
        if ((i + 1) % 60 === 0 || i === TOTAL_FRAMES - 1) {
          console.log(`  ${theme}: ${i + 1}/${TOTAL_FRAMES}`);
        }
      }

      const webmOut = join(OUT_DIR, `mirroring-forward-${theme}.webm`);
      const posterOut = join(OUT_DIR, `mirroring-forward-${theme}.webp`);

      console.log(`${theme}: encoding VP9 WebM...`);
      await run("ffmpeg", [
        "-y",
        "-framerate",
        String(FPS),
        "-i",
        join(framesDir, "%04d.png"),
        "-c:v",
        "libvpx-vp9",
        "-crf",
        "28",
        "-b:v",
        "0",
        "-pix_fmt",
        "yuv420p",
        "-row-mt",
        "1",
        "-deadline",
        "good",
        "-cpu-used",
        "2",
        webmOut,
      ]);

      console.log(`${theme}: encoding WebP poster (frame ${POSTER_FRAME})...`);
      await run("ffmpeg", [
        "-y",
        "-i",
        join(framesDir, `${String(POSTER_FRAME).padStart(4, "0")}.png`),
        "-c:v",
        "libwebp",
        "-quality",
        "90",
        posterOut,
      ]);

      console.log(`wrote ${webmOut}`);
      console.log(`wrote ${posterOut}`);
    } finally {
      await rm(work, { recursive: true, force: true });
    }
    await page.close();
  }
} finally {
  await browser.close();
  server.close();
}
