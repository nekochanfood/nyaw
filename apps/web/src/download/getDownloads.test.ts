import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { getDownloads } from "@/download/getDownloads";

vi.mock("@tanstack/react-start", () => ({
  createServerFn: () => ({ handler: (fn: unknown) => fn }),
}));
vi.mock("@tanstack/react-start/server", () => ({ getRequestHeader: () => undefined }));

const page2 = "https://api.github.com/repositories/123/releases?per_page=100&page=2";
const page3 = "https://api.github.com/repositories/123/releases?per_page=100&page=3";
const next = (url: string) => ({ Link: `<${url}>; rel="next", <${page3}>; rel="last"` });
const release = (tag: string, build: number, prerelease = false) => ({
  tag_name: tag,
  prerelease,
  published_at: "2026-11-30T05:29:41Z",
  html_url: `https://github.com/nekochanfood/nyaw/releases/tag/${tag}`,
  body: `<!-- nyaw-build: ${build} -->`,
  assets: [],
});

describe("getDownloads", () => {
  const fetch = vi.fn<typeof globalThis.fetch>();
  const match = vi.fn<Cache["match"]>();
  const put = vi.fn<Cache["put"]>();

  beforeEach(() => {
    fetch.mockReset();
    match.mockReset();
    put.mockReset();
    vi.stubGlobal("fetch", fetch);
    vi.stubGlobal("caches", { open: async () => ({ match, put }) });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("すべてのページを取得してビルド番号で選び、結果を 10 分保つ", async () => {
    fetch
      .mockResolvedValueOnce(
        Response.json([release("beta-new", 200, true)], { headers: next(page2) }),
      )
      .mockResolvedValueOnce(Response.json([release("stable-old", 100)], { headers: next(page3) }))
      .mockResolvedValueOnce(Response.json([release("stable-new", 300)]));

    expect((await getDownloads()).releases).toMatchObject({
      stable: { tag: "stable-new" },
      nightly: { tag: "stable-new" },
    });
    expect(fetch.mock.calls.slice(1).map(([url]) => url)).toEqual([page2, page3]);
    expect(put.mock.calls[0][1].headers.get("cache-control")).toBe("max-age=600");
  });

  it.each(["headers", "body"] as const)(
    "応答の %s が止まったら中断し、失敗をキャッシュする",
    async (phase) => {
      vi.useFakeTimers();
      const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
      fetch.mockImplementationOnce(async (_, init) => {
        const signal = init!.signal!;
        const stalled = () =>
          new Promise<never>((_, reject) => {
            signal.addEventListener("abort", () => reject(signal.reason), { once: true });
          });
        if (phase === "headers") return stalled();
        const response = new Response();
        vi.spyOn(response, "json").mockImplementation(stalled);
        return response;
      });

      const result = getDownloads();
      await vi.advanceTimersByTimeAsync(5_000);
      expect((await result).releases).toBeNull();
      expect(warn).toHaveBeenCalledWith(expect.stringContaining("request timed out"));
      const cached = put.mock.calls[0][1];
      expect(cached.headers.get("cache-control")).toBe("max-age=60");
      match.mockResolvedValueOnce(cached);
      expect((await getDownloads()).releases).toBeNull();
      expect(fetch).toHaveBeenCalledTimes(1);
    },
  );

  it.each([
    ["JSON が壊れている", () => new Response("{"), 60],
    ["リリースの選択に失敗する", () => Response.json([null]), 60],
    [
      "後続ページが制限される",
      () => new Response(null, { status: 429, headers: { "Retry-After": "120" } }),
      120,
    ],
  ] as const)("%s場合は失敗をキャッシュする", async (_, response, seconds) => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    fetch
      .mockResolvedValueOnce(Response.json([release("stable", 100)], { headers: next(page2) }))
      .mockResolvedValueOnce(response());

    expect((await getDownloads()).releases).toBeNull();
    expect(warn).toHaveBeenCalledWith(expect.stringContaining(`retry in ${seconds}s`));
    const cached = put.mock.calls[0][1];
    expect(cached.headers.get("cache-control")).toBe(`max-age=${seconds}`);
    match.mockResolvedValueOnce(cached);
    expect((await getDownloads()).releases).toBeNull();
    expect(fetch).toHaveBeenCalledTimes(2);
  });
});
