// 「ゲームに転送」とパネル操作の 3D 合成動画を書き出す。
// - wide （1280x720）: public/features/mirroring-forward-{dark,light}.{webm,webp}（ドキュメント用）
// - about（1280x720）: public/about/forward-{dark,light}.{webm,webp}（About ページ用。左右端が切れる 4:5・1:1 枠でも中央に被写体を収める）
// 事前に `cargo run -p studio -- forward` で UI 素材（plates/）を撮影しておき、このスクリプトで Three.js 合成 → ffmpeg エンコードを行う。
//
// 実行（apps/web/ から）:
//   node studio/forward/export.mjs                    # wide / about の両方を dark と light で書き出す
//   node studio/forward/export.mjs --variant panels   # パネルの操作 3 本。1 本だけなら個別の名前を指定する
//   node studio/forward/export.mjs --variant about    # about のみ書き出す
//   node studio/forward/export.mjs dark               # dark のみ書き出す
//   node studio/forward/export.mjs --keyframes        # 検証用に代表フレームのみ書き出す（WebM は作らない）
//   node studio/forward/export.mjs --preview          # 書き出さずにプレビュー用の URL を表示して待機する

import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { createReadStream, existsSync, statSync } from "node:fs";
import { readFile, copyFile, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { Link } from "@phosphor-icons/react/dist/csr/Link";
import { Magnet } from "@phosphor-icons/react/dist/csr/Magnet";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { chromium } from "@playwright/test";

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = resolve(HERE, "../..");
const THREE_BUILD = join(WEB_ROOT, "node_modules/three/build");
const FONTS_DIR = resolve(WEB_ROOT, "../nyaw/crates/design/fonts");
const cuts = ["panel-reattach", "panel-depth", "slider-drag"];
const VARIANTS = {
  ...Object.fromEntries(
    cuts.map((prefix) => [
      prefix,
      { width: 1280, height: 720, outDir: join(WEB_ROOT, "public/features"), prefix },
    ]),
  ),
  wide: {
    width: 1280,
    height: 720,
    outDir: join(WEB_ROOT, "public/features"),
    prefix: "mirroring-forward",
  },
  about: {
    width: 1280,
    height: 720,
    outDir: join(WEB_ROOT, "public/about"),
    prefix: "forward",
  },
};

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
    preview: { type: "boolean", default: false },
    outDir: { type: "string" },
    variant: { type: "string", default: "all" },
  },
});

const variantNames =
  values.variant === "all"
    ? ["wide", "about"]
    : values.variant === "panels"
      ? cuts
      : [values.variant];
for (const name of variantNames) {
  if (!Object.hasOwn(VARIANTS, name)) {
    throw new Error(
      `Unknown variant: ${name} (expected wide, about, all, panels, or ${cuts.join(", ")})`,
    );
  }
}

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

function isInside(root, target) {
  const rel = relative(root, target);
  return rel !== "" && !rel.startsWith("..") && !isAbsolute(rel);
}

// SteamVR の部品をローカルの撮影ページだけに渡す。モデルもテクスチャも公開しない。
async function controllerData() {
  const name = "oculus_quest_plus_controller_right";
  const steam = process.env.STEAMVR_DIR ?? "C:/Program Files (x86)/Steam/steamapps/common/SteamVR";
  const folder = join(steam, "resources/rendermodels", name);
  const { components } = JSON.parse(await readFile(join(folder, name + ".json"), "utf8"));
  const loader = new OBJLoader();
  for (const part of Object.values(components)) {
    if (!part.filename) continue;
    if (!isInside(folder, resolve(folder, part.filename))) throw new Error("Invalid model path");
    const obj = loader.parse(await readFile(join(folder, part.filename), "utf8"));
    if (obj.children.length !== 1) throw new Error("Unexpected mesh: " + part.filename);
    part.geometry = obj.children[0].geometry.toJSON();
  }
  const work = await mkdtemp(join(tmpdir(), "nyaw-shading-"));
  try {
    const out = join(work, "lighting.json");
    const installed = "C:/Program Files/Blender Foundation/Blender 5.1/blender.exe";
    const blender = process.env.BLENDER ?? (existsSync(installed) ? installed : "blender");
    console.log("Reading controller lighting from Blender...");
    await run(blender, [
      "-b",
      resolve(WEB_ROOT, "../../assets/renders/source/ControllerRender.blend"),
      "--python-exit-code",
      "1",
      "-P",
      join(HERE, "controller_lighting.py"),
      "--",
      name,
      join(folder, components.thumbstick.filename),
      out,
    ]);
    const { stickPivot, ...lighting } = JSON.parse(await readFile(out, "utf8"));
    components.thumbstick.motion.pivot = stickPivot;
    const maps = {};
    for (const key of ["color", "normal", "rough", "ao"]) {
      maps[key] =
        "data:image/png;base64," +
        (await readFile(join(folder, name + "_" + key + ".png"), "base64"));
    }
    return JSON.stringify({ components, maps, lighting });
  } finally {
    await rm(work, { recursive: true, force: true });
  }
}

