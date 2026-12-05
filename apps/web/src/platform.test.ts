import { describe, expect, it } from "vitest";

import { isSupportedOS } from "@/platform";

describe("isSupportedOS", () => {
  it("Windows と Linux のデスクトップは対応する", () => {
    expect(isSupportedOS("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0")).toBe(true);
    expect(
      isSupportedOS("Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0"),
    ).toBe(true);
  });
  it("モバイルと Mac は対応しない", () => {
    expect(isSupportedOS("Mozilla/5.0 (Linux; Android 14; Pixel 8) Chrome/130.0 Mobile")).toBe(
      false,
    );
    expect(
      isSupportedOS("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) Safari/604.1"),
    ).toBe(false);
    expect(isSupportedOS("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15")).toBe(
      false,
    );
    expect(isSupportedOS("Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) Chrome/130.0")).toBe(false);
  });
});
