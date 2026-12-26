#!/usr/bin/env node
// コード内コメントの用語辞書および表記ルールを検証するチェッカー。

import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { extname, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = resolve(fileURLToPath(new URL("..", import.meta.url)));
const DEFAULT_DICT = resolve(ROOT, "comment-dictionary.json");

export const TARGET_EXTS = new Set([
  ".rs",
  ".ts",
  ".tsx",
  ".mjs",
  ".js",
  ".luau",
  ".py",
  ".sh",
  ".ps1",
  ".css",
  ".cpp",
  ".c",
  ".h",
]);

const KANA = String.raw`\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Han}`;
const HAS_JA = new RegExp(`[${KANA}]`, "u");
// 和欧文間に半角スペースがない箇所を検出する。
export const TOUCHING_LATIN = new RegExp(`[${KANA}][A-Za-z]|[A-Za-z][${KANA}]`, "u");
// 英字・識別子や記号に続く数字（例: x86_64、Apache-2.0、key=0）を除き、和文と数字の間の半角スペースを検出する。
const NUMBER = String.raw`(?<![A-Za-z\d._\-=:/])\d+(?![A-Za-z\d._\-=:/])`;
export const SPACED_NUMBER = new RegExp(`[${KANA}] ${NUMBER}|${NUMBER} [${KANA}]`, "u");

const DIRECTIVE_PREFIX =
  /^(?:SAFETY:|TODO:|FIXME:|NOTE:|oxlint-|eslint-|prettier-|biome-|@ts-|clippy|rustfmt|shellcheck\b|nolint\b|noinspection\b|ponytail:)/;

/**
 * 辞書ファイルを読み込み、スキーマと正規表現の整合性を検証する。
 * @param {string} [dictPath]
 */
export function loadDictionary(dictPath = DEFAULT_DICT) {
  const data = JSON.parse(readFileSync(dictPath, "utf8"));
  const errors = validateDictionary(data);
  if (errors.length > 0) {
    throw new Error(`comment-dictionary.json の検証エラー:\n${errors.join("\n")}`);
  }
  const compiled = data.entries.flatMap((entry) =>
    (entry.avoid ?? []).map((pattern) => ({
      category: entry.category,
      use: entry.use,
      pattern,
      regex: new RegExp(pattern, "u"),
      except: entry.except ?? [],
    })),
  );
  return { data, compiled };
}

/**
 * 辞書オブジェクトのスキーマ、正規表現、重複、自己衝突を検査する。
 * @param {any} data
 * @returns {string[]}
 */
export function validateDictionary(data) {
  const errors = [];
  if (!data || typeof data !== "object" || !Array.isArray(data.entries)) {
    return ["entries 配列が存在しない"];
  }
  const seenUse = new Set();
  const compiled = [];
  for (const [index, entry] of data.entries.entries()) {
    if (!entry.category || !entry.use || !entry.note) {
      errors.push(`entries[${index}]: category / use / note は必須`);
      continue;
    }
    if (seenUse.has(entry.use)) {
      errors.push(`entries[${index}]: use "${entry.use}" が重複している`);
    }
    seenUse.add(entry.use);
    for (const pattern of entry.avoid ?? []) {
      try {
        compiled.push({ use: entry.use, pattern, regex: new RegExp(pattern, "u") });
      } catch (err) {
        errors.push(`entries[${index}] (${entry.use}): 不正な正規表現 "${pattern}": ${err.message}`);
      }
    }
  }
  for (const entry of data.entries) {
    if (!entry.use) continue;
    const cleanUse = stripInlineCode(entry.use);
    for (const rule of compiled) {
      const m = rule.regex.exec(cleanUse);
      if (m) {
        errors.push(
          `自己衝突: use "${entry.use}" が "${rule.use}" の avoid "${rule.pattern}" に一致 ("${m[0]}")`,
        );
      }
    }
  }
  return errors;
}

/**
 * バッククォート内のインラインコードや URL を空白へ置き換え、自然言語部分だけを取り出す。
 * @param {string} text
 */
export function stripInlineCode(text) {
  return text
    .replace(/``[^`]*``/g, " ")
    .replace(/`[^`\n]*`/g, " ")
    .replace(/https?:\/\/\S+/g, " ")
    .replace(/\b[\w./-]+\.(?:rs|ts|tsx|mjs|js|luau|json|toml|md|mdx|sh|ps1|py|css|cpp|hpp|h|c|webp|webm|png|svg|wav|ttf|yml|yaml|xml|iss|log|so|dll|exe)\b/g, " ")
    .replace(/\b[A-Za-z_][\w-]*::[\w:<>-]+\b/g, " ");
}

/**
 * ソースコードからコメントを行単位で抽出する。
 * @param {string} filePath
 * @param {string} text
 * @returns {Array<{ line: number, text: string }>}
 */
export function extractComments(filePath, text) {
  const ext = extname(filePath);
  if (ext === ".rs") return extractRustComments(text);
  if (ext === ".ts" || ext === ".tsx" || ext === ".mjs" || ext === ".js") {
    return extractCLikeComments(text, true);
  }
  if (ext === ".css" || ext === ".cpp" || ext === ".c" || ext === ".h") {
    return extractCLikeComments(text, false);
  }
  if (ext === ".luau") return extractLuauComments(text);
  if (ext === ".py" || ext === ".sh" || ext === ".ps1") return extractHashComments(text);
  return [];
}

function pushBlockLines(out, startLine, rawBody) {
  const lines = rawBody.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const cleaned = lines[i].replace(/^\s*\*\s?/, "").trim();
    if (cleaned) out.push({ line: startLine + i, text: cleaned });
  }
}

function extractRustComments(text) {
  const out = [];
  const n = text.length;
  let i = 0;
  let line = 1;
  while (i < n) {
    const ch = text[i];
    // 生文字列リテラル（r#"..."# / br#"..."# / cr#"..."#）をスキップする。
    if ((ch === "r" || ch === "b" || ch === "c") && (i === 0 || !/[A-Za-z0-9_]/.test(text[i - 1]))) {
      const m = /^(?:b|c)?r(#*)"/.exec(text.slice(i));
      if (m) {
        const endPat = `"${m[1]}`;
        const endIdx = text.indexOf(endPat, i + m[0].length);
        if (endIdx === -1) break;
        line += countNewlines(text, i, endIdx + endPat.length);
        i = endIdx + endPat.length;
        continue;
      }
    }
    if (ch === '"') {
      i++;
      while (i < n) {
        if (text[i] === "\\") {
          if (i + 1 < n && text[i + 1] === "\n") line++;
          i += 2;
          continue;
        }
        if (text[i] === "\n") line++;
        if (text[i] === '"') {
          i++;
          break;
        }
        i++;
      }
      continue;
    }
    if (ch === "'") {
      const m = /^'(?:\\(?:.|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\})|[^'\\\n])'/.exec(text.slice(i));
      if (m) {
        i += m[0].length;
        continue;
      }
      i++;
      continue;
    }
    if (ch === "/" && i + 1 < n && text[i + 1] === "/") {
      const end = text.indexOf("\n", i);
      const stop = end === -1 ? n : end;
      const raw = text.slice(i, stop);
      let body;
      if ((raw.startsWith("///") && !raw.startsWith("////")) || raw.startsWith("//!")) {
        body = raw.slice(3).trim();
      } else {
        body = raw.slice(2).trim();
      }
      if (body) out.push({ line, text: body });
      i = stop;
      continue;
    }
    if (ch === "/" && i + 1 < n && text[i + 1] === "*") {
      const startLine = line;
      const start = i;
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (text[i] === "\n") {
          line++;
          i++;
        } else if (text[i] === "/" && i + 1 < n && text[i + 1] === "*") {
          depth++;
          i += 2;
        } else if (text[i] === "*" && i + 1 < n && text[i + 1] === "/") {
          depth--;
          i += 2;
        } else {
          i++;
        }
      }
      const raw = text.slice(start, i);
      const isDoc = (raw.startsWith("/**") && !raw.startsWith("/***")) || raw.startsWith("/*!");
      const body = raw.slice(isDoc ? 3 : 2, -2);
      pushBlockLines(out, startLine, body);
      continue;
    }
    if (ch === "\n") line++;
    i++;
  }
  return out;
}

