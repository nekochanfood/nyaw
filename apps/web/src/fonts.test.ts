import { describe, expect, it } from "vitest";

import { adobeFontsScripts } from "@/fonts";

describe("Adobe Fonts", () => {
  it("キットの ID があるときだけ、そのキットのスクリプトを読み込む", () => {
    const [script] = adobeFontsScripts("abc1234");
    expect(script.children).toContain("https://use.typekit.net/abc1234.js");
    expect(adobeFontsScripts(undefined)).toEqual([]);
    expect(adobeFontsScripts("")).toEqual([]);
  });

  it("ページを移ってスクリプトがまた実行されても、キットは 1 回だけ読み込む", () => {
    const [script] = adobeFontsScripts("abc1234");
    // head に足したスクリプトだけを持つ document
    const head: { src: string }[] = [];
    const document = {
      documentElement: { classList: new Set<string>() },
      createElement: () => ({ src: "" }) as { src: string; onerror?: () => void },
      querySelector: (selector: string) => head.find((s) => selector === `script[src="${s.src}"]`),
      head: { appendChild: (s: { src: string; onerror?: () => void }) => head.push(s) },
    };
    const run = () => new Function("document", script.children)(document);
    run();
    run();
    expect(head.map((s) => s.src)).toEqual(["https://use.typekit.net/abc1234.js"]);
    // 読み込めなければ、フォントを適用できなかったマーカーを付与する
    (head[0] as { onerror?: () => void }).onerror?.();
    expect(document.documentElement.classList.has("wf-inactive")).toBe(true);
  });
});
