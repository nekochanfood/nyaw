import { useLayoutEffect, useRef, useState } from "react";

/*
  目次の線と、カテゴリの中の項目の寸法（px）。線と点は項目のボタンの中に置き、点の中心はカテゴリのアイコンの中心の
  真下にする。行の高さは 36px で、点の中心は行の上端から 18px
*/
/** 行の左端の余白。いちばん外の項目 */
const PADDING = 12;
/** カテゴリが 1 つ深くなるごとの、線の x 座標の差 */
export const STEP = 24;
/** 線と点の中心の x 座標。`depth` は、中の項目を並べるカテゴリの深さ（いちばん外が 0） */
export const lineX = (depth: number) => PADDING + 8 + depth * STEP;
/** カテゴリの中の項目の、行の左端の余白。点の右に間を空けてアイコンを置く */
export const childPadding = (depth: number) => lineX(depth) + 16;
/** いちばん外の項目の、行の左端の余白 */
export const OUTER_PADDING = PADDING;

/** 線の上端。カテゴリの行の上端からの位置（px）。アイコン（下の縁は 26px）から離して始める */
const LINE_TOP = 32;
/** 点の中心の、項目の上端からの位置（px） */
const DOT_MIDDLE = 18;
/** カテゴリの行の高さ（px）。ROW の上下の余白と 1 行分の文字の高さ */
const CATEGORY_ROW = 36;
const lineInset = (top: number) => top + CATEGORY_ROW - LINE_TOP;

/*
  親の線が、入れ子のカテゴリの線へ曲がる形。親の点から DROP だけ真っ直ぐ下りて、半径 BEND の角で右へ曲がり、RUN だけ
  横へ進んで、また角で下へ曲がる。横の幅は 2 * BEND + RUN = STEP になる。横へ進む所は、カテゴリの行と最初の項目の
  間（行の下端）に合わせる
*/
const BEND = 8;
const DROP = 10;
const RUN = STEP - 2 * BEND;
/** 曲がりの縦の長さと、線に沿った長さ */
const BEND_HEIGHT = DROP + 2 * BEND;
const BEND_LENGTH = DROP + Math.PI * BEND + RUN;
const BEND_PATH = `M2 1V${1 + DROP}A${BEND} ${BEND} 0 0 0 ${2 + BEND} ${1 + DROP + BEND}H${2 + BEND + RUN}A${BEND} ${BEND} 0 0 1 ${2 + STEP} ${1 + BEND_HEIGHT}`;

/**
 * カテゴリの線の形。縦線の上端（カテゴリの行の上端から）と、その手前の曲がりの長さ。`connected` は、親の線の
 * 点から曲がってつなぐか（入れ子のカテゴリで、開いているページがその中にあるとき）
 */
export const lineShape = (connected: boolean) =>
  connected ? { top: DOT_MIDDLE + BEND_HEIGHT, head: BEND_LENGTH } : { top: LINE_TOP, head: 0 };

/**
 * 線の始まりから、中の各項目の点の中心までの距離（px）。`top` と `head` は lineShape の値。行は折り返すことが
 * あるので、実際の配置から測る。閉じているカテゴリは項目を描かないので、空になる
 */
export function useStops(open: boolean, { top, head }: ReturnType<typeof lineShape>) {
  const ref = useRef<HTMLDivElement>(null);
  const [stops, setStops] = useState<number[]>([]);
  const [hasLineRoom, setHasLineRoom] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      setHasLineRoom(el.getBoundingClientRect().height > lineInset(top));
      const items = [...el.querySelectorAll<HTMLElement>(":scope > div > ul > li")];
      // offsetTop は、位置の基準の el から項目の上端まで
      const next = items.map((item) => head + item.offsetTop + DOT_MIDDLE - top);
      setStops((previous) => (previous.join() === next.join() ? previous : next));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, top, head]);
  return { ref, stops, hasLineRoom };
}

/**
 * カテゴリの線。線は 1 本で描く（曲がりと縦線の間は、同じ太さと丸い端でつなぐ）。区切ると、丸い端の間に隙間が見える。
 * 項目の後に置いて、項目の面より手前にする。`length` は線の始まりから先までの、曲がりを含めた長さ
 */
export function CategoryLine({
  x,
  shape: { top, head },
  length,
  bent,
}: {
  /** 縦線の中心の x 座標 */
  x: number;
  shape: ReturnType<typeof lineShape>;
  length: number;
  /** 曲がりを描くか（つなぐ形で、線を伸ばしているか、閉じる途中で縦線が残っているとき） */
  bent: boolean;
}) {
  return (
    <>
      {bent && (
        // 親の点から、縦線の上端へ曲がる。点の中心から下りて、右へ曲がり、また下へ向かう
        <svg
          aria-hidden
          data-category-bend
          className="pointer-events-none absolute fill-none stroke-progress"
          width={STEP + 4}
          height={BEND_HEIGHT + 3}
          strokeWidth={2}
          strokeLinecap="round"
          style={{ left: x - STEP - 2, top: DOT_MIDDLE - 1 }}
        >
          <path d={BEND_PATH} strokeDasharray={`${Math.min(length, head)} 1000`} />
        </svg>
      )}
      <span
        aria-hidden
        data-category-line
        className="pointer-events-none absolute w-0.5 rounded-full bg-progress [corner-shape:round]"
        style={{
          left: x - 1,
          top,
          height: Math.max(0, length - head),
          // パネルの高さを超えない。開閉の動きの途中も、パネルの下端と一緒に動く
          maxHeight: `calc(100% - ${lineInset(top)}px)`,
        }}
      />
    </>
  );
}
