import { animate } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";

/** 点の直径（px）。下の h-1 とそろえる */
const SIZE = 4;
/** 移る間に伸びる長さの上限（px）。尾はこれより長くしない */
const MAX_LENGTH = 24;

/**
 * 開いているページ（配下のページを含む）のリンクの下に出す点。1 つの点をリンクの間で使い回し、移るときは
 * 先の端が先に動いて伸び、後ろの端が追いついて点に戻る。親の要素は位置の基準にする（relative）
 */
export function NavDot() {
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const dot = ref.current;
    const nav = dot?.parentElement;
    if (!dot || !nav) return;
    const edges = { left: 0, right: SIZE };
    let link: HTMLElement | null = null;
    let target: number | undefined;
    let anim: ReturnType<typeof animate> | undefined;
    let forward = true;
    const draw = () => {
      // 長さを抑えるときは、後ろの端を先の端に寄せる
      if (forward) edges.left = Math.max(edges.left, edges.right - MAX_LENGTH);
      else edges.right = Math.min(edges.right, edges.left + MAX_LENGTH);
      dot.style.translate = `${edges.left}px`;
      dot.style.width = `${edges.right - edges.left}px`;
    };
    const update = () => {
      const previous = link;
      // ルーターは、配下のページを開いているときも data-status を付ける
      link = nav.querySelector<HTMLElement>('a[data-status="active"]');
      dot.toggleAttribute("data-visible", !!link);
      if (!link) return;
      const left = link.offsetLeft + (link.offsetWidth - SIZE) / 2;
      if (link === previous && left === target) return;
      target = left;
      anim?.cancel();
      const to = { left, right: left + SIZE };
      // 現れるときと、同じリンクの位置がずれたとき（言語の切り替え、フォントの読み込み）は、伸ばさずに置く
      if (!previous || link === previous || reducedMotion()) {
        Object.assign(edges, to);
        draw();
        return;
      }
      const lead = { duration: duration("slow"), ease: "inOutCirc" };
      const trail = { ...lead, delay: duration("fast") / 2 };
      forward = to.left > edges.left;
      anim = animate(edges, {
        left: { to: to.left, ...(forward ? trail : lead) },
        right: { to: to.right, ...(forward ? lead : trail) },
        onUpdate: draw,
      });
    };
    update();
    const status = new MutationObserver(update);
    status.observe(nav, { subtree: true, attributeFilter: ["data-status"] });
    const size = new ResizeObserver(update);
    for (const el of [nav, ...nav.querySelectorAll("a")]) size.observe(el);
    return () => {
      status.disconnect();
      size.disconnect();
      anim?.cancel();
    };
  }, []);
  return (
    <span
      ref={ref}
      aria-hidden
      data-nav-dot
      className="pointer-events-none absolute bottom-1 left-0 h-1 w-1 scale-0 rounded-full bg-progress transition-[scale,opacity] duration-(--duration-normal) data-visible:scale-100 motion-reduce:transition-none"
    />
  );
}
