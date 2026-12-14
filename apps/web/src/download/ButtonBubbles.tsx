import { animate } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { reducedMotion } from "@/motion/reducedMotion";

// 横位置、縦位置、直径（ボタンの幅に対する割合）
const dots = [
  [-7, 40, 19],
  [16, 78, 12],
  [26, 10, 6],
  [39, 55, 14],
  [51, 1, 19],
  [65, 75, 8],
  [76, 35, 10],
  [88, 72, 18],
  [94, 8, 12],
];

export function ButtonBubbles() {
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const layer = ref.current;
    const button = layer?.parentElement;
    if (!layer || !button) return;
    const flow = animate(layer, {
      autoplay: false,
      y: ["0%", "-33.333333%"],
      loop: true,
      duration: 3700,
      ease: "linear",
    });
    let hover = false;
    let boost: ReturnType<typeof animate> | undefined;
    const enter = (event: PointerEvent) => {
      if (event.pointerType === "touch" || reducedMotion()) return;
      hover = true;
      flow.play();
    };
    const leave = () => {
      hover = false;
      if (!boost) flow.pause();
    };
    const burst = () => {
      if (reducedMotion()) return;
      boost?.cancel();
      flow.play();
      const motion = { rate: 9 };
      boost = animate(motion, {
        rate: 1,
        duration: 500,
        ease: "out(2)",
        onUpdate: () => {
          flow.speed = motion.rate;
        },
        onComplete: () => {
          boost = undefined;
          flow.speed = 1;
          if (!hover) flow.pause();
        },
      });
    };
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const stop = () => {
      boost?.cancel();
      boost = undefined;
      flow.speed = 1;
      leave();
    };
    media.addEventListener("change", stop);
    button.addEventListener("pointerenter", enter);
    button.addEventListener("pointerleave", leave);
    button.addEventListener("click", burst);
    return () => {
      media.removeEventListener("change", stop);
      button.removeEventListener("pointerenter", enter);
      button.removeEventListener("pointerleave", leave);
      button.removeEventListener("click", burst);
      boost?.cancel();
      flow.cancel();
    };
  }, []);
  return (
    <span
      ref={ref}
      aria-hidden
      className="pointer-events-none absolute inset-x-0 -top-full -z-10 h-[300%] opacity-[.09]"
    >
      {[0, 1, 2].map((i) => (
        <span className="relative block h-1/3" key={i}>
          {dots.map(([x, y, d]) => (
            <span
              key={x}
              className="absolute aspect-square rounded-full bg-current"
              style={{ left: x + "%", top: y + "%", width: d + "%" }}
            />
          ))}
        </span>
      ))}
    </span>
  );
}
