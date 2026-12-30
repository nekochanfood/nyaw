import { describe, expect, it } from "vitest";

import { buildStyleLottie, STYLE_LOTTIE_HEIGHT, STYLE_LOTTIE_WIDTH } from "@/docs/styleLottie";

describe("スタイルの Lottie（styleLottie）", () => {
  it("イマーシブとコンパクトのアニメーションを生成する", () => {
    const immersive = buildStyleLottie("immersive");
    const compact = buildStyleLottie("compact");
    expect(immersive.w).toBe(STYLE_LOTTIE_WIDTH);
    expect(immersive.h).toBe(STYLE_LOTTIE_HEIGHT);
    expect(immersive.fr).toBe(60);
    expect(immersive.op).toBe(240);
    expect(Array.isArray(immersive.layers)).toBe(true);
    expect((immersive.layers as unknown[]).length).toBe(3);
    expect(Array.isArray(compact.layers)).toBe(true);
    expect((compact.layers as unknown[]).length).toBe(7);
  });
});
