/* ページ背景の円をポインターとクリック（タップ）に反応させる */
import { type RefObject, useEffect } from "react";

import { type Body, type Point, stepBubbles, wave } from "@/bubbles/field";
import { bubblesEntered } from "@/bubbles/intro";
import { reducedMotion } from "@/motion/reducedMotion";

/** 画面座標を回転中のレイヤー内座標へ変換する。描画コンテナ（`container`）外なら `null` */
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

/** ロゴのクリック領域上の操作はロゴ側で処理する */
const onLogoPart = (e: Event) => e.target instanceof Element && !!e.target.closest(".intro-hit");

/**
 * 背景の円をポインターとクリック（タップ）に反応させる（物理計算は `field.ts`）。マウスホバー時は近くの円が緩やかに避け、
 * クリック時はその地点から波紋が広がって円を押し出す。描画コンテナ内でのみ有効で、オフセットは円の `translate` に反映する。
 * タッチ入力時は指を置いている間だけ避ける。円のイントロ再生中とロゴのクリック領域上の操作は無視する
 */
export function useBubbleInteraction(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const container = ref.current;
    const layer = container?.firstElementChild;
    if (!container || !layer || reducedMotion()) return;
    const items = [...layer.querySelectorAll<HTMLElement>(".bubble")].map((node) => ({
      node,
      body: { x: 0, y: 0, r: 0, dx: 0, dy: 0, vx: 0, vy: 0 } as Body,
      /** 円要素へ最後に書き込んだ `translate` 値 */
      written: "",
    }));
    // 表示中の円一覧。縦長画面では非表示の円（サイズ0）があるため物理計算から除外する
    const shown = () => items.map((item) => item.body).filter((body) => body.r > 0);
    let pointer: Point | null = null;
    let waves: { at: number; body: Body; vx: number; vy: number }[] = [];
    let frame = 0;
    let last = 0;

    // 画面サイズ変更で円の位置も変わるため、使用ごとにレイアウト座標を読み取る（`transform` の影響を受けない）
    const measure = () => {
      for (const { node, body } of items) {
        body.r = node.offsetWidth / 2;
        body.x = node.offsetLeft + body.r;
        body.y = node.offsetTop + body.r;
      }
    };
    // ローディング画面の円が前面にある間にページ側の円だけ動かすと、オフセットが生じて二重に見える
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
      // 円レイヤーは回転し続けるため、ポインターがコンテナ内にある間は円が静止していてもループを継続する。
      // コンテナ外に出たら次にポインターが動くまで停止する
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
    // `click` はスクロール操作では発火しない。キーボード操作時（`detail` が0）は座標を持たないため無視する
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
