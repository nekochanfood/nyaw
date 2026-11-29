import { describe, expect, it } from "vitest";

import { DOC_ICON_NAMES } from "@/docs/iconNames";
import { docIcon } from "@/docs/icons";

describe("docIcon", () => {
  it("一覧の名前すべてにアイコンがある", () => {
    for (const name of DOC_ICON_NAMES) expect(docIcon(name), name).toBeDefined();
  });

  it("名前がないか、知らない名前ならアイコンを置かない", () => {
    for (const name of [undefined, "", "Missing", "toString"]) {
      expect(docIcon(name), String(name)).toBeUndefined();
    }
  });
});
