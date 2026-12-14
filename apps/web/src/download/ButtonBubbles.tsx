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
    const speed = { value: 0 };
    let ramp: ReturnType<typeof animate> | undefined;
    let press: ReturnType<typeof animate> | undefined;
    let boosting = false;
    const glide = (burst = false) => {
      ramp?.cancel();
      boosting = burst;
      if (burst) speed.value = 9;
      flow.speed = Math.max(0.001, speed.value);
      flow.play();
      ramp = animate(speed, {
        value: hover ? 1 : 0,
        duration: burst ? 500 : hover ? 340 : 460,
        ease: burst ? "out(2)" : "inOutSine",
        onUpdate: () => {
          flow.speed = Math.max(0.001, speed.value);
        },
        onComplete: () => {
          boosting = false;
          if (hover !== Boolean(speed.value)) glide();
          else if (!hover) flow.pause();
        },
      });
    };
    const enter = (event: PointerEvent) => {
      if (event.pointerType === "touch" || reducedMotion()) return;
      hover = true;
      if (!boosting) glide();
    };
    const leave = () => {
      if (!hover) return;
      hover = false;
      if (!boosting) glide();
    };
    const burst = () => {
      if (reducedMotion()) return;
      glide(true);
      press?.cancel();
      press = animate(button, {
        scale: [
          { to: 0.955, duration: 95, ease: "out(2)" },
          { to: 1, duration: 360, ease: "outBack(1.6)" },
        ],
      });
    };
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const stop = () => {
      hover = false;
      boosting = false;
      ramp?.cancel();
      press?.revert();
      speed.value = 0;
      flow.pause();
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
      stop();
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
