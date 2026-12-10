import type { Node } from "fumadocs-core/page-tree";
import { createContext, type ReactNode, useContext, useEffect, useRef, useState } from "react";

import { lineDelays } from "@/docs/linePlan";
import { lineDuration, useSteppedValue } from "@/docs/tween";

/*
  目次の線の動かし方。線は、ページを移っても、カテゴリを開いても、1 本のつながりとしてたどる。カテゴリごとに
  線を持つので、動き出すまでの待ち時間で順番をつける（同じときに 2 本が動かない）
*/

/** ページを移る間の、各カテゴリの線が動き出すまでの待ち時間（ms）を読む関数（effect 内から呼ぶ） */
const DelayReaderContext = createContext<(id: string) => number>(() => 0);

/**
 * 親のカテゴリが開くのと同時に作られた中のカテゴリが、線を伸ばし始めるまでの待ち時間（ms）。親の線が点に着いて
 * から、その点につなげて伸ばすため。最初の描画と、開いたあとの中のカテゴリは null（待たない）
 */
const IntroContext = createContext<number | null>(null);

/** 余裕として、動きが終わってから待つ時間（ms） */
const SETTLE = 100;

/**
 * 一覧の中のカテゴリへ、ページを移るときの線の順番（linePlan.ts）を渡す。ページを移ったら前のページとの間で
 * 順番を決め、動きが終わったら外す（そのあとの開閉の操作を待たせない）
 */
export function LineMotionProvider({
  nodes,
  url,
  children,
}: {
  nodes: Node[];
  url: string;
  children: ReactNode;
}) {
  const planRef = useRef<{
    url: string;
    delays: Map<string, number>;
    total: number;
    ends: Map<string, number>;
  }>({ url, delays: new Map(), total: 0, ends: new Map() });

  const ensurePlan = () => {
    const prev = planRef.current;
    if (prev.url !== url) {
      const next = lineDelays(nodes, prev.url, url, prev.ends, Date.now());
      planRef.current = { url, ...next };
    }
    return planRef.current;
  };

  const readDelay = (id: string) => ensurePlan().delays.get(id) ?? 0;

  useEffect(() => {
    const plan = ensurePlan();
    if (!plan.total) return;
    const timer = setTimeout(() => {
      planRef.current = {
        url: planRef.current.url,
        delays: new Map(),
        total: 0,
        ends: new Map(),
      };
    }, plan.total + SETTLE);
    return () => clearTimeout(timer);
  });

  return <DelayReaderContext.Provider value={readDelay}>{children}</DelayReaderContext.Provider>;
}

/**
 * カテゴリの線の位置（点の番号。整数部は点で、-1 は線の始まり）。開いているページ `current` が変わったら、
 * 前の位置から送る。閉じている間は線の始まりまで戻し、次に開くときに伸ばし直す。
 *
 * 動き出すまで待つのは、親の線が動き終わってからにするため。親が開くのと同時に作られたなら親の線が着いて
 * から、ページを移るときは linePlan.ts の順にする。`reveal` は、最初の描画のあとに開いたときに呼ぶ
 * （中のカテゴリは、このとき作られる）。`childIntro` は、中のカテゴリへ渡す待ち時間
 */
export function useLineMotion(id: string, open: boolean, current: number) {
  const intro = useContext(IntroContext);
  const readPlanned = useContext(DelayReaderContext);
  const position = useSteppedValue(
    open ? current : -1,
    () => intro ?? readPlanned(id),
    intro === null ? undefined : -1,
  );
  const delay = intro ?? 0;
  // 線が点に着くまでの時間。中のカテゴリは、これが過ぎてから伸ばす
  const drawing = delay + (current >= 0 ? lineDuration(current + 1) : 0);
  const [revealed, setRevealed] = useState(false);
  useEffect(() => {
    if (!revealed) return;
    const timer = setTimeout(() => setRevealed(false), drawing + SETTLE);
    return () => clearTimeout(timer);
  }, [revealed, drawing]);
  return {
    position,
    reveal: () => setRevealed(true),
    childIntro: revealed || intro !== null ? drawing : null,
  };
}

/** 中のカテゴリへ、`useLineMotion` の `childIntro` を渡す */
export const LineIntro = IntroContext.Provider;
