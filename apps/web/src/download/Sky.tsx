import { animate, utils } from "animejs";
import { type CSSProperties, useLayoutEffect, useRef } from "react";

import { pageVisible } from "@/layout/IntroLogo";
import { useTheme } from "@/theme";

const clouds = [
  [12, 48, 16],
  [32, 23, 10],
  [51, 60, 13],
  [68, 30, 8],
  [90, 70, 10],
];
const starRows = 3;
const starsPerRow = 14;

// 昼（ライト）は雲、夜（ダーク）は星。見えない側は CSS の light-dark() で透明にする。
export function Sky({ seed }: { seed: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const theme = useTheme();
  useLayoutEffect(() => {
    const el = ref.current;
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    if (!el || !theme || media.matches) return;

    const items = Array.from(
      el.querySelectorAll(theme === "dark" ? ".stars i" : ".clouds svg"),
    ).filter((item) => item.getClientRects().length);
    const count = items.length / 2;
    // 星は各段から 1 個ずつ、雲は最大 3 個ずつ。2 周分で同じ順序を使う。
    const steps = Math.ceil(count / starRows);
    const times = Array.from({ length: steps }, (_, i) => (560 * i) / Math.max(1, steps - 1));
    const delays =
      theme === "dark"
        ? Array.from({ length: starRows }, () => utils.shuffle([...times])).flat()
        : utils.shuffle(Array.from({ length: count }, (_, i) => times[Math.floor(i / starRows)]));
    const enter = animate(items, {
      autoplay: false,
      opacity: [0, 1],
      translateX: [Math.min(el.clientWidth * 0.1, 90), 0],
      duration: 1000,
      delay: (_: unknown, i = 0) => delays[i % count],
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
  }, [theme]);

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
  const stars = Array.from({ length: starRows * starsPerRow }, (_, i) => (
    <i
      key={i}
      style={
        {
          left: 4 + (i % starsPerRow) * 6.7 + random(-2, 2) + "%",
          top: 14 + Math.floor(i / starsPerRow) * 31 + random(-8, 8) + "%",
          "--star": random(0, 1) ? "#ffdf95" : "#fff",
          scale: random(0.65, 1.4, 2),
        } as CSSProperties
      }
    />
  ));
  return (
    <div ref={ref} className="download-sky" aria-hidden>
      <div className="clouds">
        <div>{cloudShapes}</div>
        <div>{cloudShapes}</div>
      </div>
      <div className="stars">
        <div>{stars}</div>
        <div>{stars}</div>
      </div>
    </div>
  );
}
