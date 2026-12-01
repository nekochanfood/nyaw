import { describe, expect, it } from "vitest";

import { BUBBLES, CENTER, INTRO_ORDER } from "@/layout/Bubbles";

describe("背景の丸", () => {
  // 丸は層ごと一緒に回って送られるので、置いた位置で離れていれば重ならない。縦長の画面では x と y を入れ替えるだけ
  it("重ならない", () => {
    const touching = BUBBLES.flatMap(([x, y, r], i) =>
      BUBBLES.slice(i + 1)
        .filter(([a, b, q]) => Math.hypot(a - x, b - y) <= r + q)
        .map((other) => `${x},${y} と ${other[0]},${other[1]}`),
    );
    expect(touching).toEqual([]);
  });

  // 内側の丸が先に動けば、イントロの途中で丸どうしが置いた位置より近づくことはない
  it("イントロは中央に近い丸から順に入る", () => {
    const distances = BUBBLES.map(([x, y]) => Math.hypot(x - CENTER.x, y - CENTER.y));
    const inOrder = [...distances.keys()].sort((a, b) => INTRO_ORDER[a] - INTRO_ORDER[b]);
    expect(inOrder.map((i) => distances[i])).toEqual([...distances].sort((a, b) => a - b));
  });
});
