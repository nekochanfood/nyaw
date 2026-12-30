import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parse } from "smol-toml";
import { describe, expect, it } from "vitest";

import { locales } from "@/i18n/config";
import { SPACED_NUMBER, TOUCHING_LATIN } from "@/i18n/textRules";

const root = fileURLToPath(new URL("../../../../", import.meta.url));
/** 1つの概念。言語コードの項目のほかに、説明（`note`）と、検査から除外するパスの前方一致（`except`）を持つ */
type Entry = { note: string; appKey?: string; except?: string[] } & { [locale: string]: unknown };
type Term = { use: string; avoid?: string[] };

const dictionary: Entry[] = JSON.parse(readFileSync(`${root}locales/dictionary.json`, "utf8"));

const partsOfSpeech = [
  "Adjective",
  "Adposition",
  "Adverb",
  "Auxiliary",
  "Coordinating conjunction",
  "Determiner",
  "Interjection",
  "Noun",
  "Numeral",
  "Pronoun",
  "Proper noun",
  "Particle",
  "Subordinating conjunction",
  "Verb",
  "Symbol",
  "Other",
];

/** `directory` の中のファイルのうち、パスが `pattern` に当たるもの */
const files = (directory: string, pattern: RegExp) =>
  readdirSync(root + directory, { recursive: true, encoding: "utf8" })
    .map((file) => `${directory}/${file.replaceAll("\\", "/")}`)
    .filter((file) => pattern.test(file));

/**
 * ユーザーが読む文章だけを抽出する。行番号は変えない
 * （改行を消さないよう、行頭の空白は `[ \t]` だけに一致させる）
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
    .replace(/^[ \t]*```[\s\S]*?^[ \t]*```/gm, (block) => block.replace(/.+/g, ""))
    .replace(/`[^`\n]*`/g, "")
    .replace(/\]\([^)]*\)/g, "]")
    .replace(/^icon: .*$/gm, "")
    .replace(/\b(href|anchor|name|icon)="[^"]*"/g, "");
}

// 経路は表示名を複製せず、各画面が使う翻訳キーで指定する。途中までの経路も認める。
const settingsPaths = [
  ["settings.category.general", "settings.category.about", "update.channel"],
  ["settings.category.general", "settings.category.plugins"],
  ["settings.category.general", "settings.category.agent"],
  ["settings.category.general", "settings.category.reset"],
  ["settings.category.general", "settings.general.auto_launch"],
  ["settings.category.appearance", "settings.category.watch", "settings.watch.gaze_angle"],
  ["settings.category.appearance", "settings.category.watch", "settings.watch.hour_format"],
  ["settings.category.appearance", "settings.category.watch", "watch.all"],
  ["settings.category.input", "settings.input.block_input"],
  ["settings.category.input", "settings.category.pointer"],
  ["settings.category.input", "settings.category.keyboard", "settings.category.keyboards"],
  ["settings.category.input", "settings.category.keyboard", "settings.category.keyboard_looks"],
  ["settings.category.display", "settings.category.dashboard"],
  ["settings.category.display", "settings.dashboard.style"],
  ["settings.category.display", "settings.mirroring.frame_rate"],
  ["settings.category.display", "settings.mirroring.monitor_capture"],
  ["settings.category.display", "settings.graphics.lod_quality"],
  ["settings.category.display", "settings.notifications.position"],
  ["settings.category.accessibility", "accessibility.brightness"],
  ["settings.category.accessibility", "accessibility.reduce_motion"],
];

function menuPaths(line: string) {
  // 英語は経路全体を太字にする。項目ごとに太字にした既存の経路も読む。
  const paths = line.replaceAll(/\*\*\s*→\s*\*\*/g, " → ");
  return Array.from(
    paths.matchAll(/「[^」]+」(?:\s*→\s*「[^」]+」)+|\*\*([^*]+)\*\*/g),
    ([match, english]) => (english ?? match.replaceAll(/[「」]/g, "")).split(/\s*→\s*/),
  ).filter((labels) => labels.length > 1);
}

function mismatch(labels: string[], routes: string[][]) {
  let candidates = routes;
  for (const label of labels) {
    const next = candidates.filter(([head]) => head === label);
    if (!next.length) {
      const choices = [...new Set(candidates.map(([head]) => head).filter(Boolean))];
      return `「${label}」が一致しません（候補: ${choices.join(" / ") || "経路の末尾"}）`;
    }
    candidates = next.map((route) => route.slice(1));
  }
}

