import { describe, expect, it } from "vitest";

import { adobeFontsLinks } from "@/fonts";

describe("Adobe Fonts", () => {
  it("キットの ID があるときだけ CSS を読み込む", () => {
    expect(adobeFontsLinks("abc1234")).toEqual([
      { rel: "stylesheet", href: "https://use.typekit.net/abc1234.css" },
    ]);
    expect(adobeFontsLinks(undefined)).toEqual([]);
    expect(adobeFontsLinks("")).toEqual([]);
  });
});
