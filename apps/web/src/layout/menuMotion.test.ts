import { describe, expect, it } from "vitest";

import { CLOSE_MS, OPEN_MS, TRAVEL_MS } from "@/layout/menuMotion";

describe("メニューの時間", () => {
  it("開く時間は、閉じ終わりまでの余韻を含む時間より短い", () => {
    expect(OPEN_MS).toBeLessThan(CLOSE_MS);
  });

  it("中心の移動は、大きさの変化より先に着く", () => {
    expect(TRAVEL_MS).toBeLessThan(OPEN_MS);
  });
});
