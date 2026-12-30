// ウェブサイトのドキュメントのライセンスのページに載せる図を、locales/ の言語ごとに images/ へ生成する。色はウェブサイトと同じ
// Catppuccin、角丸、余白、文字の大きさはアプリのデザイントークンから読む。
// 実行: node license-diagram/build.mjs

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

import { canvas, setFontLocale, textWidth, wrap } from "./svg.mjs";
import { loadTokens, theme } from "./theme.mjs";

// ---- 内容 ----
// 内容は LICENSE.md と、各クレートの Cargo.toml の license に合わせる。翻訳する文面は locales/<言語>/license-diagram.json に置き、
// `msg` はそのキーを指定して引く。ライセンス名やクレート名のように翻訳しないものは、ここに直接書く。

const sections = (msg, more) => [
  {
    key: "mpl",
    subject: msg("mpl.subject"),
    license: "MPL-2.0",
    targets: ["apps/web", msg("mpl.app"), "ui", "design", more("dashboard")],
    rules: [
      ["allowed", msg("mpl.use")],
      ["allowed", msg("mpl.separate")],
      ["required", msg("mpl.source")],
    ],
  },
  {
    key: "permissive",
    subject: msg("permissive.subject"),
    license: "MIT OR Apache-2.0",
    targets: ["subsystems", "kernel", "overlay", "logger", more("animation")],
    rules: [
      ["allowed", msg("permissive.use")],
      ["allowed", msg("permissive.closed")],
      ["required", msg("permissive.notice")],
    ],
  },
  {
    key: "brand",
    subject: msg("brand.subject"),
    license: msg("brand.license"),
    targets: [msg("brand.name"), msg("brand.logo"), msg("brand.icon"), msg("brand.animation")],
    rules: [
      ["allowed", msg("brand.official")],
      ["allowed", msg("brand.refer")],
      ["required", msg("brand.modified")],
      ["restricted", msg("brand.modify")],
    ],
  },
];

// ---- 言語 ----

const LOCALES = new URL("../../../locales/", import.meta.url);

const fill = (template, values) => template.replace(/\{(\w+)\}/g, (_, name) => values[name]);

// 1つの言語の文面。キーがなければ、言語とキーを示して失敗する
function locale(language) {
  const messages = JSON.parse(
    readFileSync(new URL(`${language}/license-diagram.json`, LOCALES), "utf8"),
  );
  const msg = (key) => {
    const value = key.split(".").reduce((node, part) => node?.[part], messages);
    if (typeof value !== "string")
      throw new Error(`locales/${language}/license-diagram.json にキーがない: ${key}`);
    return value;
  };
  const more = (name) => fill(msg("more"), { name });
  return { language, msg, sections: sections(msg, more) };
}

// 画像を読めない場合に向けた、図と同じ内容の文章
function describe({ msg, sections }) {
  return sections
    .map((section) =>
      fill(msg("description.section"), {
        licence: section.license,
        subject: section.subject,
        targets: section.targets.join(msg("description.separator")),
        rules: section.rules
          .map(([kind, text]) =>
            fill(msg("description.rule"), {
              kind: msg(`kind.${kind}`),
              text: text.replaceAll("|", ""),
            }),
          )
          .join(""),
      }),
    )
    .join("")
    .trim();
}

// ---- 見た目 ----

const tokens = loadTokens();
const { radius, spacing } = tokens;
const font = tokens["font-size"];

// GitHub の README の本文の幅に収まる大きさ。この幅なら文字は等倍で表示される
const WIDTH = 840;

// 色の名前は styles.css の変数名。役割の割り当てはウェブサイトに合わせる
// （外枠が frame、その上の面が card、アクセントは小さな面積に置く）
const BADGES = {
  mpl: { fill: "ctp-blue", text: "card" },
  permissive: { fill: "control-on-background", text: "neutral-text" },
  brand: { stroke: "neutral-border", text: "neutral-text" },
};

// 区別は色だけに頼らず、アイコンの形でも示す
const RULES = {
  allowed: { icon: "check-circle", fill: "ctp-blue" },
  required: { icon: "warning-circle", fill: "neutral-text" },
  restricted: { icon: "x-circle", fill: "neutral-text" },
};

const SUBJECT = { size: font.md, weight: "Bold", fill: "neutral-text" };
const BODY = { size: font.sm, fill: "neutral-text" };
const LINE = 22;
const BADGE_HEIGHT = 28;
const CHIP_HEIGHT = 26;
const ICON = 18;

// ---- 部品 ----
// どの部品も (x, y) を左上にして描く。

