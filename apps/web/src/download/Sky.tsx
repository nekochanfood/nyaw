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
  [9, 48, 16],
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
        orbs[i].style.transform = `translateY(${pos * 100}%)`;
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
      duration: 600,
      ease: "inOut(3)",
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
  return (
    <div className="download-sky" ref={ref} aria-hidden>
      <div className="sky-panel day" data-brand="light">
        <div className="clouds">
          {clouds.map(([x, y, w]) => (
            <svg
              key={x}
              viewBox="0 0 120 62"
              fill={cloudColors[random(0, cloudColors.length - 1)]}
              style={{ left: x + "%", top: y + "%", width: w * random(0.8, 1.14, 2) + "%" }}
            >
              <rect x="20" y="29" width="81" height="31" rx="15.5" />
              <circle cx="19" cy="42" r="18" />
              <circle cx="38" cy="34" r="21" />
              <circle cx="65" cy="29" r={random(24, 29)} />
              <circle cx="92" cy="38" r="20" />
              <circle cx="103" cy="45" r="15" />
            </svg>
          ))}
        </div>
      </div>
      <div className="sky-panel night" data-brand="dark">
        <div className="stars">
          {Array.from({ length: 42 }, (_, i) => (
            <i
              key={i}
              style={{
                left: 4 + (i % 14) * 6.7 + random(-2, 2) + "%",
                top: 14 + Math.floor(i / 14) * 31 + random(-8, 8) + "%",
                backgroundColor: starColors[random(0, starColors.length - 1)],
                scale: random(0.65, 1.4, 2),
              }}
            />
          ))}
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
