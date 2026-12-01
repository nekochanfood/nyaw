import { useRouterState } from "@tanstack/react-router";
import { type CSSProperties, type Ref, useEffect, useLayoutEffect, useRef } from "react";

import { type Body, type Point, stepBubbles, wave } from "@/layout/bubbleField";
import { reducedMotion } from "@/motion/reducedMotion";

/*
  フルロゴ（assets/logos/Logo_Full_*.svg）の地の円をもとにした並び。[中心の x, 中心の y, 半径, 濃さ] は SVG の座標で、
  ロゴの 12 個は半径がロゴのまま。ロゴでは一部の丸が重なっているので、離れるところまで位置だけをずらしてある
  （bubbles.test.ts が確かめる）。ロゴでしっぽがある右上は丸がなく、背景では空いて見えるので、最後の 2 個を足した。
  丸は多いと不快に見えるので、これ以上は増やさない
*/
export const BUBBLES = [
  [62.14, 141.12, 54.14, "strong"],
  [226, 178.5, 54.14, "strong"],
  [172.5, -22.8, 54.14, "strong"],
  [340.4, 145.6, 54.14, "strong"],
  [223.6, 44.8, 20.34, "strong"],
  [51.5, 54.1, 21.84, "strong"],
  [146.3, 97.2, 21.84, "strong"],
  [110.5, 51.3, 28.28, "soft"],
  [238.4, 92.8, 21.12, "soft"],
  [147.4, 146.1, 21.12, "soft"],
  [197.3, 106.2, 15.33, "soft"],
  [178.4, 52.9, 15.33, "soft"],
  [284, 50, 28.28, "strong"],
  [272, -10, 21.12, "soft"],
] as const;

/** ロゴの中心。並びはここをカードの中央に合わせる */
export const CENTER = { x: 176.245, y: 75.095 };

const fromCenter = ([x, y]: (typeof BUBBLES)[number]) => Math.hypot(x - CENTER.x, y - CENTER.y);

/** 丸のイントロで入る順番（BUBBLES と同じ並び）。中央に近い丸が先で、0 から数える */
export const INTRO_ORDER = BUBBLES.map(
  (bubble) => BUBBLES.filter((other) => fromCenter(other) < fromCenter(bubble)).length,
);

// 灰色を 2 段階の濃さで透かす。ライトのカードの上では、ロゴの地の円（Latte の Crust と Mantle）とほぼ同じ色になる
const TONES = { strong: 20, soft: 10 } as const;

/** スクロールした長さのうち、丸が画面の上で動く割合。丸はカードの中にあるので、残りの分はカードに対して下へ送る */
const SCROLL_RATIO = 0.25;
/** スクロールを追いかける速さ（ms）。残りの距離が約 1/3 になるまでの時間 */
const FOLLOW_MS = 120;

/**
 * 回転の向き（イントロの回り込みと、常時の回転）は、丸を出すたびにランダムに決める。<html> の data-bubbles-ccw が
 * あれば反時計回り。途中で変えると丸が飛ぶので、最初の描画の前に決める（`<head>` に埋め込む）
 */
export const bubbleTurnScript = `document.documentElement.toggleAttribute("data-bubbles-ccw",Math.random()<0.5)`;

/**
 * 丸のイントロを始める（styles.css の .bubble）。返す Promise は、全部の丸が入り終えたら解決する（丸がないときや、
 * 動きを減らす設定のときはすぐ）。ロゴの再生中に React の状態を変えると、ハイドレーションが割り込んで再生がカクつく
 * ことがあるので、サーバーの HTML にある丸を <html> の属性で直接動かす
 */
export function enterBubbles() {
  document.documentElement.dataset.bubblesIn = "";
  // 丸に掛かる動きはイントロのトランジションだけ（常時の回転は層に掛ける）
  const intro = [...document.querySelectorAll(".bubble")].flatMap((el) => el.getAnimations());
  return Promise.allSettled(intro.map((animation) => animation.finished));
}

