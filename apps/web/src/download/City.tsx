import { animate, createScope, stagger } from "animejs";
import { useId, useLayoutEffect, useRef } from "react";

import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";

// 左端、幅、高さ、窓の列数。横幅 1200 の街を奥と手前に一周ずつ描く。
const near = [
  [0, 86, 198, 3],
  [97, 130, 105, 4],
  [239, 77, 158, 2],
  [325, 120, 213, 4],
  [455, 155, 131, 5],
  [622, 89, 156, 2],
  [722, 116, 83, 4],
  [850, 95, 144, 3],
  [957, 125, 212, 4],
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
  const step = (width - 12) / columns;
  const pitch = index % 3 === 1 ? 33 : 37;
  const pane = Math.min(step * 0.58, 22);
  return (
    <>
      <rect width={width} height={height + 50} rx={index % 3 === 1 ? 16 : 10} />
      {Array.from({ length: Math.ceil(height / pitch) * columns }, (_, n) => (
        <rect
          key={n}
          x={6 + step * ((n % columns) + 0.5) - pane / 2}
          y={19 + pitch * Math.floor(n / columns)}
          width={pane}
          height={pitch * 0.53}
          rx="3"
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
            <g id={id + layer} className={layer ? "city-near" : "city-far"}>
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
        el.querySelectorAll(".clouds, .stars").forEach((sky, i) => {
          animate(sky, {
            x: ["0%", i ? "-1.8%" : "-4%"],
            duration: i ? 28000 : 19000,
            ease: "inOutSine",
            alternate: true,
            loop: true,
            frameRate: 24,
          });
        });
        el.querySelectorAll(".streets").forEach((layer, i) => {
          animate(layer, {
            x: ["0%", "-50%"],
            ease: "linear",
            loop: true,
            duration: i ? 84000 : 155000,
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
