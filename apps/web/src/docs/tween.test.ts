import { describe, expect, it } from "vitest";

import { reachedDot } from "@/docs/dot";
import { easeInOutCirc, lineDuration, linear, tweenDuration } from "@/docs/tween";

describe("easeInOutCirc", () => {
  it("両端と中央は変えず、始めと終わりを緩やかにする", () => {
    expect([easeInOutCirc(0), easeInOutCirc(0.5), easeInOutCirc(1)]).toEqual([0, 0.5, 1]);
    expect(easeInOutCirc(0.25)).toBeCloseTo((1 - Math.sqrt(0.75)) / 2);
    // 前半と後半は点対称
    expect(easeInOutCirc(0.2) + easeInOutCirc(0.8)).toBeCloseTo(1);
    expect(linear(0.25)).toBe(0.25);
  });
});

describe("reachedDot", () => {
  it("線の先が点の縁に届くまで、点灯しない", () => {
    expect([0, 0.5, 0.89, 0.91, 1].map(reachedDot)).toEqual([0, 0, 0, 1, 1]);
    expect([-1, -0.5, -0.05].map(reachedDot)).toEqual([-1, -1, 0]);
  });
});

describe("lineDuration", () => {
  it("移る点の数が多いほど長くし、上限を置く", () => {
    expect([lineDuration(1), lineDuration(-2), lineDuration(20)]).toEqual([500, 620, 900]);
  });
});

describe("tweenDuration", () => {
  it("移る点の数が多いほど長くし、上限を置く", () => {
    expect(tweenDuration(1)).toBe(270);
    expect(tweenDuration(-2)).toBe(390);
    expect(tweenDuration(20)).toBe(700);
  });
});
