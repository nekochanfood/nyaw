import { expect, test } from "vitest";

import { toMs } from "@/motion/duration";

test("CSS の時間は、単位が秒でもミリ秒でも ms にする", () => {
  expect(toMs("200ms")).toBe(200);
  // 本番のビルドが書き出す形
  expect(toMs(".2s")).toBe(200);
  expect(toMs(" .15s ")).toBe(150);
  expect(toMs("")).toBe(0);
});
