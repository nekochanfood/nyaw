import { describe, expect, it } from "vitest";

import { dotX, fitPositions, lineLength, readingPosition, segmentPath } from "@/docs/tocProgress";

describe("readingPosition", () => {
  const line = 120;

  it("最初の見出しより前は -1", () => {
    expect(readingPosition([200, 600], line)).toBe(-1);
  });

  it("次の見出しまでの進み具合を小数部にする", () => {
    expect(readingPosition([120, 520], line)).toBe(0);
    expect(readingPosition([20, 420], line)).toBe(0.25);
    expect(readingPosition([-380, 120, 800], line)).toBe(1);
  });

  it("最後の見出しより後は、最後の番号", () => {
    expect(readingPosition([-800, -400], line)).toBe(1);
  });

  it("同じ高さの見出しが続いても、割り算で壊れない", () => {
    expect(readingPosition([0, 0, 500], line)).toBeCloseTo(1.24);
  });
});

describe("fitPositions", () => {
  it("本文の末尾までに読む位置に来る見出しは、そのままにする", () => {
    expect(fitPositions([100, 400, 700], 700)).toEqual([100, 400, 700]);
  });

  it("末尾より先になる見出しは、末尾の手前に詰め、最後の見出しは末尾で点灯する", () => {
    // 末尾の 800 より 200 先なので、600 から後を半分に詰める
    expect(fitPositions([100, 600, 800, 1000], 800)).toEqual([100, 600, 700, 800]);
  });

  it("順序を保つ", () => {
    const fitted = fitPositions([-50, 40, 90, 400, 900], 100);
    expect(fitted).toEqual([...fitted].sort((a, b) => a - b));
    expect(fitted.at(-1)).toBeCloseTo(100);
  });

  it("本文が画面に収まるページでも、先頭では点灯させず、少し送れば点灯する", () => {
    for (const position of fitPositions([150, 300], -200)) {
      expect(position).toBeGreaterThan(0);
      expect(position).toBeLessThanOrEqual(1);
    }
  });

  it("見出しが見つからないときは、そのままにする", () => {
    expect(fitPositions([100, Infinity], 500)).toEqual([100, Infinity]);
    expect(fitPositions([], 500)).toEqual([]);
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
