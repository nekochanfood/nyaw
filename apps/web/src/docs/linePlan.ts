import type { Node } from "fumadocs-core/page-tree";

import { lineDuration, MAX_LINE_DURATION } from "@/docs/tween";

/** `node` が `url` のページ、または `url` のページを含むカテゴリか */
export const contains = (node: Node, url: string): boolean =>
  node.type === "page"
    ? node.url === url
    : node.type === "folder" &&
      (node.index?.url === url || node.children.some((child) => contains(child, url)));

/** `nodes` の中で、`url` のページへ向かう道筋の項目の `$id`（浅いものから順に） */
export function pathTo(nodes: Node[], url: string): string[] {
  const node = nodes.find((child) => contains(child, url));
  if (!node) return [];
  return [node.$id ?? "", ...(node.type === "folder" ? pathTo(node.children, url) : [])];
}

/**
 * カテゴリの中で点を持つ項目の `$id` を、画面の上からの順（入れ子のカテゴリの項目は、そのカテゴリの直後）に
 * 並べる。`isOpen` は入れ子のカテゴリが開いているか
 */
export function flatIds(nodes: Node[], isOpen: (folder: Node) => boolean): string[] {
  return nodes.flatMap((node) => [
    node.$id ?? "",
    ...(node.type === "folder" && isOpen(node) ? flatIds(node.children, isOpen) : []),
  ]);
}

/**
 * 線の先の点。`ids`（flatIds の並び）のうち、`url` のページへ向かう道筋でいちばん深いものの番号。閉じた
 * カテゴリの中のページなら、そのカテゴリの点。道筋がこの中になければ -1（線の始まり）
 */
export function tipIndex(nodes: Node[], ids: readonly string[], url: string) {
  const path = pathTo(nodes, url);
  for (let depth = path.length - 1; depth >= 0; depth--) {
    const index = ids.indexOf(path[depth]!);
    if (index >= 0) return index;
  }
  return -1;
}

/**
 * 項目の並びが `previous` から `next` に変わったとき（入れ子のカテゴリの開閉）、線の位置 `position`（整数部は
 * 点の番号。-1 は線の始まり）を、同じ点を指す新しい並びの位置にする。なくなった項目（閉じたカテゴリの中）は、
 * その前にある残った項目（閉じたカテゴリ）の点にする
 */
export function remapPosition(
  previous: readonly string[],
  next: readonly string[],
  position: number,
) {
  const at = (index: number) => {
    for (let i = Math.min(index, previous.length - 1); i >= 0; i--) {
      const found = next.indexOf(previous[i]!);
      if (found >= 0) return found;
    }
    return -1;
  };
  const lower = Math.floor(position);
  const fraction = position - lower;
  return fraction ? at(lower) + (at(lower + 1) - at(lower)) * fraction : at(lower);
}

/**
 * ページを `from` から `to` に移すとき、各カテゴリ（いちばん外）の線が動き出すまでの待ち時間と、動く時間（ms。
 * カテゴリの `$id` で引く）。入れ子のカテゴリは線を持たず、いちばん外のカテゴリの線が中の項目の点まで
 * 1 本で伸び縮みする。線を 1 本のつながりとしてたどるため、動きを 1 つずつ順に行う。縮む動き（開いている
 * ページが前へ移る、カテゴリから出る）を先に、伸びる動き（後ろへ移る、カテゴリに入る）を後に行う。動かない
 * カテゴリは含まない。動く時間は、移る点の数から決める（入れ子のカテゴリは、どちらかのページを含むか、
 * 最初から開くものを開いているとみなす）。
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
  const isOpen = (folder: Node) =>
    contains(folder, from) ||
    contains(folder, to) ||
    (folder.type === "folder" && !!folder.defaultOpen);
  const moves: { id: string; order: number; steps: number }[] = [];
  nodes.forEach((node, order) => {
    if (node.type !== "folder") return;
    const ids = flatIds(node.children, isOpen);
    const before = tipIndex(node.children, ids, from);
    const after = tipIndex(node.children, ids, to);
    if (before !== after) moves.push({ id: node.$id ?? "", order, steps: after - before });
  });
  const ordered = [
    ...moves.filter((move) => move.steps < 0).sort((a, b) => b.order - a.order),
    ...moves.filter((move) => move.steps > 0).sort((a, b) => a.order - b.order),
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
  const durations = new Map<string, number>();
  let elapsed = baseDelay;
  for (const move of ordered) {
    delays.set(move.id, elapsed);
    const retargeted = (prevEnds.get(move.id) ?? 0) > now;
    const duration = retargeted ? MAX_LINE_DURATION : lineDuration(move.steps);
    durations.set(move.id, duration);
    elapsed += duration;
    ends.set(move.id, now + elapsed);
  }
  return { delays, durations, total: ordered.length ? elapsed : baseDelay, ends };
}
