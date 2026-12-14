import { describe, expect, it } from "vitest";

import {
  backoffSeconds,
  detectOs,
  linuxPackages,
  pickReleases,
  type GitHubRelease,
  windowsInstaller,
} from "@/download/releases";

const release = (tag: string, build: number | null, extra: Partial<GitHubRelease> = {}) =>
  ({
    tag_name: tag,
    html_url: `https://github.com/nekochanfood/nyaw/releases/tag/${tag}`,
    published_at: "2026-11-30T05:29:41Z",
    draft: false,
    prerelease: tag.includes("-"),
    body: build === null ? "notes" : `notes\n\n<!-- nyaw-build: ${build} -->`,
    assets: [],
    ...extra,
  }) satisfies GitHubRelease;

describe("pickReleases", () => {
  it("安定版はプレリリースを除き、ナイトリーは含めて、ビルド番号が最大のものを選ぶ", () => {
    // API の並び（作成順）とビルド番号の順が食い違っても、ビルド番号で決める
    const picked = pickReleases([
      release("v2026.0.4", 900),
      release("v2026.0.5-beta.2", 1000),
      release("v2026.0.5-beta.3", 1010),
      release("v2026.0.3", 800),
    ]);
    expect(picked.stable?.tag).toBe("v2026.0.4");
    expect(picked.nightly?.tag).toBe("v2026.0.5-beta.3");
  });

  it("リリース本文の最後のビルド番号を使う", () => {
    const picked = pickReleases([
      release("v2026.0.4", 8),
      release("v2026.0.5", 9, { body: "例: <!-- nyaw-build: 1 -->\n<!-- nyaw-build: 9 -->" }),
    ]);
    expect(picked.stable?.tag).toBe("v2026.0.5");
    expect(picked.nightly?.tag).toBe("v2026.0.5");
  });

  it("ナイトリーは、安定版が新しければ安定版になる", () => {
    const picked = pickReleases([release("v2026.0.5", 1100), release("v2026.0.5-beta.3", 1010)]);
    expect(picked.nightly?.tag).toBe("v2026.0.5");
  });

  it("プレリリースしかなければ、ナイトリーだけを選ぶ", () => {
    const picked = pickReleases([release("v2026.0.5-beta.3", 1010)]);
    expect(picked.stable).toBeNull();
    expect(picked.nightly?.tag).toBe("v2026.0.5-beta.3");
  });

  it("下書きと未公開を除き、ビルド番号がなければ API の並びで先のものを選ぶ", () => {
    const picked = pickReleases([
      release("v2026.0.6", 1200, { draft: true }),
      release("v2026.0.5", null),
      release("v2026.0.4", null),
    ]);
    expect(picked.stable?.tag).toBe("v2026.0.5");
    expect(pickReleases([]).stable).toBeNull();
  });
});

describe("windowsInstaller と linuxPackages", () => {
  it("名前の末尾で見分け、Linux はメニューの順に並べて、ないものは除く", () => {
    const names = [
      "nyaw-2026.0.4-setup.exe",
      "nyaw-2026.0.4-x86_64.tar.gz",
      "nyaw-2026.0.4-amd64.deb",
      "nyaw-2026.0.4-x86_64.AppImage",
      "nyaw-2026.0.4-x86_64.AppImage.zsync",
    ];
    const r = pickReleases([
      release("v2026.0.4", 900, {
        assets: names.map((name) => ({ name, browser_download_url: name })),
      }),
    ]).stable!;
    expect(windowsInstaller(r)?.name).toBe(names[0]);
    expect(linuxPackages(r).map((p) => p.name)).toEqual(["AppImage", ".deb", ".tar.gz"]);
  });
});

describe("detectOs", () => {
  it("Linux だけを Linux とし、Android やほかの OS は Windows にする", () => {
    expect(detectOs("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0")).toBe(
      "linux",
    );
    expect(detectOs("Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36")).toBe("windows");
    expect(detectOs("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")).toBe(
      "windows",
    );
    expect(detectOs("")).toBe("windows");
  });
});

describe("backoffSeconds", () => {
  const now = 1_000_000_000;
  const wait = (status: number, headers: Record<string, string> = {}) =>
    backoffSeconds({ status, headers: new Headers(headers) }, now);

  it("応答が指定する時刻まで待つ", () => {
    expect(wait(429, { "retry-after": "120" })).toBe(120);
    const reset = String(now / 1000 + 900);
    expect(wait(403, { "x-ratelimit-remaining": "0", "x-ratelimit-reset": reset })).toBe(900);
  });

  it("指定がなければ 1 分、認証の失敗は 10 分待つ", () => {
    expect(backoffSeconds(null, now)).toBe(60);
    expect(wait(500, { "x-ratelimit-remaining": "10" })).toBe(60);
    expect(wait(401)).toBe(600);
  });

  it("1 分以上、1 時間以下に収める", () => {
    expect(wait(429, { "retry-after": "1" })).toBe(60);
    expect(wait(429, { "retry-after": "86400" })).toBe(3600);
  });
});
