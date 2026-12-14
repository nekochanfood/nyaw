import { animate } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { reducedMotion } from "@/motion/reducedMotion";

// 中心の横位置と縦位置、直径。上下に繰り返す境目にも間隔を空ける。
const dots = [
  [2, 55, 19],
  [18, 90, 12],
  [27, 20, 7],
  [39, 65, 14],
  [55, 19, 19],
  [66, 77, 9],
  [77, 41, 11],
  [91, 94, 18],
  [98, 34, 9],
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
        duration: burst ? 500 : 1000,
        ease: burst ? "outCirc" : "inOutCirc",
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
          { to: 0.955, duration: 95, ease: "outCirc" },
          { to: 1, duration: 500, ease: "outCirc" },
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
      className="pointer-events-none absolute inset-x-0 -top-full -z-10 h-[300%]"
    >
      {[0, 1, 2].map((i) => (
        <span className="relative block h-1/3 [container-type:size]" key={i}>
          {dots.map(([x, y, d]) => (
            <span
              key={x}
              className="download-dot absolute aspect-square -translate-1/2 rounded-full [corner-shape:round]"
              style={{ left: x + "%", top: y + "%", width: `min(${d}cqw, ${d * 2.7}cqh)` }}
            />
          ))}
        </span>
      ))}
    </span>
  );
}
