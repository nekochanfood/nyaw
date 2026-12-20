import { expect, it } from "vitest";

import { introDelay, ROW_MS } from "@/layout/cornerIntro";

it("角のボタンは左上、右上、右下の順に出し、登場の時間を過ぎたら待たせない", () => {
  const [left, right, bottom] = (["top-left", "top-right", "bottom-right"] as const).map((corner) =>
    introDelay(corner, 1000),
  );
  expect(left).toBeGreaterThan(0);
  // 左上の並びの 2 つ目は、右上より先
  expect(right).toBeGreaterThan(left! + ROW_MS);
  expect(bottom).toBeGreaterThan(right!);
  expect(introDelay("bottom-right", 1000 + bottom! - 100)).toBeCloseTo(100);
  expect(introDelay("bottom-right", 10_000)).toBe(0);
});
