// ルートの README.md を、Standard Readme の仕様で検査する markdownlint の規則。
// 仕様: https://github.com/RichardLitt/standard-readme/blob/main/spec.md
// 公式の standard-readme-preset は節の見出しを英語に固定しており、日本語の README を検査できない。
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

// markdownlint-cli2 は、ファイル名を絶対パスで渡す
const ROOT_README = fileURLToPath(new URL("../../README.md", import.meta.url));
// リポジトリ、フォルダ、アプリのクレートの名前
const TITLE = "nyaw";
const OWNER = "nekochanfood";
const LICENSE = "GPL-3.0-or-later";
const TOC = "目次";
// 目次が必須になる行数
const TOC_LINES = 100;
// 仕様の節の順序。仕様は README の言語への翻訳を要求するため、見出しは日本語とする。null は追加の節の位置
const ORDER = [
  TOC,
  "セキュリティ",
  "背景",
  "インストール",
  "使い方",
  null,
  "API",
  "メンテナー",
  "謝辞",
  "コントリビューション",
  "ライセンス",
];
const REQUIRED = ["インストール", "使い方", "コントリビューション", "ライセンス"];

/** GitHub が見出しに付けるアンカー。 */
const anchor = (text) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc} -]/gu, "")
    .replaceAll(" ", "-");

/** コードブロックの外の見出しと、コードブロックの開始行。 */
function parse(lines) {
  const headings = [];
  const blocks = [];
  let fence = null;
  lines.forEach((line, index) => {
    const mark = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (fence) {
      if (mark?.startsWith(fence)) fence = null;
    } else if (mark) {
      fence = mark;
      blocks.push(index);
    } else {
      const heading = line.match(/^(#{1,6}) +(.+?) *$/);
      if (heading) headings.push({ level: heading[1].length, text: heading[2], index });
    }
  });
  return { headings, blocks };
}

function check({ name, lines }, onError) {
  if (resolve(name) !== ROOT_README) return;
  const report = (index, detail) => onError({ lineNumber: index + 1, detail });
  const { headings, blocks } = parse(lines);
  const sections = headings.filter((h) => h.level === 2);
  /** 見出しの節の終わり（同じか上の階層の見出し）の行。 */
  const end = (heading) =>
    headings.find((h) => h.index > heading.index && h.level <= heading.level)?.index ?? lines.length;
  const hasCode = (heading) => blocks.some((i) => i > heading.index && i < end(heading));

  // 題名は「# 名前」か、名前を代替テキストに持つロゴを囲む <h1>
  const logo = /^<h1\b[\s\S]*?<\/h1>/.exec(lines.join("\n"))?.[0];
  if (lines[0] !== `# ${TITLE}` && !logo?.includes(`alt="${TITLE}"`)) {
    report(0, `1 行目から、題名「# ${TITLE}」か、代替テキストが ${TITLE} のロゴを囲む <h1> を置く`);
  }

  // 題名から最初の節まで: バナー、短い説明、長い説明
  const preamble = lines.slice(1, sections[0]?.index ?? lines.length);
  const banner = preamble.join("\n").match(/<img\b[^>]*?\bsrc="([^"]+)"|^!\[[^\]]*\]\(([^)]+)\)/m);
  if (/^[a-z]+:/i.test(banner?.[1] ?? banner?.[2] ?? "")) {
    report(0, "バナーは、リポジトリ内の画像にする");
  }
  // 短い説明は、HTML の段落か、画像とバッジを除く最初の行
  const at = preamble.findIndex((line) => /^\s*(<p\b|(?!<|!\[|\[!\[)\S)/.test(line));
  if (at < 0) {
    report(0, "題名の後に、短い説明を 1 行で記載する");
  } else {
    const text = preamble[at].trim().replace(/^<p\b[^>]*>(.*)<\/p>$/, "$1");
    const { description } = JSON.parse(readFileSync(new URL("../../package.json", import.meta.url), "utf8"));
    if (text.startsWith(">")) report(at + 1, "短い説明は「>」で始めない");
    if ([...text].length >= 120) report(at + 1, "短い説明は 120 文字未満にする");
    if (text !== description) report(at + 1, "短い説明は、ルートの package.json の description と一致させる");
  }

  // 目次
  const toc = sections.find((h) => h.text === TOC);
  if (!toc && lines.length >= TOC_LINES) {
    report(0, `${TOC_LINES} 行以上の README には「## ${TOC}」の節を置く`);
  }
  if (toc) {
    const body = lines.slice(toc.index + 1, end(toc)).join("\n");
    for (const section of sections.filter((h) => h.index > toc.index)) {
      if (!body.includes(`](#${anchor(section.text)})`)) {
        report(toc.index, `目次に「${section.text}」へのリンクがない`);
      }
    }
  }

  // 節の順序と必須の節
  let previous = { rank: 0 };
  for (const section of sections) {
    const known = ORDER.indexOf(section.text);
    const rank = known < 0 ? ORDER.indexOf(null) : known;
    if (rank < previous.rank) {
      report(section.index, `「${section.text}」は「${previous.text}」より前に置く`);
    }
    previous = { rank, text: section.text };
  }
  for (const title of REQUIRED) {
    if (!sections.some((h) => h.text === title)) report(0, `必須の節「## ${title}」がない`);
  }

  // 節ごとの要件
  for (const section of sections) {
    if (["インストール", "使い方"].includes(section.text) && !hasCode(section)) {
      report(section.index, `「${section.text}」の節には、コードブロックを置く`);
    }
    if (section.text === "使い方") {
      // nyaw はコマンドラインの引数を受け付けるため、その節が必須になる
      const cli = headings.find(
        (h) => h.level === 3 && h.text === "コマンドライン" && h.index > section.index && h.index < end(section),
      );
      if (!cli || !hasCode(cli)) {
        report(section.index, "「使い方」には、コードブロックを持つ「### コマンドライン」を置く");
      }
    }
    if (section.text === "ライセンス") {
      const body = lines.slice(section.index + 1, end(section)).join("\n");
      if (!body.includes(LICENSE)) report(section.index, `ライセンスの SPDX の識別子（${LICENSE}）を記載する`);
      if (!new RegExp(`(©|Copyright).*${OWNER}`).test(body)) {
        report(section.index, `著作権者（${OWNER}）を記載する`);
      }
    }
  }
}

export default {
  names: ["standard-readme"],
  description: "ルートの README.md は Standard Readme に従う",
  tags: ["readme"],
  parser: "none",
  function: check,
};
