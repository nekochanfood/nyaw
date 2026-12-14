import { animate, createScope, stagger } from "animejs";
import { useId, useLayoutEffect, useRef } from "react";

import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";

const PANE = 17;
const PITCH = 30;
const PERIOD = 1200;
const RADIUS = 10;

// 手前の建物は、窓の列数と高さ。幅は窓の列数と角丸から決まる。
const nearColumns = [
  [3, 198],
  [4, 105],
  [2, 158],
  [4, 213],
  [5, 131],
  [3, 156],
  [3, 83],
  [3, 144],
  [4, 212],
  [3, 115],
];
const nearWidths = nearColumns.map(([columns]) => 2 * RADIUS + PANE + (columns - 1) * PITCH);
// 建物の間隔は、一周がちょうど PERIOD になるよう均等に割る。
const nearGap = (PERIOD - nearWidths.reduce((a, b) => a + b, 0)) / nearColumns.length;
const near = nearColumns.map(([columns, height], i) => [
  nearWidths.slice(0, i).reduce((a, b) => a + b, 0) + nearGap * i,
  nearWidths[i],
  height,
  columns,
]);

// 左端、幅、高さ。横幅 1200 の奥の街は窓を持たない。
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

function Block({ columns, height, index }: { columns: number; height: number; index: number }) {
  const width = 2 * RADIUS + PANE + (columns - 1) * PITCH;
  // 建物の縁から窓までの余白は、上も左右も角丸の半径に等しい。登場時に行き過ぎて見える下の部分（height + 50）にも窓を置く。
  const left = RADIUS;
  const top = RADIUS;
  const rows = Math.ceil((height + 50 - top) / PITCH);
  return (
    <>
      <rect width={width} height={height + 50} rx={RADIUS} />
      {Array.from({ length: rows * columns }, (_, n) => (
        <rect
          key={n}
          x={left + PITCH * (n % columns)}
          y={top + PITCH * Math.floor(n / columns)}
          width={PANE}
          height={PANE}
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
          <svg viewBox="0 0 2400 260">
            <g id={id + layer} className={layer ? "city-near" : "city-far"}>
              {row.map(([x, width, height, columns = 0], i) => (
                <g key={x} transform={`translate(${x} ${260 - height})`}>
                  <g data-building={x} className={`block-${i % 3}`}>
                    {layer ? (
                      <Block columns={columns} height={height} index={i} />
                    ) : (
                      <rect width={width} height={height + 50} rx="10" />
                    )}
                  </g>
                </g>
              ))}
            </g>
            {/* 横に流れる間に右端に入る次の街は、左端の建物と一緒に出さず最後に上げる。 */}
            <use href={"#" + id + layer} x="1200" data-building="1200" />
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
          duration: 1000,
          delay: stagger(85, { start: 110 }),
          ease: "outCirc",
        });
        // 雲は左から順に 1 つずつ現れる。横に流れる親の transform とは別に、個々の雲を動かす。
        // 2 周分の同じ並びを描いているので、番号は雲の数で割った余りで揃える。
        const cloudCount = el.querySelectorAll(".clouds > div:first-child svg").length;
        const clouds = animate(el.querySelectorAll(".clouds svg"), {
          autoplay: false,
          opacity: [0, 1],
          x: ["-40%", "0%"],
          duration: 1000,
          delay: (_: unknown, i = 0) => (i % cloudCount) * 140,
          ease: "outCirc",
        });
        const stars = animate(el.querySelectorAll(".stars > div"), {
          autoplay: false,
          opacity: [0, 1],
          x: ["14%", "0%"],
          duration: 1000,
          ease: "outCirc",
        });
        void pageVisible(el).then(() => {
          if (!el.isConnected || rise.cancelled || reducedMotion()) return;
          clouds.play();
          stars.play();
          rise.play();
          content.play();
        });
        // 同じ並びを 2 周分描き、1 周進んだところで先頭に戻す。
        const scroll = (target: Element, duration: number) =>
          animate(target, {
            x: ["0%", "-50%"],
            ease: "linear",
            loop: true,
            duration,
            frameRate: 30,
          });
        el.querySelectorAll(".streets").forEach((layer, i) => scroll(layer, i ? 84000 : 155000));
        scroll(el.querySelector(".clouds")!, 225000);
        scroll(el.querySelector(".stars")!, 470000);
      });
    }
    return () => {
      media.removeEventListener("change", stop);
      stop();
    };
  }, []);
  return ref;
}
