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
    let rebuild = () => {};
    const onChange = () => {
      stop();
      rebuild();
    };
    media.addEventListener("change", onChange);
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
        void pageVisible(el).then(() => {
          if (!el.isConnected || rise.cancelled || reducedMotion()) return;
          rise.play();
          content.play();
        });
      });
    }
    // 同じ並びを 2 周分描き、1 周進んだところで先頭に戻す。動きを減らす設定では自動では流さず、操作のときだけ動かす。
    // 横のスワイプ・ドラッグ・横スクロールは、この流れの時刻を進め戻しして動かす（折り返しは流れが受け持つので、並びの外は見えない）。
    // 上（空）と下（街）は別々に動かす。つかんだ場所が街より上なら空、街の中なら街。
    type Scroll = { anim: ReturnType<typeof animate>; duration: number; speed: number };
    const scrolls: Scroll[] = [];
    // 動きを減らす設定では流さず、操作でも動かさない（作ると transform が残り、静止した街の描画が変わる）。
    const build = () => {
      scrolls.length = 0;
      if (reducedMotion()) return;
      scope.add(() => {
        const scroll = (target: Element, duration: number, speed: number) =>
          scrolls.push({
            anim: animate(target, {
              x: ["0%", "-50%"],
              ease: "linear",
              loop: true,
              duration,
              frameRate: 30,
            }),
            duration,
            speed,
          });
        const streets = el.querySelectorAll(".streets");
        scroll(streets[0], 155000, 0.6);
        scroll(streets[1], 84000, 1);
        scroll(el.querySelector(".clouds")!, 225000, 0.4);
        scroll(el.querySelector(".stars")!, 470000, 0.2);
      });
    };
    build();
    rebuild = build; // 通常設定に戻ったときも操作できるよう作り直す
    type Group = Scroll[];
    const city = el.querySelector(".city")!;
    const inTown = (y: number) => y >= city.getBoundingClientRect().top;
    // 作り直しのあとでも使えるよう、つかんだ時点では街か空かだけを覚え、動かすときに取り出す。
    const groupOf = (town: boolean) => (town ? scrolls.slice(0, 2) : scrolls.slice(2));
    const pan = (group: Group, dx: number) => {
      if (reducedMotion()) return;
      for (const { anim, duration, speed } of group) {
        const target = anim.targets[0] as HTMLElement;
        const period = target.offsetWidth / 2;
        if (!period) continue;
        const next = anim.currentTime - (dx * speed * duration) / period;
        anim.currentTime = next < 0 ? next + duration * Math.ceil(-next / duration) : next;
      }
    };
    let drag: {
      id: number;
      x: number;
      t: number;
      v: number;
      moved: boolean;
      town: boolean;
    } | null = null;
    // 放したあとは、放す直前の速さ（px/ms）から指数で減速して止まる。
    let glide = 0;
    const startGlide = (group: Group, v: number) => {
      let last = performance.now();
      const tick = (now: number) => {
        if (reducedMotion()) return void (glide = 0);
        const dt = Math.min(now - last, 50);
        last = now;
        pan(group, v * dt);
        v *= Math.exp(-dt / 325);
        glide = Math.abs(v) > 0.02 ? requestAnimationFrame(tick) : 0;
      };
      glide = requestAnimationFrame(tick);
    };
    const down = (e: PointerEvent) => {
      if ((e.target as Element).closest("a,button,input,select,summary,[role=menuitem]")) return;
      cancelAnimationFrame(glide);
      drag = {
        id: e.pointerId,
        x: e.clientX,
        t: e.timeStamp,
        v: 0,
        moved: false,
        town: inTown(e.clientY),
      };
    };
    const up = () => {
      if (
        drag?.moved &&
        !reducedMotion() &&
        performance.now() - drag.t < 100 &&
        Math.abs(drag.v) > 0.05
      ) {
        startGlide(groupOf(drag.town), drag.v);
      }
      drag = null;
      el.style.userSelect = "";
    };
    const move = (e: PointerEvent) => {
      if (!drag || drag.id !== e.pointerId) return;
      // 離したボタンを見逃したとき（ウィンドウの外で離したなど）は、ドラッグを終える。
      if (e.pointerType === "mouse" && !e.buttons) return up();
      if (!drag.moved) {
        if (Math.abs(e.clientX - drag.x) < 6) return;
        drag.moved = true;
        el.setPointerCapture(e.pointerId);
        el.style.userSelect = "none";
      }
      const dx = e.clientX - drag.x;
      pan(groupOf(drag.town), dx);
      // 直近の速さに寄せて測る（止まってから放したときは慣性を付けない）
      drag.v = 0.6 * (dx / Math.max(1, e.timeStamp - drag.t)) + 0.4 * drag.v;
      drag.x = e.clientX;
      drag.t = e.timeStamp;
    };
    const wheel = (e: WheelEvent) => {
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) pan(groupOf(inTown(e.clientY)), -e.deltaX);
    };
    el.addEventListener("pointerdown", down);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    el.addEventListener("wheel", wheel, { passive: true });
    return () => {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      el.removeEventListener("wheel", wheel);
      cancelAnimationFrame(glide);
      media.removeEventListener("change", onChange);
      stop();
    };
  }, []);
  return ref;
}
