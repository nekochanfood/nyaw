import type { TOCItemType } from "fumadocs-core/toc";
import type { ReactNode } from "react";

/*
  見出しの一覧（DocsToc、DocsBar）の、読み進めた位置の計算と、点をつなぐ線の形
*/

/** 一覧に出す見出し */
export type Heading = { id: string; url: string; depth: number; title: ReactNode };

/** 一覧に出す見出しの階層 */
const DEPTHS = [2, 3, 4];

/** 本文の目次（fumadocs の toc）から、一覧に出す見出しを取り出す */
export const outlineHeadings = (items: TOCItemType[]): Heading[] =>
  items
    .filter((item) => DEPTHS.includes(item.depth))
    .map(({ url, depth, title }) => ({ id: decodeURIComponent(url.slice(1)), url, depth, title }));

/** 点の半径（px） */
export const DOT_RADIUS = 5;
/** 項目の上端から点の中心まで（px）。項目の上の余白 6px と、行の高さ 20px の半分 */
export const DOT_CENTRE = 16;
/** 線の端を点の枠の内側へ入れる量（px）。点と線の間に隙間を見せない */
export const DOT_OVERLAP = 1.5;
/** 階層 1 つ分の字下げ（px） */
export const INDENT = 14;
/** 階層が変わる区間の角の丸み（px） */
const CORNER_RADIUS = 6;

/** 階層 `level`（いちばん浅い見出しが 0）の点の中心の x 座標 */
export const dotX = (level: number) => 8 + level * INDENT;

/**
 * 各見出しを読み始めるスクロール位置を、本文の末尾が画面に入る位置（`end`）に収める。`positions` は、
 * 見出しが読む位置に来るスクロール位置。末尾の見出しは、本文の下の余地が足りないと、`end` より先まで
 * スクロールしないと読む位置に来ない。そのままでは、下のフッターを最後まで送るまで点灯しないので、
 * 収まらない分を `end` の手前の区間に詰める。詰める区間は、はみ出した長さと同じにする
 */
export function fitPositions(positions: number[], end: number) {
  const last = positions.at(-1);
  // 本文が画面に収まるページでも、先頭では点灯させない
  const limit = Math.max(1, end);
  if (last === undefined || !Number.isFinite(last) || last <= limit) return positions;
  const start = Math.max(0, limit - (last - limit));
  const scale = (limit - start) / (last - start);
  return positions.map((position) =>
    position <= start ? position : start + (position - start) * scale,
  );
}

/**
 * 読み進めた位置。整数部は読んでいる見出しの番号、小数部は次の見出しまでの進み具合で、最初の見出しより
 * 前は -1。`tops` は各見出しの画面上の位置で、`line` より上に来た見出しを読んでいるとみなす
 */
export function readingPosition(tops: number[], line: number) {
  let current = -1;
  while (current + 1 < tops.length && tops[current + 1]! <= line) current++;
  if (current < 0 || current === tops.length - 1) return current;
  const span = tops[current + 1]! - tops[current]!;
  const ratio = span > 0 ? (line - tops[current]!) / span : 0;
  return current + Math.min(1, Math.max(0, ratio));
}

/**
 * 位置 `position`（整数部は点の番号。-1 は線の始まり）での線の長さ。`stops` は線の始まりから各点の中心
 * までの距離で、間の位置は前後の距離を按分する
 */
export function lineLength(stops: number[], position: number) {
  const at = (index: number) => (index < 0 ? 0 : (stops[Math.min(index, stops.length - 1)] ?? 0));
  const lower = Math.floor(position);
  return at(lower) + (at(lower + 1) - at(lower)) * (position - lower);
}

/**
 * 点の下の縁から次の点の上の縁までの線（高さ `height`）。階層が変わるときは、項目の境目で直角に曲げて
 * 角を丸める。横線が行の間の余白を通るので、折り返した見出しの文字に重ならない
 */
export function segmentPath(from: number, to: number, height: number) {
  if (from === to) return `M${from} 0V${height}`;
  // 項目の境目は、線の下端（次の点の上の縁）から、次の項目の上端までさかのぼった位置
  const bend = height - (DOT_CENTRE - DOT_RADIUS + DOT_OVERLAP);
  const direction = Math.sign(to - from);
  const radius = Math.max(0, Math.min(CORNER_RADIUS, Math.abs(to - from) / 2, bend, height - bend));
  return [
    `M${from} 0V${bend - radius}`,
    `Q${from} ${bend} ${from + direction * radius} ${bend}`,
    `H${to - direction * radius}`,
    `Q${to} ${bend} ${to} ${bend + radius}`,
    `V${height}`,
  ].join("");
}
