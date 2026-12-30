import type { UseEmblaCarouselType } from "embla-carousel-react";

type Embla = NonNullable<UseEmblaCarouselType[1]>;

/** Embla が位置を更新する間隔（ms）と、`scrollTo` の既定の長さ、摩擦（`embla-carousel` の内部の定数と同じ値） */
const STEP_MS = 1000 / 60;
const BASE_DURATION = 25;
const BASE_FRICTION = 0.68;
/** 目標までの残りと速度がどちらもこの値（px）を下回ったら、軌道を終える */
const REST = 0.02;
const MAX_STEPS = 600;

type Motion = {
  /** 表示中の位置（`previous` と `location` の間） */
  offset: number;
  previous: number;
  location: number;
  velocity: number;
  target: number;
  duration: number;
};

/**
 * Embla が `target` へ止まるまでの軌道を、表示中の位置を時刻0として返す。計算は Embla の `ScrollBody.seek` と同じ。
 * 摩擦は読み取れないため、指を離したときに長さと一緒に決まる関係（`DragHandler` の `up`）から求める
 */
export function trajectory({ offset, previous, location, velocity, target, duration }: Motion) {
  const friction = BASE_FRICTION + (BASE_DURATION - duration) / 500;
  const shown = location === previous ? 1 : (offset - previous) / (location - previous);
  const points = [{ x: offset, t: 0 }];
  let x = location;
  let v = velocity;
  let t = (1 - shown) * STEP_MS;
  for (let i = 0; i < MAX_STEPS; i++) {
    if (t > 0) points.push({ x, t });
    if (Math.abs(target - x) < REST && Math.abs(v) < REST) break;
    v = (v + (target - x) / duration) * friction;
    x += v;
    t += STEP_MS;
  }
  return points;
}

/**
 * スライドが止まるまでの移動を、コンポジターのアニメーション（WAAPI）で再生する。Chrome は指が離れている間、メインスレッドの
 * フレームを毎秒60回に抑えるため、Embla が毎フレーム書く `transform` では、120Hz の画面で指を離した途端に動きが粗くなる。
 * Embla の計算とイベントはそのまま動き、同じ軌道を同じ時刻で上から再生するので、途中で止めても位置は飛ばない。
 * 戻り値で解除する
 */
export function glide(api: Embla) {
  let armed = false;
  let anim: Animation | undefined;
  const arm = () => {
    armed = true;
  };
  const stop = () => {
    armed = false;
    anim?.cancel();
    anim = undefined;
  };
  const play = () => {
    if (!armed) return;
    const { dragHandler, scrollBody, location, previousLocation, offsetLocation, target } =
      api.internalEngine();
    if (dragHandler.pointerDown()) return;
    armed = false;
    const duration = scrollBody.duration();
    if (!duration) return;
    const points = trajectory({
      offset: offsetLocation.get(),
      previous: previousLocation.get(),
      location: location.get(),
      velocity: scrollBody.velocity(),
      target: target.get(),
      duration,
    });
    const total = points.at(-1)!.t;
    if (!total) return;
    const next = api.containerNode().animate(
      points.map(({ x, t }) => ({ transform: `translate3d(${x}px,0px,0px)`, offset: t / total })),
      { duration: total },
    );
    // このフレームの時刻から始め、Embla の計算と時刻をそろえる
    next.startTime = document.timeline.currentTime;
    anim?.cancel();
    anim = next;
  };
  api
    .on("select", arm)
    .on("pointerUp", arm)
    .on("scroll", play)
    .on("pointerDown", stop)
    .on("reInit", stop)
    .on("destroy", stop);
  return () => {
    stop();
    api
      .off("select", arm)
      .off("pointerUp", arm)
      .off("scroll", play)
      .off("pointerDown", stop)
      .off("reInit", stop)
      .off("destroy", stop);
  };
}
