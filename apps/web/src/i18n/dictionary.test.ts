import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { locales } from "@/i18n/config";

const root = fileURLToPath(new URL("../../../../", import.meta.url));
/** 1 つの概念。言語コードの項目のほかに、説明（`note`）と、検査から除くパスの前方一致（`except`）を持つ */
type Entry = { note: string; except?: string[] } & { [locale: string]: unknown };

const dictionary: Entry[] = JSON.parse(readFileSync(`${root}locales/dictionary.json`, "utf8"));

/** `directory` の中のファイルのうち、パスが `pattern` に当たるもの */
const files = (directory: string, pattern: RegExp) =>
  readdirSync(root + directory, { recursive: true, encoding: "utf8" })
    .map((file) => `${directory}/${file.replaceAll("\\", "/")}`)
    .filter((file) => pattern.test(file));

/**
 * 利用者が読む文章だけを残す。行番号は変えない
 * （改行を消さないよう、行頭の空白は `[ \t]` だけに当てる）
 */
function visible(file: string, text: string) {
  if (file.endsWith(".toml")) {
    // 引用符の外の `#` からはコメント（行末のものも）。文字列（複数行のものも）の中の `#` は残す
    const str = /("""(?:\\[\s\S]|[^\\])*?"""|'''[\s\S]*?'''|"(?:\\.|[^"\\\n])*"|'[^'\n]*')|#.*/g;
    return text
      .replace(str, (_, quoted?: string) => quoted ?? "")
      .replace(/^[ \t]*(\[.*\]|[\w.-]+[ \t]*=)/gm, "");
  }
  if (file.endsWith(".json")) return text.replace(/^[ \t]*"[^"]*":/gm, "");
  // コード、リンク先、識別子の属性は対象にしない
  return text
    .replace(/^```[\s\S]*?^```/gm, (block) => block.replace(/.+/g, ""))
    .replace(/`[^`\n]*`/g, "")
    .replace(/\]\([^)]*\)/g, "]")
    .replace(/^icon: .*$/gm, "")
    .replace(/\b(href|anchor|name|icon)="[^"]*"/g, "");
}

describe("用語の辞書（locales/dictionary.json）", () => {
  it("翻訳と文書で、避ける語を使わない", () => {
    const found: string[] = [];
    for (const locale of locales) {
      const terms = dictionary.flatMap((entry) => {
        const term = entry[locale] as { avoid?: string[] } | undefined;
        return (term?.avoid ?? []).map((pattern) => ({ pattern, except: entry.except ?? [] }));
      });
      const targets = [
        ...files(`locales/${locale}`, /\.(toml|json)$/),
        ...files(`docs/${locale}`, /\.(mdx|json)$/),
        ...files("apps/nyaw/plugins", new RegExp(`/locales/${locale}\\.toml$`)),
      ];
      for (const path of targets) {
        const lines = visible(path, readFileSync(root + path, "utf8")).split("\n");
        for (const [index, line] of lines.entries()) {
          for (const { pattern, except } of terms) {
            if (except.some((prefix) => path.startsWith(prefix))) continue;
            const match = new RegExp(pattern, "i").exec(line);
            if (match) found.push(`${path}:${index + 1} ${match[0]}`);
          }
        }
      }
    }
    expect(found).toEqual([]);
  });
});
