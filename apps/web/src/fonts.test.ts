import { describe, expect, it } from "vitest";

import { adobeFontsScripts } from "@/fonts";

describe("Adobe Fonts", () => {
  it("キットの ID があるときだけ、そのキットのスクリプトを読み込む", () => {
    const [script] = adobeFontsScripts("abc1234");
    expect(script.children).toContain("https://use.typekit.net/abc1234.js");
    expect(adobeFontsScripts(undefined)).toEqual([]);
    expect(adobeFontsScripts("")).toEqual([]);
  });
});
