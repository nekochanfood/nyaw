import { useLayoutEffect, useRef, useState } from "react";

/*
  目次の線と、カテゴリの中の項目の寸法（px）。線と点は項目のボタンの中に置き、点の中心はいちばん外のカテゴリの
  アイコンの中心の真下にする。入れ子のカテゴリでも、項目は深さに応じて右へずらさず、点と線は同じ列に並べる。
  行の高さは 36px で、点の中心は行の上端から 18px
*/
/** 行の左端の余白。いちばん外の項目 */
export const OUTER_PADDING = 12;
/** 線と点の中心の x 座標。カテゴリの深さに関わらず同じ */
export const LINE_X = OUTER_PADDING + 8;
/** カテゴリの中の項目の、行の左端の余白。カテゴリの深さに関わらず同じにし、点の右に間を空けてアイコンを置く */
export const CHILD_PADDING = LINE_X + 16;

/** いちばん外のカテゴリの線の上端。カテゴリの行の上端からの位置（px）。アイコン（下の縁は 26px）から離して始める */
const LINE_TOP = 32;
/** 点の中心の、項目の上端からの位置（px） */
const DOT_MIDDLE = 18;
/** カテゴリの行の高さ（px）。ROW の上下の余白と 1 行分の文字の高さ */
const CATEGORY_ROW = 36;

/**
 * カテゴリの線の上端（カテゴリの行の上端から）。いちばん外のカテゴリは、アイコンから離して始める。入れ子のカテゴリは、
 * 親の線と同じ列にあるので、親の線の上にある自分の点の中心から始め、親の線をまっすぐ延ばして 1 本のつながりにする
 */
export const lineTop = (nested: boolean) => (nested ? DOT_MIDDLE : LINE_TOP);

/**
 * 線の始まりから、中の各項目の点の中心までの距離（px）。`top` は lineTop の値。行は折り返すことがあるので、
 * 実際の配置から測る。閉じているカテゴリは項目を描かないので、空になる
 */
export function useStops(open: boolean, top: number) {
  const ref = useRef<HTMLDivElement>(null);
  const [stops, setStops] = useState<number[]>([]);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const items = [...el.querySelectorAll<HTMLElement>(":scope > div > ul > li")];
      // offsetTop は、位置の基準の el から項目の上端まで
      const next = items.map((item) => item.offsetTop + DOT_MIDDLE - top);
      setStops((previous) => (previous.join() === next.join() ? previous : next));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, top]);
  return { ref, stops };
}

/**
 * カテゴリの線。項目の後に置いて、項目の面より手前にする。`length` は線の始まりから先までの長さ
 */
export function CategoryLine({ top, length }: { top: number; length: number }) {
  return (
    <span
      aria-hidden
      data-category-line
      className="pointer-events-none absolute w-0.5 rounded-full bg-progress [corner-shape:round]"
      style={{
        left: LINE_X - 1,
        top,
        height: Math.max(0, length),
        // パネルの高さを超えない。開閉の動きの途中も、パネルの下端と一緒に縮み、閉じると消える
        maxHeight: `calc(100% - ${CATEGORY_ROW}px)`,
      }}
    />
  );
}
