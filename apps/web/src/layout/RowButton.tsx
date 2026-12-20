import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { NOTCH_GAP, setNotchExtend } from "@/layout/CornerNotch";
import { reducedMotion } from "@/motion/reducedMotion";

const IN_MS = 600;
const OUT_MS = 400;

/**
 * 左上のメニューの右に並べるボタン。増えるときは、上辺の外から定位置まで降りてきて、凹みも
 * 一緒に上辺から押し下げる。減るときは上へ戻り、上辺の外へ出てから外す。`show` が false の間も、外すまでは最後の `children` を見せる
 */
export function RowButton({ show, children }: { show: boolean; children: ReactNode }) {
  const [kept, setKept] = useState<ReactNode>(null);
  if (show && kept !== children) setKept(children);
  const present = kept !== null;
  const ref = useRef<HTMLDivElement>(null);
  // 出ている度合い（0 で上辺の外、1 で定位置）。途中で向きが変わったら、今の所から戻す
  const progress = useRef({ shown: 0 });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const state = progress.current;
    const draw = () => {
      const step = el.offsetHeight + NOTCH_GAP;
      const shown = Math.max(state.shown, 0);
      // 凹みの円が上辺のすぐ外にある所（円の直径だけ上）から降ろす
      const travel = step + NOTCH_GAP;
      el.style.transform = shown === 1 ? "" : `translateY(${(shown - 1) * travel}px)`;
      if (shown === 1) setNotchExtend("top-left", step);
      else setNotchExtend("top-left", 0, shown || undefined);
    };
    const done = () => {
      draw();
      if (!show) setKept(null);
    };
    const to = show ? 1 : 0;
    if (reducedMotion()) {
      state.shown = to;
      done();
      return;
    }
    draw();
    const anim = animate(state, {
      shown: to,
      duration: show ? IN_MS : OUT_MS,
      ease: show ? "outBack(1.4)" : "inBack(1.2)",
      onUpdate: draw,
      onComplete: done,
    });
    return () => {
      anim.cancel();
    };
  }, [show, present]);

  if (!present) return null;
  return (
    <div
      ref={ref}
      className="pointer-events-auto absolute top-[calc(var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)+var(--notch-button)/2+8px)]"
    >
      {kept}
    </div>
  );
}
