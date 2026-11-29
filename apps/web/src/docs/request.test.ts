import { describe, expect, it } from "vitest";

import { type DocsRequest, parseDocsRequest } from "@/docs/request";

describe("parseDocsRequest", () => {
  it("対応する言語と slugs を受け付け、ほかの値は落とす", () => {
    const input = { locale: "ja", slugs: ["installation"], extra: 1 } as DocsRequest;
    expect(parseDocsRequest(input)).toEqual({ locale: "ja", slugs: ["installation"] });
  });

  it("型の合わない入力は拒否する", () => {
    for (const input of [
      undefined,
      null,
      {},
      { locale: "fr", slugs: [] },
      { locale: ["en"], slugs: [] },
      { locale: "en", slugs: "installation" },
      { locale: "en", slugs: [1] },
    ]) {
      expect(
        () => parseDocsRequest(input as unknown as DocsRequest),
        JSON.stringify(input),
      ).toThrow("invalid docs request");
    }
  });
});
