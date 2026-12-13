import type { Node } from "fumadocs-core/page-tree";
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import { lineDelays, remapPosition } from "@/docs/linePlan";
import { easeInOutCirc, lineDuration, tween } from "@/docs/tween";
import { reducedMotion } from "@/motion/reducedMotion";

/*
  目次の線の動かし方。線はいちばん外のカテゴリごとに 1 本で、入れ子のカテゴリの中の項目の点まで、途中で
  止まらずに伸び縮みする。ページを移るときは、カテゴリの線が動き出すまでの待ち時間で順番をつける（同じときに
  2 本が動かない）
*/

type Plan = { delays: Map<string, number>; durations: Map<string, number> };

/** ページを移る間の、各カテゴリの線が動き出すまでの待ち時間と動く時間（ms。カテゴリの $id で引く） */
const PlanContext = createContext<Plan>({ delays: new Map(), durations: new Map() });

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
    durations: Map<string, number>;
    total: number;
    ends: Map<string, number>;
  }>(() => ({ url, delays: new Map(), durations: new Map(), total: 0, ends: new Map() }));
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
          durations: new Map(),
          total: 0,
          ends: new Map(),
        })),
      motion.total + SETTLE,
    );
    return () => clearTimeout(timer);
  }, [motion]);
  return (
    <PlanContext.Provider value={{ delays: motion.delays, durations: motion.durations }}>
      {children}
    </PlanContext.Provider>
  );
}

/**
 * カテゴリの線の先の位置（整数部は `ids` の並びの点の番号。-1 は線の始まり）。`ids` はカテゴリの中で点を持つ
 * 項目の並び（入れ子のカテゴリの中を含む）、`tip` は線の先の点の番号。
 *
 * ページを移ったとき（`url` が変わる）と、線の始まりから伸ばすとき（カテゴリを開く）は、前の位置から送る。
 * 動き出すのは、linePlan.ts の順番で前のカテゴリの線が動き終わってから。入れ子のカテゴリの開閉で並びだけが
 * 変わったときは送らず、同じ点を指す位置にそのまま移す（開閉の動きの間の点の位置は、カテゴリの側で
 * パネルの下端に合わせる）
 */
export function useLineTip(id: string, ids: readonly string[], tip: number, url: string) {
  const plan = useContext(PlanContext);
  const delay = plan.delays.get(id) ?? 0;
  const planned = plan.durations.get(id);
  const [position, setPosition] = useState(tip);
  const shown = useRef(tip);
  const last = useRef({ ids, tip, url });
  // 動いている間の、動き出す時刻と着く時刻
  const moving = useRef<{ start: number; end: number; stop: () => void } | null>(null);
  const readPlan = useEffectEvent(() => ({ delay, planned }));
  useLayoutEffect(() => {
    const previous = last.current;
    last.current = { ids, tip, url };
    const show = (next: number) => {
      shown.current = next;
      setPosition(next);
    };
    const stop = () => {
      moving.current?.stop();
      moving.current = null;
    };
    const reordered = previous.ids.join() !== ids.join();
    if (reordered) shown.current = remapPosition(previous.ids, ids, shown.current);
    const run = (wait: number, duration: number) => {
      stop();
      const start = performance.now() + wait;
      let cancel = () => {};
      const begin = () => {
        cancel = tween(shown.current, tip, show, {
          ease: easeInOutCirc,
          time: () => duration,
          done: () => (moving.current = null),
        });
      };
      if (!wait || reducedMotion()) {
        begin();
      } else {
        const timer = setTimeout(begin, wait);
        cancel = () => clearTimeout(timer);
      }
      moving.current = { start, end: start + duration, stop: () => cancel() };
    };
    if ((url !== previous.url && tip !== previous.tip) || (previous.tip < 0 && tip >= 0)) {
      // ページを移って行き先の点が変わった、または線の始まりから伸ばす。ページを移っても行き先が同じ線は、
      // 動いている途中なら同じ着く時刻のまま動き続ける（linePlan.ts は、ほかの線をその後に動かす）
      const { delay: wait, planned: duration } = readPlan();
      run(wait, duration ?? lineDuration(tip - shown.current));
    } else if (moving.current && (reordered || tip !== previous.tip)) {
      // 動いている間に並びが変わったら（ページを移って入れ子のカテゴリが開いた）、待ち時間と残りの時間を
      // 保ったまま行き先まで送り直す
      const now = performance.now();
      const { start, end } = moving.current;
      run(Math.max(0, start - now), Math.max(0, end - Math.max(start, now)));
    } else if (tip !== previous.tip || reordered) {
      stop();
      show(tip);
    }
  }, [ids, tip, url]);
  useEffect(() => () => moving.current?.stop(), []);
  return position;
}
