import type { Node } from "fumadocs-core/page-tree";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";

import { lineDelays } from "@/docs/linePlan";
import { lineDuration, useSteppedValue } from "@/docs/tween";

/*
  目次の線の動かし方。線は、ページを移っても、カテゴリを開いても、1 本のつながりとしてたどる。カテゴリごとに
  線を持つので、動き出すまでの待ち時間で順番をつける（同じときに 2 本が動かない）
*/

/** ページを移る間の、各カテゴリの線が動き出すまでの待ち時間（ms。カテゴリの $id で引く） */
const DelaysContext = createContext<Map<string, number>>(new Map());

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
  const [motion, setMotion] = useState<{
    url: string;
    delays: Map<string, number>;
    total: number;
    ends: Map<string, number>;
  }>(() => ({ url, delays: new Map(), total: 0, ends: new Map() }));
  if (motion.url !== url) {
    // oxlint-disable-next-line react/purity -- URL が変わったときだけ現在時刻を読む
    const plan = lineDelays(nodes, motion.url, url, motion.ends, Date.now());
    setMotion({ url, ...plan });
  }
  useEffect(() => {
    if (!motion.total) return;
    const timer = setTimeout(
      () =>
        setMotion((prev) => ({
          url: prev.url,
          delays: new Map(),
          total: 0,
          ends: new Map(),
        })),
      motion.total + SETTLE,
    );
    return () => clearTimeout(timer);
  }, [motion]);
  return <DelaysContext.Provider value={motion.delays}>{children}</DelaysContext.Provider>;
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
  const planned = useContext(DelaysContext).get(id) ?? 0;
  const delay = intro ?? planned;
  const position = useSteppedValue(
    open ? current : -1,
    planned,
    intro === null ? undefined : -1,
    intro,
  );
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
