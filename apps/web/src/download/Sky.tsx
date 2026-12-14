import { animate, utils } from "animejs";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import { moonPhase } from "@/download/moon";

function Moon() {
  const [phase, setPhase] = useState<ReturnType<typeof moonPhase>>();
  useEffect(() => {
    const update = () => setPhase(moonPhase(Date.now()));
    update();
    const id = setInterval(update, 3_600_000);
    return () => clearInterval(id);
  }, []);
  if (!phase) return null;
  // 明暗の境界は半円を横に縮めた楕円。上弦までは右側を、下弦の後は左側を細くする。
  const k = 1 - 2 * phase.illuminated;
  return (
    <svg viewBox="-50 -50 100 100" className="size-full" data-moon="">
      <circle r="50" fill="#515777" />
      <path
        transform={phase.waxing ? undefined : "scale(-1 1)"}
        fill="#fff0bd"
        d={`M0 -50 A50 50 0 0 1 0 50 A${50 * Math.abs(k)} 50 0 0 ${k < 0 ? 1 : 0} 0 -50`}
      />
    </svg>
  );
}

const clouds = [
  [12, 48, 16],
  [32, 23, 10],
  [51, 60, 13],
  [68, 30, 8],
  [90, 70, 10],
];
const cloudColors = ["#b4ccec", "#aac7e9", "#b9c8ed", "#c1d6ed"];
const starColors = ["#ffdf95", "#fff1bf", "#babbf1", "#99ccff", "#f4b8e4"];

// 1 周は昼と夜の 2 面。連打しても、次の面が必ず右から、天体は下から入る。
function useSkySlide(nightly: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const progress = useRef({ step: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const panels = el.querySelectorAll<HTMLElement>(".sky-panel");
    const orbs = el.querySelectorAll<HTMLElement>(".celestial");
    const state = progress.current;
    const draw = () => {
      panels.forEach((panel, i) => {
        const pos = 1 - ((state.step - i + 3) % 2);
        panel.style.transform = `translateX(${pos * 100}%)`;
        // 上端に届く前に消し、次の天体は下から長めの距離をかけて現す。
        const entering = pos >= 0;
        orbs[i].style.transform = `translateY(${pos * (entering ? 160 : 60)}%)`;
        orbs[i].style.opacity = String(Math.max(0, 1 - Math.abs(pos) * (entering ? 1.25 : 4)));
      });
    };
    const target = Number(nightly);
    if (state.step === target) return;
    const finish = () => {
      state.step = target;
      draw();
    };
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    if (motion.matches) {
      finish();
      return;
    }
    const slide = animate(state, {
      step: target + 2 * Math.ceil((state.step - target) / 2),
      duration: 1000,
      ease: "inOutCirc",
      onUpdate: draw,
      onComplete: finish,
    });
    const stopIfReduced = () => {
      if (!motion.matches) return;
      slide.cancel();
      finish();
    };
    motion.addEventListener("change", stopIfReduced);
    return () => {
      motion.removeEventListener("change", stopIfReduced);
      slide.cancel();
    };
  }, [nightly]);
  return ref;
}

export function Sky({ nightly, seed }: { nightly: boolean; seed: number }) {
  const ref = useSkySlide(nightly);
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
        fill={cloudColors[random(0, cloudColors.length - 1)]}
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
      style={{
        left: 4 + (i % 14) * 6.7 + random(-2, 2) + "%",
        top: 14 + Math.floor(i / 14) * 31 + random(-8, 8) + "%",
        backgroundColor: starColors[random(0, starColors.length - 1)],
        scale: random(0.65, 1.4, 2),
      }}
    />
  ));
  return (
    <div className="download-sky" ref={ref} aria-hidden>
      <div className="sky-panel day">
        <div className="clouds">
          <div>{cloudShapes}</div>
          <div>{cloudShapes}</div>
        </div>
      </div>
      <div className="sky-panel night">
        <div className="stars">
          <div>{stars}</div>
          <div>{stars}</div>
        </div>
      </div>
      <div className="orbit">
        <div className="celestial">
          <div className="sun" />
        </div>
        <div className="celestial">
          <div className="moon">
            <Moon />
          </div>
        </div>
      </div>
    </div>
  );
}
