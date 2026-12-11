// 「ゲームに転送」の 3D 合成動画を書き出す。
// - wide （1280x720）: public/features/mirroring-forward-{dark,light}.{webm,webp}（ドキュメント用）
// - about（1280x720）: public/about/forward-{dark,light}.{webm,webp}（About ページ用。左右端が切れる 4:5・1:1 枠でも中央に被写体を収める）
// 事前に `cargo run -p studio -- forward` で UI 素材（plates/）を撮影しておき、このスクリプトで Three.js 合成 → ffmpeg エンコードを行う。
//
// 実行（apps/web/ から）:
//   node studio/forward/export.mjs                    # wide / about の両方を dark と light で書き出す
//   node studio/forward/export.mjs --variant about    # about のみ書き出す
//   node studio/forward/export.mjs dark               # dark のみ書き出す
//   node studio/forward/export.mjs --keyframes        # 検証用に代表フレームのみ書き出す（WebM は作らない）
//   node studio/forward/export.mjs --preview          # 書き出さずにプレビュー用の URL を表示して待機する

import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream, existsSync, statSync } from "node:fs";
import { copyFile, lstat, mkdir, mkdtemp, realpath, rename, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { connect, createServer as createNetServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, extname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

import { chromium } from "@playwright/test";

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB_ROOT = resolve(HERE, "../..");
const THREE_BUILD = join(WEB_ROOT, "node_modules/three/build");
const FONTS_DIR = resolve(WEB_ROOT, "../nyaw/crates/design/fonts");
const VARIANTS = {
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
    preview: { type: "boolean", default: false },
    outDir: { type: "string" },
    variant: { type: "string", default: "all" },
  },
});

