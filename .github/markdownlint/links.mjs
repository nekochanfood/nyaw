// README.md のリンクを検査する markdownlint の規則。
// - 相対リンクと画像の参照先が存在する。外部の URL と、ページ内のアンカー（MD051 が検査する）は対象にしない。
// - リンクの文字列だけで行き先が分かる。MD059 は英数字以外を取り除いて比較し、日本語を判定できないため、ここで確かめる。
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";

const VAGUE = /\[(こちら|ここ|これ|リンク)\]\(/;

function check({ name, lines }, onError) {
  let fence = null;
  lines.forEach((line, index) => {
    const mark = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (fence) {
      if (mark?.startsWith(fence)) fence = null;
      return;
    }
    if (mark) {
      fence = mark;
      return;
    }
    const report = (detail) => onError({ lineNumber: index + 1, detail });
    const text = line.replace(/`[^`]*`/g, "");
    const vague = text.match(VAGUE)?.[1];
    if (vague) report(`リンクの文字列は、行き先が分かる語にする: ${vague}`);
    for (const match of text.matchAll(/\]\(([^)\s]+)[^)]*\)|\b(?:src|srcset|href)="([^"]+)"/g)) {
      const target = match[1] ?? match[2];
      if (/^([a-z][a-z0-9+.-]*:|#)/i.test(target)) continue;
      const path = decodeURIComponent(target.split("#")[0]);
      // 「/」で始まるパスは、GitHub ではリポジトリのルートからの指定になる
      const file = path.startsWith("/") ? join(".", path) : join(dirname(name), path);
      if (!existsSync(file)) report(`参照先がない: ${target}`);
    }
  });
}

export default {
  names: ["readme-links"],
  description: "リンクの参照先が存在し、文字列から行き先が分かる",
  tags: ["readme"],
  parser: "none",
  function: check,
};
