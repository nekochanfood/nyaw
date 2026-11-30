import { describe, expect, it } from "vitest";

import dark from "@assets/animations/logo-full/logo-full-dark.json";
import light from "@assets/animations/logo-full/logo-full-light.json";

interface Layer {
  nm: string;
  masksProperties?: unknown[];
}

describe.each([
  ["light", light],
  ["dark", dark],
])("イントロのロゴ（%s）", (_, data) => {
  // lottie-web は層のマスクをまとめて 1 つの clipPath にする。パスが 2 本以上あると、WebKit は線の外側を切り落とす
  it("層のマスクは 1 つまでにする", () => {
    const layers: Layer[] = [data, ...data.assets].flatMap((c) => c.layers as Layer[]);
    const split = layers.filter((l) => (l.masksProperties?.length ?? 0) > 1);
    expect(split.map((l) => l.nm)).toEqual([]);
  });
});