const variantNames = values.variant === "all" ? Object.keys(VARIANTS) : [values.variant];
for (const name of variantNames) {
  if (!Object.hasOwn(VARIANTS, name)) {
    throw new Error(`Unknown variant: ${name} (expected wide, about, or all)`);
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

function startServer() {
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
      let root;
      let rel;
      if (pathname.startsWith("/three/")) {
        root = THREE_BUILD;
        rel = pathname.slice("/three/".length);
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

function getThemeLockEndpoint(outDir, prefix, theme) {
  const key = createHash("sha256")
    .update(`${resolve(outDir)}:${prefix}:${theme}`)
    .digest("hex")
    .slice(0, 24);
  if (process.platform === "win32") return `\\\\.\\pipe\\nyaw-forward-${key}`;
  if (process.platform === "linux") return `\0nyaw-forward-${key}`;
  return join(outDir, `.${prefix}-${theme}.sock`);
}

function listenEndpoint(server, endpoint) {
  return new Promise((resolveListen, rejectListen) => {
    const onError = (err) => {
      server.off("listening", onListening);
      rejectListen(err);
    };
    const onListening = () => {
      server.off("error", onError);
      resolveListen();
    };
    server.once("error", onError);
    server.once("listening", onListening);
    server.listen(endpoint);
  });
}

function isSocketDead(endpoint) {
  return new Promise((resolveDead) => {
    const client = connect(endpoint);
    const finish = (dead) => {
      client.destroy();
      resolveDead(dead);
    };
    client.once("connect", () => finish(false));
    client.once("error", (err) => finish(err.code === "ECONNREFUSED" || err.code === "ENOENT"));
  });
}

// 同一テーマ・種別への同時書き出しが公開ファイルやロールバック用ファイルを壊さないよう排他制御する
async function withThemeLock(outDir, prefix, theme, fn) {
  const endpoint = getThemeLockEndpoint(outDir, prefix, theme);
  const usesSocketFile = process.platform !== "win32" && process.platform !== "linux";
  const deadline = Date.now() + 30_000;
  const server = createNetServer();
  while (true) {
    try {
      await listenEndpoint(server, endpoint);
      break;
    } catch (err) {
      if (err.code !== "EADDRINUSE" || Date.now() >= deadline) {
        server.close();
        throw err;
      }
      if (usesSocketFile && (await isSocketDead(endpoint))) {
        await rm(endpoint, { force: true }).catch(() => {});
        continue;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
  }
  try {
    return await fn();
  } finally {
    await new Promise((resolveClose) => server.close(() => resolveClose()));
  }
}

const server = await startServer();
const { port } = server.address();

if (values.preview) {
  for (const variantName of variantNames) {
    for (const theme of themes) {
      console.log(
        `http://127.0.0.1:${port}/index.html?theme=${theme}&variant=${variantName}&preview=1`,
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
    let outDir = values.outDir ? resolve(values.outDir) : spec.outDir;
    if (!values.keyframes) {
      await mkdir(outDir, { recursive: true });
      outDir = await realpath(outDir);
    }
    for (const theme of themes) {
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
            `http://127.0.0.1:${port}/index.html?theme=${theme}&variant=${variantName}`,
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

      if (values.keyframes) {
        const kfDir = values.outDir ? resolve(values.outDir) : join(tmpdir(), "forward-keyframes");
        await mkdir(kfDir, { recursive: true });
        const times = [1.0, 2.1, 3.25, 4.3, 6.4, 9.1, 10.2, 10.85];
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
          `${variantName}/${theme}: rendering ${TOTAL_FRAMES} frames (${spec.width}x${spec.height}, ${DURATION}s @ ${FPS} FPS)...`,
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
          "2",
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

        const webmStage = join(outDir, `.${spec.prefix}-${theme}.webm.${process.pid}.tmp`);
        const posterStage = join(outDir, `.${spec.prefix}-${theme}.webp.${process.pid}.tmp`);
        const webmBak = join(outDir, `.${spec.prefix}-${theme}.webm.bak`);
        const publishMarker = join(outDir, `.${spec.prefix}-${theme}.publishing`);
        await withThemeLock(outDir, spec.prefix, theme, async () => {
          // 前回の公開が途中で終了していた場合、退避済みの旧 WebM を復元して WebM/WebP の組を揃える
          let hasMarker = false;
          try {
            await lstat(publishMarker);
            hasMarker = true;
          } catch {
            hasMarker = false;
          }
          if (hasMarker) {
            let hasBak = false;
            try {
              hasBak = (await lstat(webmBak)).isFile();
            } catch {
              hasBak = false;
            }
            if (hasBak) {
              await rename(webmBak, webmOut);
            } else {
              await rm(webmOut, { force: true }).catch(() => {});
            }
            await rm(publishMarker, { force: true });
          }

          const inspectOutput = async (targetPath) => {
            try {
              const st = await lstat(targetPath);
              if (st.isSymbolicLink()) {
                throw new Error(`Refusing to overwrite symlink output: ${targetPath}`);
              }
              if (st.isDirectory()) {
                throw new Error(`Output path is a directory: ${targetPath}`);
              }
              return st.isFile();
            } catch (err) {
              if (err.code === "ENOENT") return false;
              throw err;
            }
          };
          const hadWebm = await inspectOutput(webmOut);
          await inspectOutput(posterOut);

          try {
            await copyFile(webmTmp, webmStage);
            await copyFile(posterTmp, posterStage);
            if (hadWebm) await copyFile(webmOut, webmBak);
            await writeFile(publishMarker, `${process.pid}\n`);
            try {
              await rename(webmStage, webmOut);
              await rename(posterStage, posterOut);
              await rm(publishMarker, { force: true });
            } catch (err) {
              if (hadWebm) {
                try {
                  await rename(webmBak, webmOut);
                } catch (restoreErr) {
                  throw new Error(
                    `Failed to publish poster (${err.message}); rollback of ${webmOut} from ${webmBak} also failed (${restoreErr.message})`,
                  );
                }
              } else {
                await rm(webmOut, { force: true }).catch(() => {});
              }
              await rm(publishMarker, { force: true }).catch(() => {});
              throw err;
            }
            await rm(webmBak, { force: true }).catch(() => {});
          } finally {
            await rm(webmStage, { force: true }).catch(() => {});
            await rm(posterStage, { force: true }).catch(() => {});
          }
        });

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
