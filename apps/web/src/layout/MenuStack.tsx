import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { cx } from "@/ui/variants";

export type MenuScreen = {
  id: string;
  content: ReactNode;
};

/**
 * メニューの画面を重ねるスタック。トップの画面を表示し、ネストした画面へ進むときは右から、戻るときは左から
 * パネルの中をスライドさせて切り替える。面（CornerMenu）自体は開いたままで、高さも移る先の一覧に合わせて変える
 */
export function MenuStack({
  screens,
  onBack,
  className,
}: {
  /** ルートから現在の画面までの順に並べる */
  screens: readonly MenuScreen[];
  /** ネストした画面で Esc を押したときに一つ戻す */
  onBack?: () => void;
  className?: string;
}) {
  const top = screens[screens.length - 1]!;
  const ids = screens.map((screen) => screen.id);
  const [prev, setPrev] = useState({ ids, screen: top });
  const [outgoing, setOutgoing] = useState<{
    screen: MenuScreen;
    dir: 1 | -1;
  } | null>(null);
  if (prev.ids.join("\0") !== ids.join("\0")) {
    const forward = ids.length > prev.ids.length;
    setPrev({ ids, screen: top });
    if (prev.screen.id !== top.id && !reducedMotion())
      setOutgoing({ screen: prev.screen, dir: forward ? 1 : -1 });
  }

  const box = useRef<HTMLDivElement>(null);
  const nodes = useRef(new Map<string, HTMLDivElement>());
  const positions = useRef(new Map<string, number>());

  useLayoutEffect(() => {
    for (const id of positions.current.keys()) {
      if (!nodes.current.has(id)) positions.current.delete(id);
    }
    const container = box.current!;
    const currentEl = nodes.current.get(top.id)!;
    const outEl = outgoing ? nodes.current.get(outgoing.screen.id) : undefined;
    const fitHeight = () => {
      container.style.height = `${currentEl.offsetHeight}px`;
    };
    if (!outgoing || !outEl) {
      positions.current.clear();
      positions.current.set(top.id, 0);
      currentEl.style.transform = "";
      fitHeight();
      const resize = new ResizeObserver(fitHeight);
      resize.observe(currentEl);
      return () => resize.disconnect();
    }

    const { dir } = outgoing;
    const panel = container.closest<HTMLElement>("[data-menu-panel]");
    if (panel) panel.scrollTop = 0;
    const focusTarget =
      dir === -1
        ? (currentEl.querySelector<HTMLElement>(`[data-menu-target="${CSS.escape(top.id)}"]`) ??
          undefined)
        : undefined;
    (focusTarget ?? currentEl.querySelector<HTMLElement>("button, a[href]"))?.focus({
      preventScroll: true,
    });

    const width = container.clientWidth;
    const fromHeight = container.getBoundingClientRect().height;
    const toHeight = currentEl.offsetHeight;
    const fromIn = positions.current.get(top.id) ?? dir * width;
    const fromOut = positions.current.get(outgoing.screen.id) ?? 0;
    const toOut = -dir * width;
    const state = { t: 0 };
    const draw = () => {
      const xIn = fromIn + (0 - fromIn) * state.t;
      const xOut = fromOut + (toOut - fromOut) * state.t;
      currentEl.style.transform = `translate(${xIn}px, 0)`;
      outEl.style.transform = `translate(${xOut}px, 0)`;
      positions.current.set(top.id, xIn);
      positions.current.set(outgoing.screen.id, xOut);
      container.style.height = `${fromHeight + (toHeight - fromHeight) * state.t}px`;
    };
    draw();
    const anim = animate(state, {
      t: 1,
      duration: duration("slow"),
      ease: "out(3)",
      onUpdate: draw,
      onComplete: () => {
        currentEl.style.transform = "";
        positions.current.set(top.id, 0);
        fitHeight();
        setOutgoing(null);
      },
    });
    return () => {
      anim.cancel();
    };
  }, [top.id, outgoing]);

  return (
    <div
      ref={box}
      data-menu-stack
      className={cx("relative overflow-clip", className)}
      onKeyDownCapture={(event) => {
        if (event.key === "Escape" && onBack) {
          event.preventDefault();
          event.stopPropagation();
          onBack();
        }
      }}
    >
      {outgoing && (
        <div
          key={outgoing.screen.id}
          ref={(el) => {
            if (el) nodes.current.set(outgoing.screen.id, el);
            else nodes.current.delete(outgoing.screen.id);
          }}
          data-menu-screen={outgoing.screen.id}
          aria-hidden
          inert
          className="absolute inset-x-0 top-0"
        >
          {outgoing.screen.content}
        </div>
      )}
      <div
        key={top.id}
        ref={(el) => {
          if (el) nodes.current.set(top.id, el);
          else nodes.current.delete(top.id);
        }}
        data-menu-screen={top.id}
        className="absolute inset-x-0 top-0"
      >
        {top.content}
      </div>
    </div>
  );
}
