import { animate, createScope, stagger } from "animejs";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";

import { moonPhase } from "@/download/moon";
import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";

function Moon() {
  const [phase, setPhase] = useState(() => moonPhase(Date.now()));
  useEffect(() => {
    const id = setInterval(() => setPhase(moonPhase(Date.now())), 3_600_000);
    return () => clearInterval(id);
  }, []);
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

export function Sky({ nightly }: { nightly: boolean }) {
  return (
    <div className="download-sky" aria-hidden>
      <div className="orb">{nightly && <Moon />}</div>
      <div className="clouds">
        {[
          [8, 43, 14],
          [34, 12, 8],
          [57, 61, 11],
          [74, 69, 12],
          [92, 18, 5],
        ].map(([left, top, width]) => (
          <svg
            key={left}
            viewBox="0 0 160 50"
            style={{ left: left + "%", top: top + "%", width: width + "%" }}
          >
            <path
              fill="currentColor"
              d="M15 50a15 15 0 0 1 0-30h11a23 23 0 0 1 37-8 33 33 0 0 1 58 10h22a14 14 0 0 1 0 28Z"
            />
          </svg>
        ))}
      </div>
      <div className="stars">
        {Array.from({ length: 39 }, (_, i) => (
          <i
            key={i}
            style={{ left: ((i * 37) % 97) * 0.94 + 4 + "%", top: ((i * i * 29) % 89) + 5 + "%" }}
          />
        ))}
      </div>
    </div>
  );
}

// 左端、幅、高さ、窓の列数。横幅 1200 の街を奥と手前に一周ずつ描く。
const near = [
  [0, 86, 183, 3],
  [97, 130, 97, 3],
  [239, 77, 143, 3],
  [325, 120, 192, 4],
  [455, 155, 121, 5],
  [622, 89, 156, 2],
  [722, 116, 83, 4],
  [850, 95, 144, 3],
  [957, 125, 186, 4],
  [1094, 95, 115, 2],
];
const far = [
  [0, 143, 122],
  [140, 73, 176],
  [204, 121, 108],
  [305, 88, 154],
  [383, 123, 95],
  [505, 104, 191],
  [601, 66, 127],
  [655, 130, 102],
  [773, 102, 183],
  [866, 118, 114],
  [976, 70, 140],
  [1044, 111, 211],
  [1145, 55, 153],
];

function Block({
  width,
  height,
  columns,
  index,
}: {
  width: number;
  height: number;
  columns: number;
  index: number;
}) {
  const step = (width - 20) / columns;
  const pitch = index % 3 === 1 ? 22 : 26;
  return (
    <>
      {index % 4 === 0 && (
        <>
          <rect x={width * 0.2} y="-12" width={width * 0.48} height="17" rx="4" />
          <rect x={width * 0.52} y="-33" width="5" height="28" rx="2.5" />
        </>
      )}
      {index % 4 === 1 && <rect x={width * 0.62} y="-9" width={width * 0.23} height="12" rx="3" />}
      {index === 2 && (
        <>
          <path d="M18 1v-14h5V1zm18 0v-14h5V1z" />
          <rect x="12" y="-32" width="35" height="23" rx="6" />
        </>
      )}
      {index === 7 && <rect x="27" y="-30" width={width - 54} height="20" rx="5" />}
      {index % 4 === 3 && <rect x="15" y="-14" width={width - 30} height="21" rx="6" />}
      <rect width={width} height={height + 50} rx={index % 3 === 1 ? 16 : 10} />
      {Array.from({ length: Math.ceil(height / pitch) * columns }, (_, n) => (
        <rect
          key={n}
          x={10 + step * (n % columns) + 4}
          y={15 + pitch * Math.floor(n / columns)}
          width={step - 8}
          height={pitch - 10}
          rx="3.5"
          className={(n * 13 + index * 7 + n * n) % 17 < 6 ? "window lit" : "window"}
        />
      ))}
    </>
  );
}

export function City() {
  const id = useId();
  return (
    <div aria-hidden className="city">
      {[far, near].map((row, layer) => (
        <div key={layer} className="streets">
          <svg viewBox="0 0 2400 260" preserveAspectRatio="none">
            <g id={id + layer}>
              {row.map(([x, width, height, columns], i) => (
                <g key={x} transform={`translate(${x} ${260 - height})`}>
                  <g data-building={x} className={`block-${i % 3}`}>
                    {columns ? (
                      <Block width={width} height={height} columns={columns} index={i} />
                    ) : (
                      <rect width={width} height={height + 50} rx="10" />
                    )}
                  </g>
                </g>
              ))}
            </g>
            <use href={"#" + id + layer} x="1200" />
          </svg>
        </div>
      ))}
    </div>
  );
}

export function useCityIntro() {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const scope = createScope({ root: el });
    const stop = () => scope.revert();
    media.addEventListener("change", stop);
    if (!reducedMotion()) {
      const buildings = Array.from(el.querySelectorAll("[data-building]")).sort(
        (a, b) => Number(a.getAttribute("data-building")) - Number(b.getAttribute("data-building")),
      );
      scope.add(() => {
        const rise = animate(buildings, {
          autoplay: false,
          translateY: [265, 0],
          duration: 680,
          delay: stagger(49),
          ease: "outBack(1.38)",
        });
        const content = animate(el.querySelectorAll("[data-arrive]"), {
          autoplay: false,
          y: [34, 0],
          opacity: [0, 1],
          duration: 570,
          delay: stagger(85, { start: 110 }),
          ease: "out(3)",
        });
        void pageVisible(el).then(() => {
          if (!el.isConnected || rise.cancelled || reducedMotion()) return;
          rise.play();
          content.play();
        });
        el.querySelectorAll(".streets").forEach((layer, i) => {
          animate(layer, {
            x: ["0%", "-50%"],
            ease: "linear",
            loop: true,
            duration: i ? 84000 : 155000,
            delay: 1800,
            loopDelay: 0,
            frameRate: 30,
          });
        });
      });
    }
    return () => {
      media.removeEventListener("change", stop);
      stop();
    };
  }, []);
  return ref;
}
