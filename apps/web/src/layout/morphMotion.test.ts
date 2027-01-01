import { describe, expect, it } from "vitest";

import { CENTER, CORNER, stretchBox } from "@/layout/morphMotion";

describe("ボタンから面への伸び縮み", () => {
  const surface = { width: 300, height: 250 };
  // 面の右下と中央にあるボタン
  const corner = { anchor: CORNER, button: { left: 100, top: 200, width: 200, height: 50 } };
  const center = {
    anchor: CENTER,
    button: { left: 50, top: 100, width: 200, height: 50 },
  };

  for (const { anchor, button } of [corner, center]) {
    const box = (w: number, h: number) =>
      stretchBox({ w, h, right: 0, bottom: 0 }, button, surface, anchor);

    it(`閉じた姿はボタンに、開いた姿は面に重なる（軸 ${anchor}）`, () => {
      expect(box(0, 0)).toEqual({ ...button, round: 25 });
      expect(box(1, 1)).toEqual({ left: 0, top: 0, ...surface, round: 25 });
    });

    it(`途中でも軸の位置は動かず、行き過ぎても上下の軸は保つ（軸 ${anchor}）`, () => {
      for (const h of [-0.5, -0.1, 0, 0.5, 1, 1.1]) {
        const { left, top, width, height } = box(0.5, h);
        expect(top + anchor * height).toBeCloseTo(anchor * surface.height);
        if (h < 0 || h > 1) continue;
        expect(left + anchor * width).toBeCloseTo(anchor * surface.width);
      }
    });
  }

  it("伸びすぎると細く、つぶれると太くなる。つぶれるのは高さの4分の1まで", () => {
    const { anchor, button } = corner;
    const still = { right: 0, bottom: 0 };
    const long = stretchBox({ w: 1, h: 1.1, ...still }, button, surface, anchor);
    expect(long.width).toBeLessThan(surface.width);
    const squashed = stretchBox({ w: 0, h: -1, ...still }, button, surface, anchor);
    expect(squashed.width).toBeGreaterThan(button.width);
    expect(squashed.height).toBeGreaterThanOrEqual(button.height * 0.75);
  });

  it("反動では、左上を残して右端と下端だけがふくらむ", () => {
    const { anchor, button } = corner;
    const box = stretchBox({ w: 0, h: 0, right: 8, bottom: 10 }, button, surface, anchor);
    expect(box).toMatchObject({ left: button.left, top: button.top, width: 208, height: 60 });
  });
});