function extractCLikeComments(text, isJs) {
  const out = [];
  const n = text.length;
  let i = 0;
  let line = 1;
  while (i < n) {
    const ch = text[i];
    if (ch === '"' || ch === "'" || (isJs && ch === "`")) {
      const quote = ch;
      i++;
      while (i < n) {
        if (text[i] === "\\") {
          if (i + 1 < n && text[i + 1] === "\n") line++;
          i += 2;
          continue;
        }
        if (text[i] === "\n") line++;
        if (text[i] === quote) {
          i++;
          break;
        }
        i++;
      }
      continue;
    }
    if (ch === "/" && i + 1 < n && text[i + 1] === "/") {
      const end = text.indexOf("\n", i);
      const stop = end === -1 ? n : end;
      const body = text.slice(i + 2, stop).trim();
      if (body) out.push({ line, text: body });
      i = stop;
      continue;
    }
    if (ch === "/" && i + 1 < n && text[i + 1] === "*") {
      const startLine = line;
      const end = text.indexOf("*/", i + 2);
      const stop = end === -1 ? n : end + 2;
      const raw = text.slice(i, stop);
      line += countNewlines(text, i, stop);
      const isDoc = raw.startsWith("/**") && !raw.startsWith("/***");
      const body = raw.slice(isDoc ? 3 : 2, end === -1 ? undefined : -2);
      pushBlockLines(out, startLine, body);
      i = stop;
      continue;
    }
    // JavaScript / TypeScript の正規表現リテラルをスキップする。
    if (isJs && ch === "/") {
      let j = i - 1;
      while (j >= 0 && (text[j] === " " || text[j] === "\t")) j--;
      if (j < 0 || "(=,[!&|?:;{}\n".includes(text[j])) {
        let k = i + 1;
        let inClass = false;
        let found = false;
        while (k < n && text[k] !== "\n") {
          if (text[k] === "\\") {
            k += 2;
            continue;
          }
          if (text[k] === "[") inClass = true;
          else if (text[k] === "]") inClass = false;
          else if (text[k] === "/" && !inClass) {
            found = true;
            k++;
            break;
          }
          k++;
        }
        if (found) {
          i = k;
          continue;
        }
      }
    }
    if (ch === "\n") line++;
    i++;
  }
  return out;
}

