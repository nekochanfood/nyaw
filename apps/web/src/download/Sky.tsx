import { animate, utils } from "animejs";
import { useLayoutEffect, useRef } from "react";

import { pageVisible } from "@/layout/IntroLogo";

const clouds = [
  [12, 48, 16],
  [32, 23, 10],
  [51, 60, 13],
  [68, 30, 8],
  [90, 70, 10],
];

// 昼の空（雲）。
export function Sky({ seed }: { seed: number }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    if (!el || media.matches) return;

    const items = Array.from(el.querySelectorAll(".clouds svg")).filter(
      (item) => item.getClientRects().length,
    );
    const count = items.length / 2;
    // 2 周分の順番をそろえ、個数にかかわらず最後の 1 個を 560ms 後に出す。
    const interval = 560 / Math.max(1, count - 1);
    const enter = animate(items, {
      autoplay: false,
      opacity: [0, 1],
      translateX: [Math.min(el.clientWidth * 0.1, 90), 0],
      duration: 1000,
      delay: (_: unknown, i = 0) => (i % count) * interval,
      ease: "outCirc",
    });
    void pageVisible(el).then(() => {
      if (el.isConnected && !enter.cancelled) enter.play();
    });
    const stop = () => enter.revert();
    media.addEventListener("change", stop);
    return () => {
      media.removeEventListener("change", stop);
      stop();
    };
  }, []);

  // loader の種から同じ並びを復元し、描き直しても形を変えない。
  const random = utils.createSeededRandom(seed);
  const cloudShapes = clouds.map(([x, y, w]) => {
    const left = random(18, 26);
    const right = random(18, 26);
    const top = random(30, 36);
    const height = top * 2;
    // 左右の円の最下点を同じ高さに置き、両方の中心まで底辺を延ばす。
    return (
      <svg
        key={x}
        viewBox={`0 0 120 ${height}`}
        style={{ left: x + "%", top: y + "%", width: w * random(0.8, 1.14, 2) + "%" }}
      >
        <rect x={left} y={height - 18} width={120 - left - right} height="18" />
        <circle cx={left} cy={height - left} r={left} />
        <circle cx={random(54, 66)} cy={top} r={top} />
        <circle cx={120 - right} cy={height - right} r={right} />
      </svg>
    );
  });
  return (
    <div ref={ref} className="download-weather" aria-hidden>
      <div className="clouds">
        <div>{cloudShapes}</div>
        <div>{cloudShapes}</div>
      </div>
    </div>
  );
}