// 対象の名前、ライセンス名、対象の一覧。使った高さを返す
function heading(view, section, x, y, width) {
  let top = y;
  view.text(section.subject, x, top, 28, SUBJECT);
  top += 28 + spacing.sm;

  const badge = BADGES[section.key];
  const label = { size: font.sm, weight: "Bold", fill: badge.text };
  const badgeWidth = textWidth(section.license, label) + 2 * spacing.md;
  view.capsule(x, top, badgeWidth, BADGE_HEIGHT, badge);
  view.text(section.license, x + spacing.md, top, BADGE_HEIGHT, label);
  top += BADGE_HEIGHT + spacing.lg;

  let left = x;
  for (const target of section.targets) {
    const chipWidth = textWidth(target, BODY) + 2 * spacing.sm;
    if (left > x && left + chipWidth > x + width) {
      left = x;
      top += CHIP_HEIGHT + spacing.xs;
    }
    view.box(left, top, chipWidth, CHIP_HEIGHT, radius.md, { fill: "frame" });
    view.text(target, left + spacing.sm, top, CHIP_HEIGHT, BODY);
    left += chipWidth + spacing.xs;
  }
  return top + CHIP_HEIGHT - y;
}

// できることと条件の一覧。実際に使った幅と高さを返す
function rules(view, section, x, y, width) {
  const indent = ICON + spacing.sm;
  let top = y;
  let used = 0;
  for (const [kind, text] of section.rules) {
    const { icon, fill } = RULES[kind];
    view.icon(icon, x, top + (LINE - ICON) / 2, ICON, fill);
    for (const line of wrap(text, width - indent, BODY)) {
      view.text(line, x + indent, top, LINE, BODY);
      used = Math.max(used, indent + textWidth(line, BODY));
      top += LINE;
    }
    top += spacing.sm;
  }
  return { width: used, height: top - spacing.sm - y };
}

// 大きさを計測するために、描画を捨てる図
const measure = (part, section, width) =>
  part(
    canvas(() => "none"),
    section,
    0,
    0,
    width,
  );

// ---- 構図 ----

// 層に積み、アプリが基盤を利用する向きと、ブランド資産が対象外であることを示す。
// 背景領域を描画し、図の高さを返す
function draw(view, { sections, msg }) {
  const outer = WIDTH - 2 * spacing.md;
  const split = 380;
  const left = split - 2 * spacing.lg;
  const right = outer - split - spacing.lg;
  const lists = sections.map((s) => measure(rules, s, right));
  const cards = sections.map(
    (s, i) => Math.max(measure(heading, s, left), lists[i].height) + 2 * spacing.lg,
  );
  // 1枚目と2枚目の間、2枚目と3枚目の間の高さ
  const gaps = [44, 52];
  const height = cards.reduce((a, b) => a + b) + gaps[0] + gaps[1] + 2 * spacing.md;

  // 一覧の左右の位置。最も幅の広い一覧を右側領域の中央に配置し、ほかの一覧もアイコンの位置を整列する
  const listLeft = split + (right - Math.max(...lists.map((list) => list.width))) / 2;

  view.box(0, 0, WIDTH, height, radius.xl, { fill: "frame" });
  let y = spacing.md;
  sections.forEach((section, i) => {
    const x = spacing.md;
    view.box(x, y, outer, cards[i], radius.lg, { fill: "card" });
    heading(view, section, x + spacing.lg, y + spacing.lg, left);
    rules(view, section, x + listLeft, y + (cards[i] - lists[i].height) / 2, right);
    y += cards[i];

    // 外枠の上では控えめな文字の色だとコントラストが足りないため、本文の色にする
    const label = { size: font.sm, weight: "Medium", fill: "neutral-text" };
    const middle = y + (gaps[i] ?? 0) / 2;
    if (i === 0) {
      // アプリが基盤を使う向き
      const text = msg("uses");
      const total = ICON + spacing.sm + textWidth(text, label);
      const start = (WIDTH - total) / 2;
      view.icon("arrow-down", start, middle - ICON / 2, ICON, label.fill, "bold");
      view.text(text, start + ICON + spacing.sm, middle - LINE / 2, LINE, label);
    } else if (i === 1) {
      // ここから下がライセンスの対象外であることを、左右の破線で区切って示す
      const text = msg("excluded");
      const textLeft = (WIDTH - textWidth(text, label)) / 2;
      const textRight = WIDTH - textLeft;
      view.dashedLine(x, textLeft - spacing.md, middle, "neutral-border");
      view.dashedLine(textRight + spacing.md, WIDTH - x, middle, "neutral-border");
      view.text(text, textLeft, middle - LINE / 2, LINE, label);
    }
    y += gaps[i] ?? 0;
  });
  return height;
}

// ---- 出力 ----

const languages = JSON.parse(
  readFileSync(new URL("languages.json", LOCALES), "utf8"),
).languages.map((language) => language.code);

const OUT = new URL("images/", import.meta.url);
rmSync(OUT, { recursive: true, force: true });
mkdirSync(OUT);
for (const content of languages.map(locale)) {
  const { language, msg } = content;
  for (const mode of ["light", "dark"]) {
    setFontLocale(language);
    const view = canvas(theme(mode));
    const height = draw(view, content);
    const svg = view.render(WIDTH, height, {
      language,
      title: msg("title"),
      description: describe(content),
    });
    const file = `license-${language}-${mode}.svg`;
    writeFileSync(new URL(file, OUT), svg);
    console.log(`images/${file} ${WIDTH}x${Math.ceil(height)} ${svg.length} bytes`);
  }
}
