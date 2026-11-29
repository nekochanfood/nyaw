import { describe, expect, it } from "vitest";

import { easeInOutCirc, lineDuration, linear, outlineDuration } from "@/docs/tween";

describe("easeInOutCirc", () => {
  it("両端と中央は変えず、始めと終わりを緩やかにする", () => {
    expect([easeInOutCirc(0), easeInOutCirc(0.5), easeInOutCirc(1)]).toEqual([0, 0.5, 1]);
    expect(easeInOutCirc(0.25)).toBeCloseTo((1 - Math.sqrt(0.75)) / 2);
    // 前半と後半は点対称
    expect(easeInOutCirc(0.2) + easeInOutCirc(0.8)).toBeCloseTo(1);
    expect(linear(0.25)).toBe(0.25);
  });
});

describe("lineDuration", () => {
  it("移る点の数が多いほど長くし、上限を置く", () => {
    expect([lineDuration(1), lineDuration(-2), lineDuration(20)]).toEqual([500, 620, 900]);
  });
});

describe("outlineDuration", () => {
  it("移る点の数が多いほど長くし、上限を置く", () => {
    expect(outlineDuration(1)).toBe(270);
    expect(outlineDuration(-2)).toBe(390);
    expect(outlineDuration(20)).toBe(700);
  });
});