/** スクロールを少し遅れて追いかけ、丸を送る長さを el の --bubble-scroll に書く */
function useScrollLink(ref: { current: HTMLElement | null }) {
  useEffect(() => {
    const el = ref.current;
    if (!el || reducedMotion()) return;
    let at = window.scrollY;
    let frame = 0;
    let last = 0;
    const apply = () => el.style.setProperty("--bubble-scroll", `${at * (SCROLL_RATIO - 1)}px`);
    const tick = (now: number) => {
      at += (window.scrollY - at) * (1 - Math.exp(-Math.max(now - last, 0) / FOLLOW_MS));
      last = now;
      if (Math.abs(window.scrollY - at) < 0.5) {
        at = window.scrollY;
        frame = 0;
      } else {
        frame = requestAnimationFrame(tick);
      }
      apply();
    };
    const follow = () => {
      if (frame) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    };
    apply();
    window.addEventListener("scroll", follow, { passive: true });
    return () => {
      window.removeEventListener("scroll", follow);
      cancelAnimationFrame(frame);
    };
  }, [ref]);
}

/**
 * 丸を、ポインターとクリック（タップ）に応えさせる（動きは bubbleField.ts）。マウスを乗せると近くの丸がそっと避け、
 * 押すとその場所から波が広がって丸が少し押される。本文のカードの中だけで働き、ずれは丸の translate に書く。
 * 丸のイントロの間は働かない。タッチでは、指を置いている間だけ避ける。ロゴの押せる範囲（.intro-hit）の上の操作は
 * ロゴのもので、丸は応えない
 */
function useInteraction(ref: { current: HTMLElement | null }) {
  useEffect(() => {
    const el = ref.current;
    const layer = el?.firstElementChild as HTMLElement | null | undefined;
    if (!el || !layer || reducedMotion()) return;
    const items = [...layer.querySelectorAll<HTMLElement>(".bubble")].map((node) => ({
      node,
      body: { x: 0, y: 0, r: 0, dx: 0, dy: 0, vx: 0, vy: 0 } as Body,
    }));
    const bodies = items.map((item) => item.body);
    let pointer: Point | null = null;
    let waves: { at: number; body: Body; vx: number; vy: number }[] = [];
    let frame = 0;
    let last = 0;

    // 画面の大きさが変わると丸の位置も変わるので、使うたびに配置を読む（transform の影響は受けない）
    const measure = () => {
      for (const { node, body } of items) {
        body.r = node.offsetWidth / 2;
        body.x = node.offsetLeft + body.r;
        body.y = node.offsetTop + body.r;
      }
    };
    // 画面の位置を、送って回している層の中の位置にする。カードの外なら null
    const toLayer = (at: Point | null): Point | null => {
      if (!at) return null;
      const box = el.getBoundingClientRect();
      if (at.x < box.left || at.x > box.right || at.y < box.top || at.y > box.bottom) return null;
      const style = getComputedStyle(layer);
      const angle = ((Number.parseFloat(style.rotate) || 0) * Math.PI) / 180;
      const shift = Number.parseFloat(style.translate.split(" ")[1] ?? "") || 0;
      const x = at.x - box.left - box.width / 2;
      const y = at.y - box.top - box.height / 2 - shift;
      return {
        x: x * Math.cos(angle) + y * Math.sin(angle) + box.width / 2,
        y: y * Math.cos(angle) - x * Math.sin(angle) + box.height / 2,
      };
    };
    // 読み込み画面の丸が上にある間にページの丸だけを動かすと、ずれて二重に見える
    const settled = () =>
      "bubblesIn" in document.documentElement.dataset &&
      !document.querySelector('#loading-screen:not([style*="display: none"])') &&
      items.every(({ node }) => node.getAnimations().length === 0);

    const tick = (now: number) => {
      const dt = Math.min(Math.max(now - last, 0) / 1000, 1 / 30);
      last = now;
      measure();
      waves = waves.filter(({ at, body, vx, vy }) => {
        if (at > now) return true;
        body.vx += vx;
        body.vy += vy;
        return false;
      });
      const local = settled() ? toLayer(pointer) : null;
      const moving = stepBubbles(bodies, local, dt);
      for (const { node, body } of items) node.style.translate = `${body.dx}px ${body.dy}px`;
      // 丸は回り続けるので、ポインターがある間は止まっていても追う
      frame = moving || waves.length || pointer ? requestAnimationFrame(tick) : 0;
    };
    const wake = () => {
      if (frame) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    };

    const onLogo = (e: Event) => e.target instanceof Element && !!e.target.closest(".intro-hit");
    const track = (e: PointerEvent) => {
      pointer = onLogo(e) ? null : { x: e.clientX, y: e.clientY };
      wake();
    };
    const release = (e: PointerEvent) => {
      if (e.pointerType === "touch") pointer = null;
    };
    const leave = (e: PointerEvent) => {
      if (!e.relatedTarget) pointer = null;
    };
    // click はスクロールのための指の動きでは起きない。キーボードで押したとき（detail が 0）は位置がない
    const press = (e: MouseEvent) => {
      if (!e.detail || onLogo(e) || !settled()) return;
      measure();
      const from = toLayer({ x: e.clientX, y: e.clientY });
      if (!from) return;
      const now = performance.now();
      for (const body of bodies) {
        const { delay, vx, vy } = wave(body, from);
        waves.push({ at: now + delay, body, vx, vy });
      }
      wake();
    };
    const listening = new AbortController();
    const options = { passive: true, signal: listening.signal };
    window.addEventListener("pointermove", track, options);
    window.addEventListener("pointerdown", track, options);
    window.addEventListener("pointerup", release, options);
    window.addEventListener("pointercancel", release, options);
    window.addEventListener("pointerout", leave, options);
    window.addEventListener("click", press, options);
    return () => {
      listening.abort();
      cancelAnimationFrame(frame);
    };
  }, [ref]);
}

