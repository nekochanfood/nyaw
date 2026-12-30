import { describe, expect, it } from "vitest";

import { localeRedirect } from "@/server/localeRedirect";

const get = (path: string, headers: Record<string, string> = {}) =>
  localeRedirect(new Request(`https://nyaw.example${path}`, { headers }));

describe("localeRedirect", () => {
  it("ルートを訪問者の言語へ転送する", () => {
    const res = get("/?ref=x", { "accept-language": "ja-JP,ja;q=0.9" });
    expect(res?.status).toBe(308);
    expect(res?.headers.get("location")).toBe("/ja?ref=x");
    expect(res?.headers.get("vary")).toContain("accept-language");
  });

  it.each([
    ["en;q=0.2, ja-JP;q=0.9", "/ja"],
    ["ja;q=0, en;q=0.5", "/en"],
    ["ja;q=0.8, en;q=0.8", "/ja"],
    ["en;q=invalid, ja", "/ja"],
    ["en;q=0, *;q=0.5", "/ja"],
    ["en;q=0.2, *;q=0.8", "/ja"],
    ["ja;q=0.9, *;q=0.5", "/ja"],
    ["ja;q=0, *;q=0.5", "/en"],
    ["en;q=0, ja;q=0, *;q=0.5", "/zh-Hans"],
    ["en;q=0, ja;q=0, zh-Hans;q=0, zh-Hant;q=0, *;q=0.5", "/en"],
  ])("Accept-Language の優先度に従って %s を転送する", (language, location) => {
    expect(get("/", { "accept-language": language })?.headers.get("location")).toBe(location);
  });

  it("国コードの jp は、日本語のパスへ訪問者の言語によらず転送する", () => {
    for (const [from, to] of [
      ["/jp", "/ja"],
      ["/jp/docs", "/ja/docs"],
      ["/jp/docs/installation?ref=x", "/ja/docs/installation?ref=x"],
    ] as const) {
      const res = get(from, { cookie: "locale=en" });
      expect(res?.status, from).toBe(308);
      expect(res?.headers.get("location"), from).toBe(to);
    }
  });

  it("言語のないドキュメントのパスは、訪問者の言語へ転送する", () => {
    const res = get("/docs/installation", { "accept-language": "ja" });
    expect(res?.headers.get("location")).toBe("/ja/docs/installation");
  });

  it("言語のないページも転送する", () => {
    expect(get("/download", { cookie: "locale=ja" })?.headers.get("location")).toBe("/ja/download");
  });

  it("名前を変えたページの古いパスは、新しいパスへ転送する", () => {
    for (const [from, to] of [
      ["/ja/support/?ref=x", "/ja/donate?ref=x"],
      ["/support", "/en/donate"],
      ["/en/features", "/en/about"],
      ["/ja/features?ref=x", "/ja/about?ref=x"],
      ["/en/docs/plugins", "/en/docs/plugins/overview"],
      ["/ja/docs/plugins/", "/ja/docs/plugins/overview"],
      ["/ja/docs/features/dashboard", "/ja/docs/features/styles"],
      ["/en/docs/features/dashboard/", "/en/docs/features/styles"],
    ] as const) {
      expect(get(from)?.headers.get("location"), from).toBe(to);
    }
    expect(get("/docs/plugins", { "accept-language": "ja" })?.headers.get("location")).toBe(
      "/ja/docs/plugins/overview",
    );
  });

  it("言語のあるページ・ファイル・内部のパスは転送しない", () => {
    for (const path of [
      "/en",
      "/ja/download",
      "/scene/light-en/x.png",
      "/_serverFn/abc",
      "/@vite/client",
    ]) {
      expect(get(path), path).toBeUndefined();
    }
  });
});
