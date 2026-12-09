import { describe, expect, it } from "vitest";

import { lineShape, lineX, STEP } from "@/docs/categoryLine";

describe("lineShape", () => {
  it("つながない線は、手前に曲がりを持たない", () => {
    expect(lineShape(false).head).toBe(0);
  });

  it("つなぐ線は、曲がりの先から縦線を始め、曲がりの長さは縦線の上端より長い", () => {
    const { top, head } = lineShape(true);
    expect(top).toBeGreaterThan(lineShape(false).top);
    expect(head).toBeGreaterThan(top - lineShape(false).top);
  });
});

describe("lineX", () => {
  it("カテゴリが 1 つ深くなるごとに STEP だけ右へずれる", () => {
    expect(lineX(1) - lineX(0)).toBe(STEP);
  });
});
