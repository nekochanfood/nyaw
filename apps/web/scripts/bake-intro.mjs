// `apps/web` で `node scripts/bake-intro.mjs` を実行する。Chrome と `ffmpeg` が必要。
// 描画が重くなる90フレーム（`src/layout/bakedIntro.ts` の `FIRST_FRAME`）からイントロの最終フレームまでを透過・可逆でまとめる。
import { chromium } from "@playwright/test";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const data = require("../../../assets/animations/logo-full/logo-full-light.json");
const intro = data.markers.find((marker) => marker.cm === "intro");
const browser = await chromium.launch({ channel: "chrome" });
try {
  const page = await browser.newPage();
  await page.addScriptTag({ path: require.resolve("lottie-web/build/player/lottie_svg.min.js") });
  await page.evaluate((animationData) => {
    const container = document.body;
    const anim = window.lottie.loadAnimation({
      container,
      renderer: "svg",
      loop: false,
      autoplay: false,
      animationData,
    });
    const canvas = document.createElement("canvas");
    canvas.width = animationData.w * 3;
    canvas.height = animationData.h * 3;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    window.draw = async (frame) => {
      anim.goToAndStop(frame, true);
      const svg = container.querySelector("svg").cloneNode(true);
      // `Image` の固有寸法は Lottie が付けた `width` / `height` で決まる。`viewBox` は元の座標系のままにする。
      svg.removeAttribute("style");
      svg.setAttribute("width", String(canvas.width));
      svg.setAttribute("height", String(canvas.height));
      const image = new Image();
      image.src = URL.createObjectURL(
        new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" }),
      );
      await image.decode();
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
      URL.revokeObjectURL(image.src);
      return canvas.toDataURL().split(",")[1];
    };
  }, data);
  const out = fileURLToPath(new URL("../src/layout/intro.webp", import.meta.url));
  const encoder = spawn(
    "ffmpeg",
    [
      "-loglevel",
      "error",
      "-y",
      "-f",
      "image2pipe",
      "-framerate",
      String(data.fr),
      "-i",
      "pipe:0",
      "-c:v",
      "libwebp_anim",
      "-lossless",
      "1",
      "-compression_level",
      "3",
      out,
    ],
    { stdio: ["pipe", "ignore", "inherit"] },
  );
  const done = once(encoder, "close");
  for (let i = 90; i < intro.tm + intro.dr; i++) {
    const png = Buffer.from(await page.evaluate((frame) => window.draw(frame), i), "base64");
    if (!encoder.stdin.write(png)) await once(encoder.stdin, "drain");
  }
  encoder.stdin.end();
  if ((await done)[0]) throw new Error("ffmpeg failed");
} finally {
  await browser.close();
}