function startServer(controller, controllerToken) {
  return new Promise((resolvePromise) => {
    const server = createServer((req, res) => {
      let pathname;
      try {
        const url = new URL(req.url ?? "/", "http://127.0.0.1");
        pathname = decodeURIComponent(url.pathname);
      } catch {
        res.writeHead(400).end();
        return;
      }
      if (pathname === "/controller.json") {
        if (!controller || req.headers.authorization !== `Bearer ${controllerToken}`) {
          res.writeHead(404, { "Cache-Control": "no-store" }).end();
          return;
        }
        res
          .writeHead(200, { "Content-Type": "application/json", "Cache-Control": "no-store" })
          .end(controller);
        return;
      }
      if (pathname === "/dock-icons.json") {
        const icons = [ArrowSquareOut, Magnet, Link].map((icon) =>
          renderToStaticMarkup(createElement(icon, { size: 48, color: "white" })),
        );
        res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(icons));
        return;
      }
      let root;
      let rel;
      if (pathname.startsWith("/three/")) {
        root = THREE_BUILD;
        rel = pathname.slice("/three/".length);
      } else if (pathname.startsWith("/features/")) {
        root = join(WEB_ROOT, "public/features");
        rel = pathname.slice("/features/".length);
      } else if (pathname.startsWith("/fonts/")) {
        root = FONTS_DIR;
        rel = pathname.slice("/fonts/".length);
      } else {
        root = HERE;
        rel = pathname === "/" ? "index.html" : pathname.slice(1);
      }
      const filePath = resolve(root, rel);
      if (!isInside(root, filePath)) {
        res.writeHead(403).end();
        return;
      }
      let st;
      try {
        st = statSync(filePath);
      } catch {
        res.writeHead(404).end();
        return;
      }
      if (!st.isFile()) {
        res.writeHead(404).end();
        return;
      }
      const stream = createReadStream(filePath);
      res.once("close", () => {
        if (!res.writableFinished) stream.destroy();
      });
      stream.on("error", () => {
        if (!res.headersSent) res.writeHead(500).end();
        else res.destroy();
      });
      stream.once("open", () => {
        res.writeHead(200, {
          "Content-Type": MIME[extname(filePath)] ?? "application/octet-stream",
        });
        stream.pipe(res);
      });
    });
    server.listen(0, "127.0.0.1", () => resolvePromise(server));
  });
}

const needsController = variantNames.some((v) => v === "panel-depth" || v === "panel-reattach");
const controllerToken = needsController ? randomUUID() : "";
const controllerFragment = controllerToken ? `#${controllerToken}` : "";
const server = await startServer(needsController ? await controllerData() : null, controllerToken);
const { port } = server.address();

if (values.preview) {
  for (const variantName of variantNames) {
    for (const theme of themes) {
      console.log(
        `http://127.0.0.1:${port}/index.html?theme=${theme}&variant=${variantName}&preview=1${controllerFragment}`,
      );
    }
  }
  await new Promise((resolvePromise) => {
    process.once("SIGINT", resolvePromise);
    process.once("SIGTERM", resolvePromise);
  });
  server.close();
  process.exit(0);
}

const browser = await chromium.launch({
  headless: true,
  args: ["--use-gl=angle", "--enable-webgl", "--ignore-gpu-blocklist", "--disable-gpu-sandbox"],
});

