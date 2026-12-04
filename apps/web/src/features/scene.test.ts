import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import { toScene } from "@/features/scene";

const capture = (look: string) =>
  JSON.parse(
    readFileSync(
      new URL(`../../public/scene/${look}/mirroring/scene.json`, import.meta.url),
      "utf8",
    ),
  );

describe("toScene", () => {
  const files = { bar: "bar.png", nav: "nav.png", navPx: 600 };

  it("パネルを影の余白を除いた 3:2 にし、下端をキャプチャの見える面にそろえる。バーはナビゲーションバーの下に置く", () => {
    const quads = [
      {
        role: "dashboard",
        width: 1,
        height: 0.1,
        position: [0, -0.5, -1],
        orientation: [0, 0, 0, 1],
      },
      { role: "mirroring", width: 1, height: 0.8, position: [0, 0, -1], orientation: [0, 0, 0, 1] },
      {
        role: "nav-bar",
        width: 0.3,
        height: 0.06,
        position: [0, -0.42, -1],
        orientation: [0, 0, 0, 1],
      },
    ];
    const { panel, bar, nav } = toScene(quads as never, files);
    expect(panel.width).toBeCloseTo(952);
    expect(panel.width / panel.height).toBeCloseTo(1.5);
    // 下端は、キャプチャの下端（-400mm）から影の余白（24mm）だけ上
    expect(panel.position[1] - panel.height / 2).toBeCloseTo(-376);
    // ナビゲーションバーはキャプチャのまま
    expect(nav).toEqual({ src: "nav.png", width: 300, height: 60, position: [0, -420, -1000] });
    expect(bar).toMatchObject({ src: "bar.png", width: 1000, height: 100 });
    // バーの上端（影の余白の内側）は、ナビゲーションバーの下端（影の余白 48/600 × 300 = 24mm の内側。-426mm）から
    // 20mm 下。横と奥行きはキャプチャのまま
    const [x, y, z] = bar.position;
    expect([x, z]).toEqual([0, -1000]);
    expect(y + 100 / 2 - 24).toBeCloseTo(-426 - 20);
  });

  it("書き出したどの見た目にも、バーとナビゲーションバーとパネルがある", () => {
    for (const look of ["light-en", "light-ja", "dark-en", "dark-ja"]) {
      expect(() => toScene(capture(look), files)).not.toThrow();
    }
  });
});
