import { describe, expect, it } from "vitest";

import { isDocsPath, toSlugs } from "@/docs/path";

describe("isDocsPath", () => {
  it("言語の下の docs とその下のパスを認める", () => {
    for (const path of ["/en/docs", "/ja/docs/", "/ja/docs/installation"]) {
      expect(isDocsPath(path), path).toBe(true);
    }
  });

  it("ほかのパスは認めない", () => {
    for (const path of ["/", "/en", "/docs", "/fr/docs", "/en/docsify", "/en/features/docs"]) {
      expect(isDocsPath(path), path).toBe(false);
    }
  });
});

describe("toSlugs", () => {
  it("splat を区切り、空の区切りは除く", () => {
    expect(toSlugs(undefined)).toEqual([]);
    expect(toSlugs("")).toEqual([]);
    expect(toSlugs("guides//setup/")).toEqual(["guides", "setup"]);
  });
});