function extractLuauComments(text) {
  const out = [];
  const n = text.length;
  let i = 0;
  let line = 1;
  while (i < n) {
    const ch = text[i];
    if (ch === '"' || ch === "'") {
      const quote = ch;
      i++;
      while (i < n) {
        if (text[i] === "\\") {
          i += 2;
          continue;
        }
        if (text[i] === "\n") line++;
        if (text[i] === quote) {
          i++;
          break;
        }
        i++;
      }
      continue;
    }
    if (ch === "-" && i + 1 < n && text[i + 1] === "-") {
      const startLine = line;
      const m = /^--\[(=*)\[/.exec(text.slice(i));
      if (m) {
        const endPat = `]${m[1]}]`;
        const endIdx = text.indexOf(endPat, i + m[0].length);
        const stop = endIdx === -1 ? n : endIdx;
        const body = text.slice(i + m[0].length, stop);
        line += countNewlines(body, 0, body.length);
        pushBlockLines(out, startLine, body);
        i = endIdx === -1 ? n : endIdx + endPat.length;
        continue;
      }
      const end = text.indexOf("\n", i);
      const stop = end === -1 ? n : end;
      const raw = text.slice(i, stop);
      const body = raw.startsWith("---") ? raw.slice(3).trim() : raw.slice(2).trim();
      if (body) out.push({ line, text: body });
      i = stop;
      continue;
    }
    if (ch === "\n") line++;
    i++;
  }
  return out;
}

function extractHashComments(text) {
  const out = [];
  const lines = text.split("\n");
  for (let idx = 0; idx < lines.length; idx++) {
    const lineText = lines[idx];
    const trimmed = lineText.trim();
    if (idx === 0 && trimmed.startsWith("#!")) continue;
    if (trimmed.startsWith("#")) {
      const body = trimmed.slice(1).trim();
      if (body) out.push({ line: idx + 1, text: body });
      continue;
    }
    let quote = null;
    let escaped = false;
    for (let j = 0; j < lineText.length; j++) {
      const ch = lineText[j];
      if (escaped) {
        escaped = false;
        continue;
      }
      if (ch === "\\") {
        escaped = true;
        continue;
      }
      if (quote) {
        if (ch === quote) quote = null;
      } else if (ch === '"' || ch === "'") {
        quote = ch;
      } else if (ch === "#") {
        const body = lineText.slice(j + 1).trim();
        if (body) out.push({ line: idx + 1, text: body });
        break;
      }
    }
  }
  return out;
}

function countNewlines(str, start, end) {
  let count = 0;
  for (let i = start; i < end; i++) {
    if (str[i] === "\n") count++;
  }
  return count;
}

/**
 * 抽出したコメント行に対して用語およびスペース規則を検査する。
 * @param {string} relPath
 * @param {Array<{ line: number, text: string }>} comments
 * @param {Array<{ category: string, use: string, pattern: string, regex: RegExp, except: string[] }>} compiledRules
 * @param {{ allowedLines?: Set<number> }} [options]
 */
export function checkComments(relPath, comments, compiledRules, options = {}) {
  const issues = [];
  const allowed = options.allowedLines;
  for (const { line, text } of comments) {
    if (allowed && !allowed.has(line)) continue;
    if (!HAS_JA.test(text)) continue;

    // 先頭の SAFETY: や ponytail: 等を除去してから検査する。
    const withoutPrefix = text.replace(DIRECTIVE_PREFIX, "").trim();
    const clean = stripInlineCode(withoutPrefix);
    if (!HAS_JA.test(clean)) continue;

    for (const rule of compiledRules) {
      if (rule.except.some((prefix) => relPath.startsWith(prefix))) continue;
      const m = rule.regex.exec(clean);
      if (m) {
        issues.push({
          file: relPath,
          line,
          kind: "term",
          rule: `${rule.category}:${rule.use}`,
          match: m[0],
          expected: rule.use,
          snippet: text,
        });
      }
    }

    const latinMatch = TOUCHING_LATIN.exec(clean);
    if (latinMatch) {
      issues.push({
        file: relPath,
        line,
        kind: "spacing_latin",
        rule: "spacing:japanese-latin",
        match: latinMatch[0],
        expected: "和欧文間に半角スペースを入れる",
        snippet: text,
      });
    }

    const numMatch = SPACED_NUMBER.exec(clean);
    if (numMatch) {
      issues.push({
        file: relPath,
        line,
        kind: "spacing_number",
        rule: "spacing:japanese-number",
        match: numMatch[0],
        expected: "和数間に半角スペースを入れない",
        snippet: text,
      });
    }
  }
  return issues;
}

export function isTargetFile(relPath) {
  const normalized = relPath.replaceAll("\\", "/");
  if (
    normalized.startsWith("packages/libpanther/vendor/") ||
    normalized.startsWith("target/") ||
    normalized.includes("/target/") ||
    normalized.startsWith("node_modules/") ||
    normalized.includes("/node_modules/")
  ) {
    return false;
  }
  if (normalized.endsWith("routeTree.gen.ts")) return false;
  return TARGET_EXTS.has(extname(normalized));
}

/**
 * `--unified=0` 形式の `git diff` 出力から、ファイルごとの追加・変更行番号マップを返す。
 * @param {string} diffOutput
 * @returns {Map<string, Set<number>>}
 */
export function parseGitDiffAddedLines(diffOutput) {
  const map = new Map();
  let currentFile = null;
  for (const line of diffOutput.split("\n")) {
    if (line.startsWith("+++ b/")) {
      currentFile = line.slice(6).trim();
      if (!map.has(currentFile)) map.set(currentFile, new Set());
      continue;
    }
    if (line.startsWith("@@ ") && currentFile) {
      const m = /\+(\d+)(?:,(\d+))?/.exec(line);
      if (!m) continue;
      const start = Number(m[1]);
      const count = m[2] === undefined ? 1 : Number(m[2]);
      const set = map.get(currentFile);
      for (let i = 0; i < count; i++) set.add(start + i);
    }
  }
  return map;
}

const GIT_OPTS = { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 };

function listTrackedTargets() {
  const out = execFileSync("git", ["ls-files"], GIT_OPTS);
  return out
    .split("\n")
    .map((s) => s.trim())
    .filter((s) => s && isTargetFile(s));
}

function getDiffTargets(baseRef) {
  const args = ["diff", "--unified=0", "--no-color"];
  if (baseRef) args.push(baseRef);
  else args.push("HEAD");
  const diffOut = execFileSync("git", args, GIT_OPTS);
  const map = parseGitDiffAddedLines(diffOut);
  // 未追跡の新規対象ファイルも全行検査対象に含める（巨大なビルド成果物は除外する）。
  const untracked = execFileSync(
    "git",
    [
      "ls-files",
      "--others",
      "--exclude-standard",
      "--",
      ":!target",
      ":!**/target",
      ":!node_modules",
      ":!**/node_modules",
    ],
    GIT_OPTS,
  )
    .split("\n")
    .map((s) => s.trim())
    .filter((s) => s && isTargetFile(s));
  for (const f of untracked) {
    if (!map.has(f)) map.set(f, null);
  }
  return map;
}

function parseCliArgs(argv) {
  const opts = { diff: false, baseRef: null, summary: false, files: [] };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--diff") {
      opts.diff = true;
      if (argv[i + 1] && !argv[i + 1].startsWith("--")) {
        opts.baseRef = argv[++i];
      }
    } else if (arg === "--summary") {
      opts.summary = true;
    } else if (arg === "--files") {
      while (argv[i + 1] && !argv[i + 1].startsWith("--")) {
        opts.files.push(argv[++i]);
      }
    } else if (!arg.startsWith("--")) {
      opts.files.push(arg);
    }
  }
  return opts;
}