/** 丸を出すページ（ランディングページ）にいるか */
export const useBubblesPage = () =>
  useRouterState({ select: (s) => s.matches.some((m) => m.routeId === "/$locale/") });

/** 丸を並べて描くだけの部品。親いっぱいに広がる。動かし方は styles.css の .bubble */
export function BubbleField({ ref }: { ref?: Ref<HTMLDivElement> }) {
  return (
    <div ref={ref} aria-hidden className="bubbles">
      <div className="bubble-layer absolute inset-0">
        {BUBBLES.map((bubble, i) => {
          const [x, y, r, tone] = bubble;
          // 中央から丸へ向かう向き。イントロでは、この向きへカードの外まで離れた位置から集まる
          const length = fromCenter(bubble);
          return (
            <span
              key={`${x},${y}`}
              className="bubble absolute rounded-full"
              style={
                {
                  "--x": x - CENTER.x,
                  "--y": y - CENTER.y,
                  "--r": r,
                  "--dx": (x - CENTER.x) / length,
                  "--dy": (y - CENTER.y) / length,
                  "--order": INTRO_ORDER[i],
                  background: `color-mix(in srgb, var(--ctp-overlay0) ${TONES[tone]}%, transparent)`,
                } as CSSProperties
              }
            />
          );
        })}
      </div>
    </div>
  );
}

/**
 * ランディングページの本文の後ろの背景の効果。ロゴの地の円をもとにした並びの丸が、全体でゆっくり回り続け、
 * スクロールに合わせて送られる。丸ごとに速さや大きさを変えると奥行きの差（視差）に見えるので、どの丸も同じように
 * 動かす。
 * ロゴのイントロに合わせて、カードの外から集まってくる（丸のイントロ。enterBubbles で始める）。動きを減らす設定では、
 * 最初から置いて止める。
 *
 * 親（SiteLayout の本文のカード）いっぱいに広がって中身の後ろに描くので、親に `relative isolate` を付ける。
 * ページの中身（PageTransition）はロゴの再生が終わるまで透明なので、その外に置く。並べ方は styles.css の .bubble
 */
export function Bubbles() {
  const ref = useRef<HTMLDivElement>(null);
  useScrollLink(ref);
  useInteraction(ref);
  // 外れたら、次に置いたときにイントロからやり直す。開発時の StrictMode は外さずに後始末だけを呼ぶので、
  // 実際に外れたことを確かめる
  useLayoutEffect(() => {
    const el = ref.current;
    return () =>
      queueMicrotask(() => {
        if (el?.isConnected) return;
        delete document.documentElement.dataset.bubblesIn;
        // 次に出すときの向きを決め直す
        document.documentElement.toggleAttribute("data-bubbles-ccw", Math.random() < 0.5);
      });
  }, []);
  return <BubbleField ref={ref} />;
}
