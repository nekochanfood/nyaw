import { describe, expect, it } from "vitest";

import { NOTCH_FILLET, NOTCH_GAP, notchCurve, notchPath } from "@/layout/CornerNotch";

/** path の数値だけを取り出す */
const numbers = (d: string) => (d.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);

describe("角の凹み", () => {
  const button = 48;
  const r = button / 2 + NOTCH_GAP;

  it("ボタンを囲む形は、閉じた path になる", () => {
    const d = notchPath(r, r, NOTCH_FILLET);
    expect(d.startsWith("M")).toBe(true);
    expect(d.endsWith("Z")).toBe(true);
  });

  it("形は対角線について対称（左辺側と上辺側の点が入れ替わる）", () => {
    const [, , , yLeft] = numbers(notchPath(r, r, NOTCH_FILLET));
    const d = notchPath(r, r, NOTCH_FILLET);
    // 左辺の最下点 (0, y) と、上辺の最右点 (y, 0) は同じ y
    expect(d).toContain(`L0 ${yLeft.toFixed(2)}`);
    expect(d).toContain(`${yLeft.toFixed(2)} 0 L`);
  });

  it("窓に届かない円（半径 0 以下）は何も描かない", () => {
    expect(notchPath(r, 0, NOTCH_FILLET)).toBe("");
    expect(notchCurve(r, 0, NOTCH_FILLET)).toBe("");
  });

  it("円が角から遠く外へ離れて窓に届かないときは、何も描かない", () => {
    expect(notchPath(-100, 20, NOTCH_FILLET)).toBe("");
    expect(notchPath(-100, 20, 0)).toBe("");
  });

  it("fillet を 0 から増やしても、角から離れた円（center が小さい）では空にならない", () => {
    for (const fillet of [0, 3, 6, 12]) expect(notchPath(10, 24, fillet)).not.toBe("");
  });

  it("ホバーで伸ばした形は、伸ばす前より右へ広がる", () => {
    const wide = Math.max(...numbers(notchPath(r, r, NOTCH_FILLET, 40)));
    const base = Math.max(...numbers(notchPath(r, r, NOTCH_FILLET)));
    expect(wide).toBeGreaterThan(base + 39);
  });

  it("曲線だけの path は、左辺から上辺までの 1 本の曲線で、外側へのはみ出しの線を含まない", () => {
    const d = notchCurve(r, r, NOTCH_FILLET);
    expect(d.startsWith("M0 ")).toBe(true);
    expect(d).not.toContain("-40");
    expect(d).not.toContain("Z");
  });

  describe("上から降りてくる隣のボタン", () => {
    const step = button + NOTCH_GAP;
    const at = (y: number) => notchPath(r, r, NOTCH_FILLET, 0, { step, y });

    it("上辺の外では、隣のないときと同じ形になる", () => {
      expect(at(-r)).toBe(notchPath(r, r, NOTCH_FILLET));
    });

    it("降りきると、横に伸ばした凹みと同じ点を通る", () => {
      const long = notchPath(r, r, NOTCH_FILLET, step);
      const down = at(r);
      for (const point of [
        `${r + step}.00 ${2 * r}.00`,
        long.match(/A\S+ \S+ 0 0 1 \S+ 0 L.*/)![0],
      ])
        expect(down).toContain(point);
    });

    it("途中の形は途切れず、少し動かしても大きく跳ばない", () => {
      let previous: number[] | null = null;
      for (let y = -r + 0.5; y < r; y += 0.25) {
        const d = at(y);
        expect(d).not.toContain("NaN");
        // 隣の凹みにつながった後の、曲線の端の点（つなぐ円弧の半径は、平らに近づくほど際限なく大きくなるので除く）
        const ends = [...d.matchAll(/ 0 0 [01] (\S+) (\S+)/g)].flatMap((m) => [+m[1]!, +m[2]!]);
        if (previous?.length === ends.length)
          ends.forEach((v, i) => expect(Math.abs(v - previous![i]!)).toBeLessThan(4));
        previous = ends;
      }
    });
  });
});
