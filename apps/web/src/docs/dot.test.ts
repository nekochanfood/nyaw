import { describe, expect, it } from "vitest";

import { dotState, lineLength, reachedDot } from "@/docs/dot";

describe("dotState", () => {
  it("現在の点より前は点灯し、次の点は輪にする", () => {
    expect([0, 1, 2, 3].map((index) => dotState(index, 1))).toEqual([
      "lit",
      "current",
      "next",
      "ahead",
    ]);
    expect(dotState(0, -1)).toBe("next");
  });
});

describe("reachedDot", () => {
  it("線の先が点の縁に届くまで、点灯しない", () => {
    expect([0, 0.5, 0.89, 0.91, 1].map(reachedDot)).toEqual([0, 0, 0, 1, 1]);
    expect([-1, -0.5, -0.05].map(reachedDot)).toEqual([-1, -1, 0]);
  });
});

describe("lineLength", () => {
  const stops = [20, 58, 96];

  it("点の位置では、その点の中心まで引く", () => {
    expect([-1, 0, 1, 2].map((position) => lineLength(stops, position))).toEqual([0, 20, 58, 96]);
  });

  it("点の間は、前後の距離を按分する", () => {
    expect(lineLength(stops, -0.5)).toBe(10);
    expect(lineLength(stops, 1.5)).toBe(77);
  });

  it("項目を描いていないときと、項目より先の位置でも、数を返す", () => {
    expect(lineLength([], 1.5)).toBe(0);
    expect(lineLength(stops, 4)).toBe(96);
  });
});
