import { expect, test } from "vitest";
import { moonPhase } from "@/download/moon";

// https://aa.usno.navy.mil/calculated/moon/phases?date=2026-12-01&format=p&nump=8
test("新月、上弦、満月、下弦で光る面積と向きが合う", () => {
  const phase = (time: string) => moonPhase(Date.parse(`2026-12-${time}Z`));
  expect(phase("09T00:52").illuminated).toBeLessThan(0.001);
  expect(phase("24T01:28").illuminated).toBeGreaterThan(0.999);
  for (const [time, waxing] of [
    ["17T05:42", true],
    ["30T18:59", false],
  ] as const) {
    expect(phase(time).waxing).toBe(waxing);
    expect(Math.abs(phase(time).illuminated - 0.5)).toBeLessThan(0.01);
  }
});
