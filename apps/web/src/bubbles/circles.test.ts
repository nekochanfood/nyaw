import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { BUBBLES, fromCenter, INTRO_ORDER } from "@/bubbles/circles";
import { SWEEP } from "@/layout/brandWipe";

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
    const distances = BUBBLES.map(fromCenter);
    const inOrder = [...distances.keys()].sort((a, b) => INTRO_ORDER[a] - INTRO_ORDER[b]);
    expect(inOrder.map((i) => distances[i])).toEqual([...distances].sort((a, b) => a - b));
  });

  // 全部の丸が、地の色の塗り替え（帯と同じ時間）が終わるまでに置き場所へ着き終える。回り込みの余韻は含めない
  it("イントロの移動は、塗り替えが終わるまでに終わる", () => {
    const css = readFileSync(new URL("./bubbles.css", import.meta.url), "utf8");
    const [, gather, stagger] = css
      .match(/transform ([\d.]+)s cubic-bezier\([^)]*\) calc\(var\(--order\) \* (\d+)ms\)/)!
      .map(Number);
    const wipeMs = ((SWEEP.to - SWEEP.from) / 60) * 1000;
    expect(Math.max(...INTRO_ORDER) * stagger + gather * 1000).toBeLessThanOrEqual(wipeMs);
  });
});