function main() {
  const opts = parseCliArgs(process.argv.slice(2));
  const { compiled } = loadDictionary();
  const issues = [];

  if (opts.diff) {
    const diffMap = getDiffTargets(opts.baseRef);
    for (const [relPath, allowedLines] of diffMap.entries()) {
      if (!isTargetFile(relPath)) continue;
      const absPath = resolve(ROOT, relPath);
      let content;
      try {
        content = readFileSync(absPath, "utf8");
      } catch {
        continue;
      }
      const comments = extractComments(relPath, content);
      issues.push(
        ...checkComments(relPath, comments, compiled, {
          allowedLines: allowedLines ?? undefined,
        }),
      );
    }
  } else {
    const targets =
      opts.files.length > 0
        ? opts.files
            .map((p) => relative(ROOT, resolve(process.cwd(), p)).replaceAll("\\", "/"))
            .filter(isTargetFile)
        : listTrackedTargets();
    for (const relPath of targets) {
      const content = readFileSync(resolve(ROOT, relPath), "utf8");
      const comments = extractComments(relPath, content);
      issues.push(...checkComments(relPath, comments, compiled));
    }
  }

  if (opts.summary) {
    printSummary(issues);
    process.exit(0);
  }

  for (const issue of issues) {
    console.log(
      `${issue.file}:${issue.line} [${issue.rule}] "${issue.match}" -> ${issue.expected}`,
    );
  }
  if (issues.length > 0) {
    console.error(`\n違反件数: ${issues.length}件`);
    process.exit(1);
  }
  console.log("ok (違反なし)");
}