describe("用語の辞書（locales/dictionary.json）", () => {
  it("設定経路の表記と階層を検査し、コード例は除く", () => {
    const example = "  ```md\n  「設定」→「例」\n  ```\n「設定」→「表示」";
    expect(menuPaths(visible("page.mdx", example))).toEqual([["設定", "表示"]]);
    expect(menuPaths("**Label**: A → B, press **Reload**")).toEqual([]);
    expect(menuPaths("**Settings** → **Input** and **Settings → General**")).toEqual([
      ["Settings", "Input"],
      ["Settings", "General"],
    ]);
    const routes = [["設定", "表示", "視界端の通知位置"]];
    expect(mismatch(["設定", "表示"], routes)).toBeUndefined();
    expect(mismatch(["設定", "ディスプレイ"], routes)).toContain("表示");
    expect(mismatch(["設定", "視界端の通知位置"], routes)).toContain("表示");
  });

  it.each(locales)("%s の推奨語と文書の設定経路が app.toml の表示名と一致する", (locale) => {
    const source = `locales/${locale}/app.toml`;
    const app = parse(readFileSync(root + source, "utf8"));
    function label(key: string) {
      let value: unknown = app;
      for (const part of key.split(".")) value = (value as Record<string, unknown>)?.[part];
      if (typeof value !== "string") throw new Error(`${source}: ${key} がありません`);
      return value;
    }
    for (const entry of dictionary) {
      const term = entry[locale] as Term | undefined;
      if (entry.appKey && term)
        expect(label(entry.appKey), `${source}: ${entry.appKey}`).toBe(term.use);
    }
    const routes = settingsPaths.map((keys) => ["settings.title", ...keys].map(label));
    const found: string[] = [];
    for (const path of files(`docs/${locale}`, /\.mdx$/)) {
      const lines = visible(path, readFileSync(root + path, "utf8")).split("\n");
      for (const [index, line] of lines.entries()) {
        for (const labels of menuPaths(line)) {
          // Windows の設定とデバッグ用メニューは nyaw の設定画面に含まれない。
          if (
            [
              "設定→アプリ",
              "設定→システム→通知",
              "Settings→Apps",
              "Settings→System→Notifications",
              "デバッグ→テスト→プラグイン",
              "Debug→Testing→Plugins",
            ].includes(labels.join("→"))
          )
            continue;
          const error = mismatch(labels, routes);
          if (error) found.push(`${path}:${index + 1} ${labels.join(" → ")}: ${error}`);
        }
      }
    }
    expect(found).toEqual([]);
  });

  it("アプリとプラグインの日本語の文言で和欧文と数字の間隔を守る", () => {
    const targets = [
      "locales/ja/app.toml",
      "locales/ja/testing.toml",
      ...files("apps/nyaw/plugins", /\/locales\/ja\.toml$/),
    ];
    for (const path of targets) {
      const lines = visible(path, readFileSync(root + path, "utf8")).split("\n");
      for (const [index, line] of lines.entries()) {
        // 月日と数値の変数を表示例に置き換える。日付と時刻の区切りは残す。
        const sample = line
          .replace(/\\[nrt]/g, " ")
          .replace(/%-?[md]|\{(?:panel|deg|mm|release)\}/g, "3");
        const location = `${path}:${index + 1}`;
        expect(sample, location).not.toMatch(TOUCHING_LATIN);
        expect(sample, location).not.toMatch(SPACED_NUMBER);
      }
    }
  });

  it("アプリとプラグインの中国語の文言で漢字と半角英数字の間隔を守る", () => {
    const touching = /([\u3400-\u9fff][A-Za-z0-9]|[A-Za-z0-9][\u3400-\u9fff])/;
    for (const locale of ["zh-Hans", "zh-Hant"]) {
      const targets = [
        `locales/${locale}/app.toml`,
        `locales/${locale}/testing.toml`,
        ...files("apps/nyaw/plugins", new RegExp(`/locales/${locale}\\.toml$`)),
      ];
      for (const path of targets) {
        const lines = visible(path, readFileSync(root + path, "utf8")).split("\n");
        for (const [index, line] of lines.entries()) {
          const sample = line
            .replace(/\\[nrt]/g, " ")
            .replace(/\{[^}]+\}/g, "")
            .replace(/%-?[a-zA-Z]/g, "");
          expect(touching.test(sample), `${path}:${index + 1} ${sample}`).toBe(false);
        }
      }
    }
  });

  it("各言語の用語に品詞と使用する表記がある", () => {
    for (const entry of dictionary) {
      const languages = locales.filter((locale) => locale in entry);
      expect(languages.length, entry.note).toBeGreaterThan(0);
      for (const locale of languages) {
        const term = entry[locale] as { use: string; partOfSpeech: string };
        const context = `${locale}: ${entry.note}`;
        expect(term.use, context).toMatch(/\S/);
        expect(partsOfSpeech, context).toContain(term.partOfSpeech);
      }
    }
  });

  it("翻訳と文書で、避ける語を使わない", () => {
    const found: string[] = [];
    for (const locale of locales) {
      const terms = dictionary.flatMap((entry) => {
        const term = entry[locale] as Term | undefined;
        return (term?.avoid ?? []).map((pattern) => ({
          pattern: new RegExp(pattern, "i"),
          use: term?.use,
          except: entry.except ?? [],
        }));
      });
      const targets = [
        ...files(`locales/${locale}`, /\.(toml|json)$/),
        ...files(`docs/${locale}`, /\.(mdx|json)$/),
        ...files("apps/nyaw/plugins", new RegExp(`/locales/${locale}\\.toml$`)),
      ];
      for (const path of targets) {
        const lines = visible(path, readFileSync(root + path, "utf8")).split("\n");
        for (const [index, line] of lines.entries()) {
          for (const { pattern, use, except } of terms) {
            if (except.some((prefix) => path.startsWith(prefix))) continue;
            const match = pattern.exec(line);
            if (match) found.push(`${path}:${index + 1} ${match[0]} → ${use}`);
          }
        }
      }
    }
    expect(found).toEqual([]);
  });
});
