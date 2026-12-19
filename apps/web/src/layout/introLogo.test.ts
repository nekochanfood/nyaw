import { describe, expect, it, vi } from "vitest";

import light from "@assets/animations/logo-full/logo-full-light.json";
import mono from "@assets/animations/logo-full/logo-full-mono.json";
import { enterBubbles } from "@/bubbles/intro";
import {
  BUBBLES_FROM,
  RIGHT_EAR_FRAME,
  SWEEP,
  sweepBrand,
  WIPE_FROM,
  WIPE_TO,
} from "@/layout/brandWipe";

interface Layer {
  nm: string;
  masksProperties?: unknown[];
}

describe("イントロのロゴ", () => {
  const data = light;
  it("ワイプの外側は同じ動きで文字・耳・しっぽの塗りだけを描く", () => {
    expect(mono.layers).toEqual(light.layers);
    expect(mono.markers).toEqual(light.markers);
    const scene = mono.assets.find((asset) => asset.id === "scene");
    expect(scene?.layers.map((layer) => layer.nm)).toEqual([
      "文字 塗り",
      "耳としっぽ 塗り",
      "しっぽ 塗り",
    ]);
  });

  it("帯が動き出すフレームは SWEEP.from と同じ", () => {
    const json = JSON.stringify(data);
    const band = json.slice(json.indexOf('"帯 太"'));
    expect(data.fr).toBe(SWEEP.fps);
    expect(Number(band.match(/"p":\{"a":1,"k":\[\{"t":(\d+)/)?.[1])).toBe(SWEEP.from);
  });

  it("右耳の動きでワイプと先頭の丸の移動が半分進む", async () => {
    const dataset = {};
    const style = { setProperty: vi.fn(), removeProperty: vi.fn() };
    vi.stubGlobal("document", {
      documentElement: { dataset },
      querySelectorAll: (selector: string) => (selector === ".bubble" ? [] : [{ style }]),
    });
    try {
      sweepBrand(BUBBLES_FROM);
      await enterBubbles();
      sweepBrand(WIPE_FROM - 1);
      expect(dataset).not.toHaveProperty("brandIn");
      expect(style.setProperty).not.toHaveBeenCalled();
      sweepBrand(WIPE_FROM);
      expect(BUBBLES_FROM).toBeLessThan(WIPE_FROM);
      expect(BUBBLES_FROM + 0.8 * SWEEP.fps).toBe(RIGHT_EAR_FRAME);
      expect(dataset).toHaveProperty("bubblesIn");
      expect(dataset).not.toHaveProperty("brandIn");
      expect(Number(style.setProperty.mock.calls[0][1])).toBeCloseTo(0);
      sweepBrand(RIGHT_EAR_FRAME);
      expect(Number(style.setProperty.mock.calls[1][1])).toBeCloseTo(0.5);
      sweepBrand(WIPE_TO - 1);
      expect(dataset).not.toHaveProperty("brandIn");
      expect(WIPE_TO - WIPE_FROM).toBe(SWEEP.fps);
      sweepBrand(WIPE_TO);
      expect(dataset).toHaveProperty("brandIn");
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("右耳の最初のピクつきが基準フレームと一致する", () => {
    const ear = JSON.stringify(data.assets.find((a) => a.id === "back")).split('"nm":"earR"')[1];
    expect(ear).toContain('"t":' + RIGHT_EAR_FRAME + ',"s":[0]');
    expect(ear).toContain('"t":' + (RIGHT_EAR_FRAME + 4) + ',"s":[16]');
  });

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
