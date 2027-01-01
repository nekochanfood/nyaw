import { globSync, readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { chromium } from "@playwright/test";
import { DownloadSimpleIcon } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { HeartIcon } from "@phosphor-icons/react/dist/csr/Heart";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { parse } from "yaml";
import { BUBBLES } from "../src/bubbles/circles.ts";

const read = (path) => readFileSync(path, "utf8");
const { languages, source } = JSON.parse(read("../../locales/languages.json"));
const accent = read("src/styles.css").match(/--accent:\s*([^;]+)/)[1];
const logo = '<img src="../../assets/logos/Logo_Full_Light.svg">';
const landing = `<section><svg viewBox="0 0 352.49 150.19" preserveAspectRatio="xMidYMid slice">
${BUBBLES.map(([x, y, r, tone]) => `<circle cx="${x}" cy="${y}" r="${r}" fill="#9ca0b0" opacity="${tone === "strong" ? 0.2 : 0.1}"/>`).join("")}
</svg>${logo}</section>`;
const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
  await page.goto(pathToFileURL("package.json").href);
  await page.setContent(`<!doctype html><style>
 body,section {margin:0;display:grid;place-items:center;width:100%;height:100%;position:relative}
 body {height:100vh;color:${accent}}
 section {background:#eff1f5;overflow:hidden}
 section svg {position:absolute;width:100%;height:100%}
 section img {position:relative;width:45%}
 main {display:grid;justify-items:center;width:636px;zoom:0.7}
 main section {height:424px;border-radius:25px;box-shadow:0 6px 18px #0002}
 main>img {display:block}
 h1 {position:absolute;left:76px;text-align:left;top:50%;transform:translateY(-50%);width:1048px;color:#202124;margin:0;
 font:700 80px/1.22 card,sans-serif;word-break:keep-all;line-break:strict;text-wrap:balance}
 h1+img {position:absolute;right:70px;bottom:52px;width:228px}
 </style><body></body>`);
  const save = async (name, html) => {
    await page.evaluate(async (markup) => {
      document.body.innerHTML = markup;
      await Promise.all([...document.images].map((img) => img.decode()));
    }, html);
    await page.screenshot({ path: `public/og/${name}.png` });
  };
  await save("index", landing);
  for (const [name, icon] of [
    ["download", DownloadSimpleIcon],
    ["donate", HeartIcon],
  ]) {
    await save(name, renderToStaticMarkup(createElement(icon, { weight: "fill", size: 292 })));
  }
  for (const { code } of languages) {
    const scene =
      "public/scene/light-" + (["en", "ja"].includes(code) ? code : source) + "/mirroring";
    await save(
      code + "/about",
      `<main>${landing}<img width="225" src="${scene}/nav-bar.webp"><img width="636" src="${scene}/dashboard.webp"></main>`,
    );
    const font = {
      en: "Inter-Variable",
      ja: "GenInterfaceJP-Bold",
      "zh-Hans": "NotoSansSC-Variable",
      "zh-Hant": "NotoSansTC-Variable",
    }[code];
    await page.evaluate(
      async ({ code, font, logo }) => {
        document.documentElement.lang = code;
        document.fonts.clear();
        const face = new FontFace(
          "card",
          `url("../../apps/nyaw/crates/design/fonts/${font}.ttf")`,
          { weight: "700" },
        );
        document.fonts.add(await face.load());
        document.body.innerHTML = "<h1></h1>" + logo;
        await document.images[0].decode();
      },
      { code, font, logo },
    );
    for (const file of globSync("**/*.mdx", { cwd: "../../docs/" + code })) {
      const { title } = parse(read("../../docs/" + code + "/" + file).split(/^---\s*$/m)[1]);
      const slug = file
        .replaceAll("\\", "/")
        .replace(/\([^)]+\)\//g, "")
        .replace(/\.mdx$/, "")
        .replace(/(^|\/)index$/, "");
      await page.evaluate((title) => {
        const h = document.querySelector("h1");
        const quoted = /^(「[^」]+」|"[^"]+")\s*(.+)$/.exec(title);
        if (quoted) {
          h.replaceChildren(quoted[1], document.createElement("br"), quoted[2]);
        } else {
          h.textContent = title;
        }
        h.style.whiteSpace = "nowrap";
        let size = 80;
        h.style.fontSize = "80px";
        while (h.scrollWidth > h.clientWidth && size > 48) h.style.fontSize = --size + "px";
        if (h.scrollWidth > h.clientWidth) {
          h.style.whiteSpace = "normal";
          if (!quoted && /[\p{Script=Hiragana}、」]/u.test(title)) {
            const words = new Intl.Segmenter(document.documentElement.lang, {
              granularity: "word",
            });
            h.replaceChildren();
            for (const { segment } of words.segment(title)) {
              h.append(segment);
              if (/^(は|が|を|に|と|で|や|から|も|の|、|」)$/.test(segment))
                h.append(document.createElement("wbr"));
            }
          }
          size = 80;
          h.style.fontSize = "80px";
          while ((h.scrollWidth > h.clientWidth || h.offsetHeight > size * 2.5) && size > 40)
            h.style.fontSize = --size + "px";
        }
        const box = h.getBoundingClientRect();
        if (
          Math.abs(box.top + box.height / 2 - innerHeight / 2) > 1 ||
          box.left !== 76 ||
          h.scrollWidth > h.clientWidth ||
          box.bottom >= document.images[0].getBoundingClientRect().top
        )
          throw new Error(title);
      }, title);
      await page.screenshot({ path: `public/og/${code}/docs${slug ? "/" + slug : ""}.png` });
    }
  }
} finally {
  await browser.close();
}
