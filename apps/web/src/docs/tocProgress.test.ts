import { describe, expect, it } from "vitest";

import { dotX, readingPosition, segmentPath } from "@/docs/tocProgress";

describe("readingPosition", () => {
  const line = 120;

  it("最初の見出しより前は -1", () => {
    expect(readingPosition([200, 600], line, false)).toBe(-1);
  });

  it("次の見出しまでの進み具合を小数部にする", () => {
    expect(readingPosition([120, 520], line, false)).toBe(0);
    expect(readingPosition([20, 420], line, false)).toBe(0.25);
    expect(readingPosition([-380, 120, 800], line, false)).toBe(1);
  });

  it("最後の見出しより後は、最後の番号", () => {
    expect(readingPosition([-800, -400], line, false)).toBe(1);
  });

  it("ページの末尾では、読む位置に届かない見出しがあっても最後の番号", () => {
    expect(readingPosition([-100, 300, 500], line, true)).toBe(2);
  });

  it("同じ高さの見出しが続いても、割り算で壊れない", () => {
    expect(readingPosition([0, 0, 500], line, false)).toBeCloseTo(1.24);
  });
});

describe("segmentPath", () => {
  it("同じ階層はまっすぐ下ろす", () => {
    expect(segmentPath(dotX(0), dotX(0), 40)).toBe("M8 0V40");
  });

  it("階層が変わる区間は、次の項目の境目で曲げて、次の点の位置で終える", () => {
    // 高さ 40 なら、境目は下端から 12.5px 上
    expect(segmentPath(8, 22, 40)).toBe("M8 0V21.5Q8 27.5 14 27.5H16Q22 27.5 22 33.5V40");
    expect(segmentPath(22, 8, 40)).toBe("M22 0V21.5Q22 27.5 16 27.5H14Q8 27.5 8 33.5V40");
  });

  it("高さを測る前でも、負の丸みを作らない", () => {
    expect(segmentPath(8, 22, 0)).not.toContain("NaN");
    expect(segmentPath(8, 22, 0)).toContain("Q8 -12.5 8 -12.5");
  });
});
