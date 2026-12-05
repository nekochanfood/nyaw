import { expect, test, vi } from "vitest";

import { duration, toMs } from "@/motion/duration";

test("CSS の時間は、単位が秒でもミリ秒でも ms にする", () => {
  expect(toMs("200ms")).toBe(200);
  // 本番のビルドが書き出す形
  expect(toMs(".2s")).toBe(200);
  expect(toMs(" .15s ")).toBe(150);
  expect(toMs("")).toBe(0);
});

test("トークンの時間は、読めてからは読み直さない。読めないうちは読み直す", () => {
  let value = "";
  const read = vi.fn(() => ({ getPropertyValue: () => value }));
  vi.stubGlobal("document", { documentElement: {} });
  vi.stubGlobal("getComputedStyle", read);
  try {
    expect(duration("quick")).toBe(0);
    value = ".15s";
    expect(duration("quick")).toBe(150);
    value = "999ms";
    expect(duration("quick")).toBe(150);
    expect(read).toHaveBeenCalledTimes(2);
  } finally {
    vi.unstubAllGlobals();
  }
});
