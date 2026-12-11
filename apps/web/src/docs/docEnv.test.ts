import { afterEach, describe, expect, it, vi } from "vitest";

import { currentDocEnv, DEFAULT_ENV, detectOs, envScript, setDocEnv } from "@/docs/docEnv";

afterEach(() => vi.unstubAllGlobals());

describe("detectOs", () => {
  it("User-Agent から Linux デスクトップと Windows / モバイルを判別する", () => {
    expect(detectOs("Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/130.0")).toBe("linux");
    expect(detectOs("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")).toBe(
      "windows",
    );
    expect(detectOs("Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36")).toBe("windows");
    expect(detectOs("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)")).toBe("windows");
  });
});

describe("envScript", () => {
  it("保存済みの値を反映し、不正な値は既定値へフォールバックする", () => {
    const dataset: DOMStringMap = {};
    const store: Record<string, string> = {
      "nyaw-os": "linux",
      "nyaw-wm": "wlroots",
      "nyaw-runtime": "openxr",
      "nyaw-device": "invalid",
    };
    const start = new Function("document", "localStorage", "navigator", envScript);

    start(
      { documentElement: { dataset } },
      { getItem: (key: string) => store[key] ?? null },
      { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" },
    );

    expect(dataset.os).toBe("linux");
    expect(dataset.wm).toBe("wlroots");
    expect(dataset.runtime).toBe("openxr");
    expect(dataset.device).toBe(DEFAULT_ENV.device);
  });

  it("OS が未保存なら User-Agent から初期化する", () => {
    const dataset: DOMStringMap = {};
    const start = new Function("document", "localStorage", "navigator", envScript);

    start(
      { documentElement: { dataset } },
      { getItem: () => null },
      { userAgent: "Mozilla/5.0 (X11; Linux x86_64)" },
    );

    expect(dataset.os).toBe("linux");
    expect(dataset.wm).toBe(DEFAULT_ENV.wm);
  });

  it("保存値を読めない環境でもエラーにせず、UA と既定値で環境属性を設定する", () => {
    const dataset: DOMStringMap = {};
    const start = new Function("document", "localStorage", "navigator", envScript);
    const getItem = () => {
      throw new DOMException("Storage is disabled", "SecurityError");
    };

    expect(() =>
      start(
        { documentElement: { dataset } },
        { getItem },
        { userAgent: "Mozilla/5.0 (X11; Linux x86_64)" },
      ),
    ).not.toThrow();

    expect(dataset.os).toBe("linux");
    expect(dataset.wm).toBe(DEFAULT_ENV.wm);
    expect(dataset.runtime).toBe(DEFAULT_ENV.runtime);
    expect(dataset.device).toBe(DEFAULT_ENV.device);
  });
});

describe("currentDocEnv / setDocEnv", () => {
  it("指定した軸の data 属性と localStorage を更新する", () => {
    const dataset: DOMStringMap = {};
    const setItem = vi.fn();
    vi.stubGlobal("document", { documentElement: { dataset } });
    vi.stubGlobal("localStorage", { setItem });
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" });

    setDocEnv("os", "linux");
    setDocEnv("wm", "gnome");
    setDocEnv("runtime", "openxr");
    setDocEnv("device", "index");

    expect(currentDocEnv()).toEqual({
      os: "linux",
      wm: "gnome",
      runtime: "openxr",
      device: "index",
    });
    expect(setItem).toHaveBeenCalledWith("nyaw-os", "linux");
    expect(setItem).toHaveBeenCalledWith("nyaw-wm", "gnome");
    expect(setItem).toHaveBeenCalledWith("nyaw-runtime", "openxr");
    expect(setItem).toHaveBeenCalledWith("nyaw-device", "index");
  });
});