try {
  for (const variantName of variantNames) {
    const spec = VARIANTS[variantName];
    const outDir = values.outDir ? resolve(values.outDir) : spec.outDir;
    if (!values.keyframes) await mkdir(outDir, { recursive: true });
    for (const theme of themes) {
      const captureDir = join(HERE, "plates", "panel-reattach", theme);
      const capture =
        variantName === "panel-reattach" ? statSync(captureDir, { bigint: true }).ino : null;
      const page = await browser.newPage({
        viewport: { width: spec.width, height: spec.height },
        deviceScaleFactor: 1,
      });
      const pageError = new Promise((_, reject) => {
        page.on("pageerror", reject);
      });
      await Promise.race([
        (async () => {
          await page.goto(
            `http://127.0.0.1:${port}/index.html?theme=${theme}&variant=${variantName}${controllerFragment}`,
            {
              waitUntil: "networkidle",
            },
          );
          await page.waitForFunction(() => Boolean(window.__forward), undefined, {
            timeout: 30_000,
          });
        })(),
        pageError,
      ]);
      if (capture !== null && statSync(captureDir, { bigint: true }).ino !== capture) {
        throw new Error(
          `Panel capture was replaced while loading ${captureDir}. Run export again.`,
        );
      }

      const {
        fps: FPS,
        duration,
        posterTime,
        keyframes,
      } = await page.evaluate(() => {
        const { fps, duration, posterTime, keyframes } = window.__forward;
        return { fps, duration, posterTime, keyframes };
      });
      const TOTAL_FRAMES = Math.round(FPS * duration);
      const POSTER_FRAME = Math.round(FPS * posterTime);
      if (values.keyframes) {
        const kfDir = values.outDir ? resolve(values.outDir) : join(tmpdir(), "forward-keyframes");
        await mkdir(kfDir, { recursive: true });
        const times = keyframes ?? [1.0, 2.1, 3.25, 4.3, 6.4, 9.1, 10.2, 10.85];
        for (const sec of times) {
          await page.evaluate((t) => window.__forward.render(t), sec);
          const buf = await page.screenshot({ type: "png" });
          const name = `${variantName}-${theme}-${sec.toFixed(2)}s.png`;
          await writeFile(join(kfDir, name), buf);
          console.log(`wrote ${join(kfDir, name)}`);
        }
        await page.close();
        continue;
      }

      const work = await mkdtemp(join(tmpdir(), `nyaw-forward-${variantName}-${theme}-`));
      const framesDir = join(work, "frames");
      await mkdir(framesDir);

      try {
        console.log(
          `${variantName}/${theme}: rendering ${TOTAL_FRAMES} frames (${spec.width}x${spec.height}, ${duration}s @ ${FPS} FPS)...`,
        );
        for (let i = 0; i < TOTAL_FRAMES; i++) {
          await page.evaluate((frame) => window.__forward.renderFrame(frame), i);
          const dataUrl = await page.evaluate(() =>
            document.getElementById("stage").toDataURL("image/png"),
          );
          const base64 = dataUrl.slice(dataUrl.indexOf(",") + 1);
          await writeFile(
            join(framesDir, `${String(i).padStart(4, "0")}.png`),
            Buffer.from(base64, "base64"),
          );
          if ((i + 1) % 60 === 0 || i === TOTAL_FRAMES - 1) {
            console.log(`  ${variantName}/${theme}: ${i + 1}/${TOTAL_FRAMES}`);
          }
        }

        const webmTmp = join(work, `${spec.prefix}-${theme}.webm`);
        const posterTmp = join(work, `${spec.prefix}-${theme}.webp`);
        const webmOut = join(outDir, `${spec.prefix}-${theme}.webm`);
        const posterOut = join(outDir, `${spec.prefix}-${theme}.webp`);

        console.log(`${variantName}/${theme}: encoding VP9 WebM...`);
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
          cuts.includes(variantName) ? "4" : "2",
          webmTmp,
        ]);

        console.log(`${variantName}/${theme}: encoding WebP poster (frame ${POSTER_FRAME})...`);
        await run("ffmpeg", [
          "-y",
          "-i",
          join(framesDir, `${String(POSTER_FRAME).padStart(4, "0")}.png`),
          "-c:v",
          "libwebp",
          "-lossless",
          "1",
          "-quality",
          "90",
          posterTmp,
        ]);

        // 出力は git で管理しているので、コピーの途中で失敗しても git か再実行で戻せる
        await copyFile(webmTmp, webmOut);
        await copyFile(posterTmp, posterOut);

        console.log(`wrote ${webmOut}`);
        console.log(`wrote ${posterOut}`);
      } finally {
        await rm(work, { recursive: true, force: true });
      }
      await page.close();
    }
  }
} finally {
  await browser.close();
  server.close();
}
