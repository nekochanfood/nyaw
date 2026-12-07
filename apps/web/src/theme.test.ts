import { afterEach, describe, expect, it, vi } from "vitest";

import { currentTheme, setTheme, type Theme, themeScript } from "@/theme";

afterEach(() => vi.unstubAllGlobals());

describe("themeScript", () => {
  it.each(["light", "dark", "invalid", null])(
    "保存値 %s が有効なときだけ描画前に反映する",
    (value) => {
      const dataset: DOMStringMap = {};
      const getItem = vi.fn(() => value);
      const start = new Function("document", "localStorage", themeScript);

      start({ documentElement: { dataset } }, { getItem });

      expect(getItem).toHaveBeenCalledWith("nyaw-theme");
      if (value === "light" || value === "dark") {
        expect(dataset.theme).toBe(value);
      } else {
        expect(dataset).not.toHaveProperty("theme");
      }
    },
  );

  it("保存値を読めない環境では初期化を続ける", () => {
    const dataset: DOMStringMap = {};
    const start = new Function("document", "localStorage", themeScript);
    const getItem = () => {
      throw new DOMException("Storage is disabled", "SecurityError");
    };

    expect(() => start({ documentElement: { dataset } }, { getItem })).not.toThrow();
    expect(dataset).not.toHaveProperty("theme");
  });
});

describe("currentTheme", () => {
  it.each<{ selection?: string; systemDark: boolean; expected: Theme }>([
    { selection: "light", systemDark: true, expected: "light" },
    { selection: "dark", systemDark: false, expected: "dark" },
    { systemDark: true, expected: "dark" },
    { selection: "invalid", systemDark: false, expected: "light" },
  ])("選択が有効なら優先し、なければ OS に従う（$expected）", (scenario) => {
    vi.stubGlobal("document", { documentElement: { dataset: { theme: scenario.selection } } });
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === "(prefers-color-scheme: dark)" && scenario.systemDark,
    }));

    expect(currentTheme()).toBe(scenario.expected);
  });
});

describe("setTheme", () => {
  it.each([
    { supported: true, reduce: true },
    { supported: false, reduce: false },
  ])("画面の遷移なしで切り替える（対応: $supported、動きを減らす: $reduce）", (scenario) => {
    const dataset: DOMStringMap = { theme: "dark" };
    const startViewTransition = vi.fn();
    const setItem = vi.fn(() => {
      throw new DOMException("Storage is disabled", "SecurityError");
    });
    vi.stubGlobal("document", {
      documentElement: { dataset },
      startViewTransition: scenario.supported ? startViewTransition : undefined,
    });
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)" && scenario.reduce,
    }));
    vi.stubGlobal("localStorage", { setItem });

    setTheme("light");

    expect(dataset.theme).toBe("light");
    expect(dataset).not.toHaveProperty("themeSwitching");
    expect(startViewTransition).not.toHaveBeenCalled();
    expect(setItem).toHaveBeenCalledWith("nyaw-theme", "light");
  });
});
