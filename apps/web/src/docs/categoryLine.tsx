import { useCallback, useLayoutEffect, useRef, useState } from "react";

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

/** 線の上端。カテゴリの行の上端からの位置（px）。アイコン（下の縁は 26px）から離して始める */
export const LINE_TOP = 32;
/** 点の中心の、項目の上端からの位置（px） */
const DOT_MIDDLE = 18;
/** カテゴリの行の高さ（px）。ROW の上下の余白と 1 行分の文字の高さ */
const CATEGORY_ROW = 36;

/**
 * カテゴリの中で点を持つ項目（入れ子のカテゴリの中を含む）の、画面の上からの並び（項目の $id）と、線の始まり
 * から各点の中心までの距離（px）。行は折り返すことがあり、入れ子のカテゴリは開閉するので、実際の配置から測る。
 * 開閉の動きの途中の入れ子のカテゴリのパネルの中の点は、パネルの下端（の行の点の位置）より下に置かない。閉じていく入れ子の
 * カテゴリの中を線が指すときは、線がパネルと一緒に縮み、閉じ終えるとそのカテゴリの点に重なる。
 * `initial` は、測るまで（サーバーの描画とハイドレーション）の並び。戻り値の `measure` は、入れ子のカテゴリを
 * 開閉したときに、画面を描く前に測り直す（線の先がその描画のうちに新しい並びの点へ向かう）
 */
export function useFlatStops(open: boolean, initial: () => string[]) {
  const ref = useRef<HTMLDivElement>(null);
  const [ids, setIds] = useState<string[]>(initial);
  const [stops, setStops] = useState<number[]>([]);
  const remeasure = useRef(() => {});
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const top = el.getBoundingClientRect().top;
      const items = [...el.querySelectorAll<HTMLElement>("li[data-nav-item]")];
      const nextIds = items.map((item) => item.dataset.navItem ?? "");
      const next = items.map((item) => {
        let middle = item.getBoundingClientRect().top - top + DOT_MIDDLE;
        // このカテゴリ自身のパネルは除く（閉じる動きの間は、線を CategoryLine の maxHeight で縮める）
        for (
          let panel = item.parentElement?.closest("[data-nav-panel]");
          panel && el.contains(panel) && panel.parentElement !== el;
          panel = panel.parentElement?.closest("[data-nav-panel]")
        ) {
          const box = panel.getBoundingClientRect();
          // 入れ子のカテゴリの行が折り返して高いときは、閉じきったときにその行の点に着くよう、高い分を
          // パネルの開き具合に応じて引く
          const row =
            box.top - (panel.closest("li[data-nav-item]")?.getBoundingClientRect().top ?? 0);
          const closed = panel.scrollHeight ? 1 - box.height / panel.scrollHeight : 1;
          const excess = Math.max(0, row - CATEGORY_ROW) * Math.max(0, closed);
          middle = Math.min(middle, box.bottom - top - DOT_MIDDLE - excess);
        }
        return middle - LINE_TOP;
      });
      setIds((previous) => (previous.join() === nextIds.join() ? previous : nextIds));
      setStops((previous) => (previous.join() === next.join() ? previous : next));
    };
    remeasure.current = measure;
    measure();
    // 大きさの変化（入れ子のカテゴリの開閉の動き、折り返し）と、項目の出し入れ（開閉）で測り直す
    const resize = new ResizeObserver(measure);
    resize.observe(el);
    const mutation = new MutationObserver(measure);
    mutation.observe(el, { childList: true, subtree: true });
    return () => {
      resize.disconnect();
      mutation.disconnect();
      remeasure.current = () => {};
    };
  }, [open]);
  const measure = useCallback(() => remeasure.current(), []);
  return { ref, ids, stops, measure };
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
