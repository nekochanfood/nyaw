import { describe, expect, it } from "vitest";

import { CLOSE_MS, healPoints, OPEN_MS, TRAVEL_MS } from "@/layout/menuMotion";

describe("メニューの時間", () => {
  it("開く時間は、閉じ終わりまでの余韻を含む時間より短い", () => {
    expect(OPEN_MS).toBeLessThan(CLOSE_MS);
  });

  it("中心の移動は、大きさの変化より先に着く", () => {
    expect(TRAVEL_MS).toBeLessThan(OPEN_MS);
  });
});

describe("横に長い凹みを本来の角へ戻す途中の形", () => {
  // 左辺から円の下端を通って上辺へ着く、凹みの曲線に似た点（下端は 5 番目）
  const curve = [
    [0, 71],
    [4, 62],
    [12, 59],
    [17, 60],
    [24, 63],
    [32, 64],
    [50, 58],
    [64, 32],
    [60, 17],
    [59, 12],
    [71, 0],
  ];
  const corner = 32;

  it("両端の曲線は、長さによらず同じ形のまま、間の直線だけが縮む", () => {
    for (const heal of [0, 0.3, 0.7]) {
      const base = healPoints(curve, corner, heal);
      for (const extend of [56, 112, 168]) {
        const line = extend * (1 - heal);
        const long = healPoints(curve, corner, heal, extend);
        long.forEach(([x, y], i) => {
          expect(x! - base[i]![0]!).toBeCloseTo(i > 5 ? line : 0);
          expect(y).toBe(base[i]![1]);
        });
      }
    }
  });

  it("戻りきると、長さによらず本来の角になる", () => {
    expect(healPoints(curve, corner, 1, 168)).toEqual(healPoints(curve, corner, 1));
  });
});
