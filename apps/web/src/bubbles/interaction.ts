/* ページの丸を、ポインターとクリック（タップ）に応えさせる */
import { type RefObject, useEffect } from "react";

import { type Body, type Point, stepBubbles, wave } from "@/bubbles/field";
import { bubblesEntered } from "@/bubbles/intro";
import { reducedMotion } from "@/motion/reducedMotion";

/** 画面の位置を、回している層の中の位置にする。丸を描く範囲（container）の外なら null */
function toLayer(container: Element, layer: Element, at: Point): Point | null {
  const box = container.getBoundingClientRect();
  if (at.x < box.left || at.x > box.right || at.y < box.top || at.y > box.bottom) return null;
  const style = getComputedStyle(layer);
  const angle = ((Number.parseFloat(style.rotate) || 0) * Math.PI) / 180;
  const x = at.x - box.left - box.width / 2;
  const y = at.y - box.top - box.height / 2;
  return {
    x: x * Math.cos(angle) + y * Math.sin(angle) + box.width / 2,
    y: y * Math.cos(angle) - x * Math.sin(angle) + box.height / 2,
  };
}

/** ロゴの押せる範囲の上の操作は、ロゴのもの */
const onLogoPart = (e: Event) => e.target instanceof Element && !!e.target.closest(".intro-hit");

/**
 * 丸を、ポインターとクリック（タップ）に応えさせる（動きは field.ts）。マウスを乗せると近くの丸がそっと避け、
 * 押すとその場所から波が広がって丸が少し押される。丸を描く範囲の中だけで働き、ずれは丸の translate に書く。
 * タッチでは、指を置いている間だけ避ける。丸のイントロの間と、ロゴの押せる範囲の上の操作には応えない
 */
export function useBubbleInteraction(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const container = ref.current;
    const layer = container?.firstElementChild;
    if (!container || !layer || reducedMotion()) return;
    const items = [...layer.querySelectorAll<HTMLElement>(".bubble")].map((node) => ({
      node,
      body: { x: 0, y: 0, r: 0, dx: 0, dy: 0, vx: 0, vy: 0 } as Body,
      /** 丸に最後に書いた translate */
      written: "",
    }));
    // 画面に出している丸。縦長の画面では出さない丸があり（大きさが 0）、動きの計算に入れない
    const shown = () => items.map((item) => item.body).filter((body) => body.r > 0);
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
    // 読み込み画面の丸が上にある間にページの丸だけを動かすと、ずれて二重に見える
    const ready = () =>
      bubblesEntered() &&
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
      const local = pointer && ready() ? toLayer(container, layer, pointer) : null;
      const moving = stepBubbles(shown(), local, dt);
      for (const item of items) {
        const translate = `${item.body.dx.toFixed(1)}px ${item.body.dy.toFixed(1)}px`;
        if (translate !== item.written) item.node.style.translate = item.written = translate;
      }
      // 丸は回り続けるので、ポインターが丸の範囲の中にある間は、丸が止まっていても追う。外にあれば、次に
      // ポインターが動くまで止まる
      frame = moving || waves.length || local ? requestAnimationFrame(tick) : 0;
    };
    const wake = () => {
      if (frame) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    };

    const track = (e: PointerEvent) => {
      pointer = onLogoPart(e) ? null : { x: e.clientX, y: e.clientY };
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
      if (!e.detail || onLogoPart(e) || !ready()) return;
      measure();
      const from = toLayer(container, layer, { x: e.clientX, y: e.clientY });
      if (!from) return;
      const now = performance.now();
      for (const body of shown()) {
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
