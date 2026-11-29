// 図の見た目の値を読む。色はウェブサイトと同じ Catppuccin（ライトは Latte、ダークは Frappé）を
// apps/web/src/styles.css から、寸法はアプリのデザイントークン（tokens.json）から読む。

import { readFileSync } from "node:fs";

export const STYLES_URL = new URL("../../apps/web/src/styles.css", import.meta.url);
export const TOKENS_URL = new URL("../../apps/nyaw/crates/design/tokens.json", import.meta.url);

export function loadTokens() {
  return JSON.parse(readFileSync(TOKENS_URL, "utf8"));
}

const DECLARATION =
  /--([\w-]+):\s*(?:light-dark\(\s*(#[\da-f]{6}),\s*(#[\da-f]{6})\s*\)|var\(--([\w-]+)\))\s*;/gi;

// テーマ（"light" か "dark"）で、styles.css の変数名（"card"、"ctp-blue" など）の色を返す関数を作る。
// 値が色の組（light-dark）か、ほかの変数の参照である宣言だけを読む。
export function theme(mode) {
  const declarations = new Map();
  for (const [, name, light, dark, reference] of readFileSync(STYLES_URL, "utf8").matchAll(
    DECLARATION,
  )) {
    if (!declarations.has(name))
      declarations.set(name, reference ?? { color: mode === "light" ? light : dark });
  }
  const resolve = (name) => {
    const value = declarations.get(name);
    if (!value) throw new Error(`styles.css にない色: --${name}`);
    return typeof value === "string" ? resolve(value) : value.color;
  };
  return resolve;
}
