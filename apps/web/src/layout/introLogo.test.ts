import { describe, expect, it } from "vitest";

import light from "@assets/animations/logo-full/logo-full-light.json";
import { RIGHT_EAR_FRAME } from "@/layout/IntroLogo";

interface Layer {
  nm: string;
  masksProperties?: unknown[];
}

describe("イントロのロゴ", () => {
  const data = light;
  it("右耳の最初のピクつきが基準フレームと一致する", () => {
    const ear = JSON.stringify(data.assets.find((a) => a.id === "back")).split('"nm":"earR"')[1];
    expect(ear).toContain('"t":' + RIGHT_EAR_FRAME + ',"s":[0]');
    expect(ear).toContain('"t":' + (RIGHT_EAR_FRAME + 4) + ',"s":[16]');
  });

  // `lottie-web` はレイヤーのマスクをまとめて1つの clipPath にする。パスが2本以上あると、WebKit は線の外側を切り落とす
  it("層のマスクは 1 つまでにする", () => {
    const layers: Layer[] = [data, ...data.assets].flatMap((c) => c.layers as Layer[]);
    const split = layers.filter((l) => (l.masksProperties?.length ?? 0) > 1);
    expect(split.map((l) => l.nm)).toEqual([]);
  });
});