function printSummary(issues) {
  const byKind = new Map();
  const byRule = new Map();
  const byArea = new Map();
  const byFile = new Map();
  for (const issue of issues) {
    byKind.set(issue.kind, (byKind.get(issue.kind) ?? 0) + 1);
    byRule.set(issue.rule, (byRule.get(issue.rule) ?? 0) + 1);
    const area = issue.file.startsWith("apps/nyaw/plugins/")
      ? "apps/nyaw/plugins"
      : issue.file.split("/").slice(0, 2).join("/");
    byArea.set(area, (byArea.get(area) ?? 0) + 1);
    byFile.set(issue.file, (byFile.get(issue.file) ?? 0) + 1);
  }
  console.log(`総違反件数: ${issues.length}件`);
  console.log("\n種別内訳:");
  for (const [k, v] of [...byKind.entries()].sort((a, b) => b[1] - a[1])) {
    console.log(`  ${k.padEnd(18)} ${String(v).padStart(5)}件`);
  }
  console.log("\nエリア別内訳:");
  for (const [k, v] of [...byArea.entries()].sort((a, b) => b[1] - a[1])) {
    console.log(`  ${k.padEnd(24)} ${String(v).padStart(5)}件`);
  }
  console.log("\n上位25ルール:");
  for (const [k, v] of [...byRule.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25)) {
    console.log(`  ${k.padEnd(36)} ${String(v).padStart(5)}件`);
  }
  console.log("\n上位20ファイル:");
  for (const [k, v] of [...byFile.entries()].sort((a, b) => b[1] - a[1]).slice(0, 20)) {
    console.log(`  ${String(v).padStart(4)}件  ${k}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main();
}
