import { animate, createScope, stagger } from "animejs";
import { useId, useLayoutEffect, useRef } from "react";

import { pageVisible } from "@/layout/IntroLogo";
import { reducedMotion } from "@/motion/reducedMotion";

// 左端、幅、高さ。横幅 1200 の街を奥と手前に一周ずつ描く。
const near = [
  [0, 86, 198],
  [97, 130, 105],
  [239, 77, 158],
  [325, 120, 213],
  [455, 155, 131],
  [622, 89, 156],
  [722, 116, 83],
  [850, 95, 144],
  [957, 125, 212],
  [1094, 95, 115],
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

function Block({ width, height, index }: { width: number; height: number; index: number }) {
  const pane = 17;
  const pitch = 30;
  const columns = Math.floor((width - 4) / pitch);
  const rows = Math.floor((height - 4) / pitch);
  const left = (width - (columns - 1) * pitch - pane) / 2;
  const top = (height - (rows - 1) * pitch - pane) / 2;
  return (
    <>
      <rect width={width} height={height + 50} rx={index % 3 === 1 ? 16 : 10} />
      {Array.from({ length: rows * columns }, (_, n) => (
        <rect
          key={n}
          x={left + pitch * (n % columns)}
          y={top + pitch * Math.floor(n / columns)}
          width={pane}
          height={pane}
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
              {row.map(([x, width, height], i) => (
                <g key={x} transform={`translate(${x} ${260 - height})`}>
                  <g data-building={x} className={`block-${i % 3}`}>
                    {layer ? (
                      <Block width={width} height={height} index={i} />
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
        // 横に流れる親と、切り替えで動く天体の transform から登場の動きを分ける。
        const entrance = { autoplay: false, opacity: [0, 1], duration: 1000, ease: "outCirc" };
        const clouds = animate(el.querySelectorAll(".clouds > div"), {
          ...entrance,
          x: ["14%", "0%"],
        });
        const orbit = animate(el.querySelector(".orbit")!, {
          ...entrance,
          y: ["55%", "0%"],
        });
        void pageVisible(el).then(() => {
          if (!el.isConnected || rise.cancelled || reducedMotion()) return;
          clouds.play();
          orbit.play();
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
