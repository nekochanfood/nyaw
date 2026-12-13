import { describe, expect, it } from "vitest";

import { CHILD_PADDING, LINE_X, lineTop, OUTER_PADDING } from "@/docs/categoryLine";

describe("lineTop", () => {
  it("入れ子のカテゴリの線は、親の線の上の自分の点から始め、いちばん外のカテゴリの線より上で始まる", () => {
    expect(lineTop(true)).toBeLessThan(lineTop(false));
  });
});

describe("寸法", () => {
  it("点と線はいちばん外のカテゴリのアイコンの中心の真下に置き、中の項目はその右から始める", () => {
    expect(LINE_X).toBeGreaterThan(OUTER_PADDING);
    expect(CHILD_PADDING).toBeGreaterThan(LINE_X);
  });
});
