// 図の見た目の値を読む。色は Catppuccin の Latte・Frappé の固定値（既存の図と同じ配色で、styles.css の
// oklch 化の影響を受けないようここに持つ）、寸法はアプリのデザイントークン（tokens.json）から読む。

import { readFileSync } from "node:fs";

export const STYLES_URL = new URL("../src/styles.css", import.meta.url);
export const TOKENS_URL = new URL("../../nyaw/crates/design/tokens.json", import.meta.url);

export function loadTokens() {
  return JSON.parse(readFileSync(TOKENS_URL, "utf8"));
}

const PALETTE = {
  light: {
    frame: "#dce0e8",
    card: "#eff1f5",
    "ctp-blue": "#1e66f5",
    "control-on-background": "#ccd0da",
    "neutral-border": "#9ca0b0",
    "neutral-text": "#4c4f69",
  },
  dark: {
    frame: "#232634",
    card: "#303446",
    "ctp-blue": "#8caaee",
    "control-on-background": "#414559",
    "neutral-border": "#737994",
    "neutral-text": "#c6d0f5",
  },
};

// テーマ（"light" か "dark"）で、色の役割名（"card"、"ctp-blue" など）の色を返す関数を作る。
export function theme(mode) {
  const colors = PALETTE[mode];
  if (!colors) throw new Error(`未知のテーマ: ${mode}`);
  return (name) => {
    const value = colors[name];
    if (!value) throw new Error(`図のパレットにない色: ${name}`);
    return value;
  };
}
