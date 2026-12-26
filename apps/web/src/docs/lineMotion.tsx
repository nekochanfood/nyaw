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
  目次の線の動かし方。線は最上位カテゴリーごとに1本で、入れ子のカテゴリー内の項目のドットまで、途中で
  止まらずに伸び縮みする。ページを遷移するときは、カテゴリーの線が動き出すまでの待ち時間で順番をつける（同時に
  2本が動かない）
*/

type Plan = { delays: Map<string, number>; durations: Map<string, number> };

/** ページ遷移中の、各カテゴリーの線が動き出すまでの待ち時間と再生時間（ms。カテゴリーの `$id` で引く） */
const PlanContext = createContext<Plan>({ delays: new Map(), durations: new Map() });

/** 余裕として、動きが終わってから待つ時間（ms） */
const SETTLE = 100;

/**
 * 一覧内のカテゴリーへ、ページ遷移時の線の順番（linePlan.ts）を渡す。ページを遷移したら前のページとの間で
 * 順番を決め、アニメーション完了後に外す（そのあとの開閉操作を待たせない）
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
 * カテゴリーの線の先の位置（整数部は `ids` の並びのドットの番号。-1 は線の始まり）。`ids` はカテゴリー内でドットを持つ
 * 項目の並び（入れ子のカテゴリー内を含む）、`tip` は線の先のドットの番号。
 *
 * ページを遷移したとき（`url` が変わる）と、線の始まりから伸ばすとき（カテゴリーを開く）は、前の位置からアニメーションさせる。
 * 動き出すのは、linePlan.ts の順番で前のカテゴリーの線が動き終わってから。入れ子のカテゴリーの開閉で並びだけが
 * 変わったときはアニメーションさせず、同じドットを指す位置にそのまま移す（開閉中のドットの位置は、カテゴリー側で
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
      // 動いている間に並びが変わったら（ページを遷移して入れ子のカテゴリーが開いた）、待ち時間と残りの時間を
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
