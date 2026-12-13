import { cx } from "@/ui/variants";

/**
 * 点の状態。`current` は読んでいる（開いている）項目、`lit` はそこまでの項目、`next` は次の項目、
 * `ahead` はその先の項目
 */
export type DotState = "current" | "lit" | "next" | "ahead";

const SHAPES: Record<DotState, string> = {
  // ほかの点と同じ大きさのまま、周りを薄く光らせる
  current:
    "border-progress bg-progress shadow-[0_0_0_3px_color-mix(in_oklab,var(--progress)_25%,transparent)]",
  lit: "border-progress bg-progress",
  next: "border-dim",
  ahead: "scale-60 border-dim bg-dim",
};

/** 点の半径（px） */
export const DOT_RADIUS = 5;

/** 線の先が点の縁に届いたとみなす、点の手前の距離（点の間隔を 1 とする） */
const DOT_REACH = 0.1;

/**
 * 線の先が `position`（整数部は点の番号。-1 は線の始まり）にあるときの、点灯している最後の点。線が届くまで
 * 点灯させない。先に点灯させると、点が線の終わりを覆い、止まる前の緩やかな動きが見えない
 */
export const reachedDot = (position: number) => Math.floor(position + DOT_REACH);

/**
 * 位置 `position`（整数部は点の番号。-1 は線の始まり）での線の長さ。`stops` は線の始まりから各点の中心
 * までの距離で、間の位置は前後の距離を按分する
 */
export function lineLength(stops: number[], position: number) {
  const at = (index: number) => (index < 0 ? 0 : (stops[Math.min(index, stops.length - 1)] ?? 0));
  const lower = Math.floor(position);
  return at(lower) + (at(lower + 1) - at(lower)) * (position - lower);
}

/** `current`（なければ -1）の位置から見た、`index` 番目の点の状態 */
export const dotState = (index: number, current: number): DotState =>
  index === current
    ? "current"
    : index < current
      ? "lit"
      : index === current + 1
        ? "next"
        : "ahead";

/**
 * 左の目次のカテゴリの中の、`index` 番目の点の状態。項目は深さに関わらず同じ列に点を並べるので、入れ子の
 * カテゴリの線と親の線を 1 本の線として扱う。
 *
 * - `reached`: このカテゴリの線が点灯させた最後の点（reachedDot の値。線がこのカテゴリの中になければ負）
 * - `stop`: このカテゴリの線の始まりから、この点の中心までの距離（px。まだ測っていなければ undefined）
 * - `reach`: 親の線が、このカテゴリの線の始まりからどこまで来ているか（px）。親の線がこのカテゴリを通り越して
 *   先へ伸びるとき、中の点はその線の下にあるので、届いた点を塗る
 * - `continues`: この点が入れ子のカテゴリで、線がその点から中の項目へ続いている
 * - `nextInside`: 線の先の点の次の点が、線の先の入れ子のカテゴリの中にある
 */
export function categoryDotState({
  index,
  reached,
  stop,
  reach,
  continues,
  nextInside,
}: {
  index: number;
  reached: number;
  stop: number | undefined;
  reach: number;
  continues: boolean;
  nextInside: boolean;
}): DotState {
  if (reached < 0) return stop !== undefined && reach >= stop - DOT_RADIUS ? "lit" : "ahead";
  const state = dotState(index, reached);
  // 線が入れ子のカテゴリの点を通り越して中へ続くなら、その点は通り過ぎた点にする
  if (state === "current" && continues) return "lit";
  // 次の点が入れ子のカテゴリの中にあるなら、同じ列に次の点を 2 つ並べない
  if (state === "next" && nextInside) return "ahead";
  return state;
}

/** 目次と見出しの一覧の点（直径 10px）の見た目 */
export const dotClass = (state: DotState, className?: string) =>
  cx(
    "block size-2.5 shrink-0 rounded-full border-2 transition-[background-color,border-color,scale,box-shadow] duration-(--duration-quick) motion-reduce:transition-none",
    SHAPES[state],
    className,
  );
