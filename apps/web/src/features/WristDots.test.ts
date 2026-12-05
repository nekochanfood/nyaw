import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { CELLS, COLS, DESIGNS, ROWS, place } from "./WristDots";

describe("WristDots", () => {
  it("文字盤のデザインは、撮る順（features.toml）と合う", () => {
    const toml = readFileSync(
      fileURLToPath(new URL("../../studio/features.toml", import.meta.url)),
      "utf8",
    );
    const shot = toml.slice(toml.indexOf('name = "wrist"'));
    const taken = [...shot.matchAll(/wrist_design = "(\w+)"/g)].map((m) => m[1]);
    expect(taken).toEqual(DESIGNS);
  });

  it("隣り合う文字盤は、どれもデザインが違う", () => {
    for (let i = 0; i < ROWS * COLS; i++) {
      for (let j = i + 1; j < ROWS * COLS; j++) {
        const a = place(i);
        const b = place(j);
        // 隣どうしは、中心の間がちょうど 1
        if (Math.abs(Math.hypot(a.x - b.x, a.y - b.y) - 1) > 1e-9) continue;
        expect(DESIGNS[CELLS[i]], `${i} と ${j}`).not.toBe(DESIGNS[CELLS[j]]);
      }
    }
  });
});
