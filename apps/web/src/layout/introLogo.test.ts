import { describe, expect, it } from "vitest";

import dark from "@assets/animations/logo-full/logo-full-dark.json";
import light from "@assets/animations/logo-full/logo-full-light.json";
import { SWEEP_FRAME } from "@/layout/IntroLogo";
import { SWEEP } from "@/layout/brandWipe";

interface Layer {
  nm: string;
  masksProperties?: unknown[];
}

describe.each([
  ["light", light],
  ["dark", dark],
])("イントロのロゴ（%s）", (_, data) => {
  // 背景の丸のイントロは、斜めの帯が動き出すフレームで始める
  it("帯が動き出すフレームは SWEEP_FRAME と同じ", () => {
    const json = JSON.stringify(data);
    const band = json.slice(json.indexOf('"帯 太"'));
    expect(Number(band.match(/"p":\{"a":1,"k":\[\{"t":(\d+)/)?.[1])).toBe(SWEEP_FRAME);
  });

  // 地の色の塗り替えは、帯の時間に合わせる（layout/brandWipe.ts）
  it("帯が動き終えるフレームは SWEEP.to と同じ", () => {
    const json = JSON.stringify(data);
    const band = json.slice(json.indexOf('"帯 太"'));
    expect(Number(band.match(/"p":\{"a":1,"k":\[.*?\{"t":(\d+),"s":\[[^\]]*\]\}/)?.[1])).toBe(
      SWEEP.to,
    );
  });

  // lottie-web は層のマスクをまとめて 1 つの clipPath にする。パスが 2 本以上あると、WebKit は線の外側を切り落とす
  it("層のマスクは 1 つまでにする", () => {
    const layers: Layer[] = [data, ...data.assets].flatMap((c) => c.layers as Layer[]);
    const split = layers.filter((l) => (l.masksProperties?.length ?? 0) > 1);
    expect(split.map((l) => l.nm)).toEqual([]);
  });
});
