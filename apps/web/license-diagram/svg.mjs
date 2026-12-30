// 図の描画部品。角丸、文字、アイコンを、アプリのデザインに合わせた SVG にする。

import { readFileSync } from "node:fs";

import { loadFont } from "./font.mjs";

const DESIGN = new URL("../../nyaw/crates/design/", import.meta.url);

// 角丸の形。アプリの既定（`design/src/corner.rs` の `SUPERELLIPSE`）に合わせる。
// CSS の `superellipse(k)` と同じく、指数 `2^k` のスーパー楕円とする
const SUPERELLIPSE = 1.2;

const defaultFonts = Object.fromEntries(
  ["Regular", "Medium", "Bold"].map((weight) => [
    weight,
    loadFont(new URL(`fonts/GenInterfaceJP-${weight}.ttf`, DESIGN)),
  ]),
);

let fonts = defaultFonts;
let fontCredit = "Gen Interface JP (SIL OFL 1.1)";
const cjkFonts = new Map();

// 中国語の図は Gen Interface JP に無い字形を避けるため、同梱の Noto Sans SC / TC を使う。
// 可変フォントの既定アウトラインで組む（ウェイトによる輪郭の差は付けない）。
export function setFontLocale(locale) {
  const code = locale === "zh-Hans" ? "SC" : locale === "zh-Hant" ? "TC" : null;
  if (!code) {
    fonts = defaultFonts;
    fontCredit = "Gen Interface JP (SIL OFL 1.1)";
    return;
  }
  if (!cjkFonts.has(code)) {
    cjkFonts.set(code, loadFont(new URL(`fonts/NotoSans${code}-Variable.ttf`, DESIGN)));
  }
  const font = cjkFonts.get(code);
  fonts = { Regular: font, Medium: font, Bold: font };
  fontCredit = `Noto Sans ${code} (SIL OFL 1.1)`;
}

// Phosphor のアイコン。使うウェイトだけを読む
const icons = Object.fromEntries(
  ["bold", "fill"].map((weight) => [
    weight,
    new Map(
      readFileSync(new URL(`icons/${weight}.tsv`, DESIGN), "utf8")
        .split("\n")
        .map((line) => line.split("\t"))
        .map(([name, ...paths]) => [name, paths]),
    ),
  ]),
);

const num = (n) => Number(n.toFixed(3));
const escape = (text) =>
  text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");

export function textWidth(text, { size, weight = "Regular" }) {
  const font = fonts[weight];
  return (font.layout(text).width * size) / font.unitsPerEm;
}

// 幅 `max` に収まる行に分ける。`|` を含む文は `|` の位置で、含まない文は空白の位置で改行する。
// 日本語のように空白で区切らない言語は、単語の途中で折り返さないよう、位置を文面の側で指定する。
export function wrap(text, max, style) {
  const lines = [""];
  for (const phrase of text.includes("|") ? text.split("|") : text.split(/(?<= )/)) {
    if (textWidth(phrase.trimEnd(), style) > max)
      throw new Error(`幅 ${num(max)}px に収まらない句: ${phrase}`);
    const joined = lines.at(-1) + phrase;
    if (textWidth(joined.trimEnd(), style) <= max) lines[lines.length - 1] = joined;
    else lines.push(phrase);
  }
  return lines.map((line) => line.trimEnd());
}

export function roundedPath(x, y, width, height, radius) {
  const r = Math.min(radius, width / 2, height / 2);
  const exponent = 2 / 2 ** SUPERELLIPSE;
  const steps = 16;
  // 角の中心と、そこから角の外側へ向かう向き。右上から時計回りに並べる
  const corners = [
    [x + width - r, y + r, 1, -1],
    [x + width - r, y + height - r, 1, 1],
    [x + r, y + height - r, -1, 1],
    [x + r, y + r, -1, -1],
  ];
  const points = corners.flatMap(([cx, cy, sx, sy], corner) =>
    Array.from({ length: steps + 1 }, (_, i) => {
      const angle = (i / steps) * (Math.PI / 2);
      const near = Math.abs(Math.cos(angle)) ** exponent;
      const far = Math.abs(Math.sin(angle)) ** exponent;
      // 角ごとに、始まりの辺が縦か横かが入れ替わる
      const [u, v] = corner % 2 === 0 ? [far, near] : [near, far];
      return `${num(cx + sx * r * u)} ${num(cy + sy * r * v)}`;
    }),
  );
  return `M${points.join("L")}Z`;
}

// 1枚の図。色の役割名は `color` で解決する。字形は一度だけ定義して再利用する。
export function canvas(color) {
  const parts = [];
  const glyphs = new Map();

  const paint = ({ fill, stroke }) =>
    `fill="${fill ? color(fill) : "none"}"` +
    (stroke ? ` stroke="${color(stroke)}" stroke-width="1.5"` : "");

  return {
    box(x, y, width, height, radius, style) {
      parts.push(`<path d="${roundedPath(x, y, width, height, radius)}" ${paint(style)}/>`);
    },

    // 両端が半円のカプセル。アプリでもカプセルの角丸は真円にする
    capsule(x, y, width, height, style) {
      parts.push(
        `<rect x="${num(x)}" y="${num(y)}" width="${num(width)}" height="${num(height)}" rx="${num(height / 2)}" ${paint(style)}/>`,
      );
    },

    // 横の破線
    dashedLine(x1, x2, y, role) {
      parts.push(
        `<path d="M${num(x1)} ${num(y)}H${num(x2)}" ${paint({ stroke: role })} stroke-dasharray="6 5"/>`,
      );
    },

    // 高さ `lineHeight` の行の中で、大文字の高さが上下の中央に来るように置く
    text(text, x, top, lineHeight, { size, weight = "Regular", fill }) {
      const font = fonts[weight];
      const scale = size / font.unitsPerEm;
      const baseline = top + (lineHeight + font.capHeight * scale) / 2;
      const uses = font.layout(text).glyphs.flatMap(({ glyph, x }) => {
        const id = `${weight[0]}${glyph}`;
        if (!glyphs.has(id)) glyphs.set(id, font.pathData(glyph));
        return glyphs.get(id) ? [`<use href="#${id}" x="${x}"/>`] : [];
      });
      parts.push(
        `<g fill="${color(fill)}" transform="translate(${num(x)} ${num(baseline)}) scale(${scale})">${uses.join("")}</g>`,
      );
    },

    icon(name, x, y, size, fill, weight = "fill") {
      const paths = icons[weight].get(name);
      if (!paths) throw new Error(`未知のアイコン: ${name}（${weight}）`);
      parts.push(
        `<g fill="${color(fill)}" transform="translate(${num(x)} ${num(y)}) scale(${size / 256})">${paths.map((d) => `<path d="${d}"/>`).join("")}</g>`,
      );
    },

    render(width, height, { language, title, description }) {
      const defs = [...glyphs].filter(([, d]) => d).map(([id, d]) => `<path id="${id}" d="${d}"/>`);
      return [
        `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${num(height)}" viewBox="0 0 ${width} ${num(height)}" role="img" aria-labelledby="title desc" xml:lang="${language}">`,
        "<!-- apps/web/license-diagram/build.mjs が生成する。編集しない。 -->",
        `<!-- Icons: Phosphor Icons (MIT). Text: ${fontCredit}. -->`,
        `<title id="title">${escape(title)}</title>`,
        `<desc id="desc">${escape(description)}</desc>`,
        `<defs>${defs.join("")}</defs>`,
        ...parts,
        "</svg>",
        "",
      ].join("\n");
    },
  };
}
