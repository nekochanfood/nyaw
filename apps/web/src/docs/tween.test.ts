import { describe, expect, it } from "vitest";

import { easeOut, linear, tweenDuration } from "@/docs/tween";

describe("easeOut", () => {
  it("両端は変えず、始めを速く、終わりを緩やかにする", () => {
    expect([easeOut(0), easeOut(0.5), easeOut(1)]).toEqual([0, 0.875, 1]);
    expect(easeOut(0.25) - easeOut(0)).toBeGreaterThan(easeOut(1) - easeOut(0.75));
    expect(linear(0.5)).toBe(0.5);
  });
});

describe("tweenDuration", () => {
  it("移る点の数が多いほど長くし、上限を置く", () => {
    expect(tweenDuration(1)).toBe(270);
    expect(tweenDuration(-2)).toBe(390);
    expect(tweenDuration(20)).toBe(700);
  });
});
