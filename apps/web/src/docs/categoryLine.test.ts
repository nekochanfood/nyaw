import { describe, expect, it } from "vitest";

import { CHILD_PADDING, LINE_X, OUTER_PADDING } from "@/docs/categoryLine";

describe("寸法", () => {
  it("点と線はいちばん外のカテゴリのアイコンの中心の真下に置き、中の項目はその右から始める", () => {
    expect(LINE_X).toBeGreaterThan(OUTER_PADDING);
    expect(CHILD_PADDING).toBeGreaterThan(LINE_X);
  });
});
