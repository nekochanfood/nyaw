import type { Node } from "fumadocs-core/page-tree";

import { lineDuration, MAX_LINE_DURATION } from "@/docs/tween";

/** `node` が `url` のページ、または `url` のページを含むカテゴリか */
export const contains = (node: Node, url: string): boolean =>
  node.type === "page"
    ? node.url === url
    : node.type === "folder" &&
      (node.index?.url === url || node.children.some((child) => contains(child, url)));

/**
 * 入れ子のカテゴリから、それを並べる親のカテゴリへ伝える線の様子。左の目次の項目は深さに関わらず同じ列に点を
 * 並べるので、親の線と中の線を 1 本の線として見せるために、親はこれで自分の点の見た目を決める
 */
export type Flow = {
  /** 線がこのカテゴリの点で終わらず、中の項目へ続いている */
  continues: boolean;
  /** 線の先の点の次の点が、このカテゴリの中にある */
  hasNext: boolean;
};

export const NO_FLOW: Flow = { continues: false, hasNext: false };

/**
 * 線が止まっているときの、`node` の線の様子（`url` のページを開いたとき）。開いているページを含むカテゴリは
 * 開くので、中のカテゴリが描かれて様子を伝えてくるまで（サーバーの描画とハイドレーションの間）は、これを使う
 */
export function restingFlow(node: Node, url: string): Flow {
  if (node.type !== "folder") return NO_FLOW;
  const current = node.children.findIndex((child) => contains(child, url));
  if (current < 0) return NO_FLOW;
  return {
    continues: true,
    hasNext:
      current < node.children.length - 1 || restingFlow(node.children[current]!, url).hasNext,
  };
}

/**
 * ページを `from` から `to` に移すとき、各カテゴリの線が動き出すまでの待ち時間（ms。カテゴリの `$id` で引く）。
 * 線を 1 本のつながりとしてたどるため、動きを 1 つずつ順に行う。縮む動き（開いているページが前へ移る、
 * カテゴリから出る）は、深いカテゴリから先に行う。そのあとの伸びる動き（後ろへ移る、カテゴリに入る）は、
 * 浅いカテゴリから先に行う。動かないカテゴリは含まない。
 *
 * 前の移動で動いたまま target が変わらずに動き続けるカテゴリがある場合は、それが終わってから始める
 */
export function lineDelays(
  nodes: Node[],
  from: string,
  to: string,
  prevEnds: ReadonlyMap<string, number> = new Map(),
  now = 0,
) {
  const moves: { id: string; depth: number; steps: number }[] = [];
  const visit = (list: Node[], depth: number) => {
    for (const node of list) {
      if (node.type !== "folder") continue;
      const before = node.children.findIndex((child) => contains(child, from));
      const after = node.children.findIndex((child) => contains(child, to));
      if (before !== after) moves.push({ id: node.$id ?? "", depth, steps: after - before });
      visit(node.children, depth + 1);
    }
  };
  visit(nodes, 0);
  const ordered = [
    ...moves.filter((move) => move.steps < 0).sort((a, b) => b.depth - a.depth),
    ...moves.filter((move) => move.steps > 0).sort((a, b) => a.depth - b.depth),
  ];
  const movingIds = new Set(ordered.map((move) => move.id));
  let baseDelay = 0;
  const ends = new Map<string, number>();
  for (const [id, end] of prevEnds) {
    if (!movingIds.has(id) && end > now) {
      baseDelay = Math.max(baseDelay, end - now);
      ends.set(id, end);
    }
  }
  const delays = new Map<string, number>();
  let elapsed = baseDelay;
  for (const move of ordered) {
    delays.set(move.id, elapsed);
    const retargeted = (prevEnds.get(move.id) ?? 0) > now;
    elapsed += retargeted ? MAX_LINE_DURATION : lineDuration(move.steps);
    ends.set(move.id, now + elapsed);
  }
  return { delays, total: ordered.length ? elapsed : baseDelay, ends };
}
