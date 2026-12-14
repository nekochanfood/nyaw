import { utils } from "animejs";
import type { CSSProperties } from "react";

const clouds = [
  [12, 48, 16],
  [32, 23, 10],
  [51, 60, 13],
  [68, 30, 8],
  [90, 70, 10],
];
const starColors = ["#ffdf95", "#fff1bf", "#babbf1", "#99ccff", "#f4b8e4"];

// 昼（ライト）は雲、夜（ダーク）は星。見えない側は CSS の light-dark() で透明にする。
export function Sky({ seed }: { seed: number }) {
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
  const stars = Array.from({ length: 42 }, (_, i) => (
    <i
      key={i}
      style={
        {
          left: 4 + (i % 14) * 6.7 + random(-2, 2) + "%",
          top: 14 + Math.floor(i / 14) * 31 + random(-8, 8) + "%",
          "--star": starColors[random(0, starColors.length - 1)],
          scale: random(0.65, 1.4, 2),
        } as CSSProperties
      }
    />
  ));
  return (
    <div className="download-sky" aria-hidden>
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
