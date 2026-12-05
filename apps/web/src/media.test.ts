import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

describe("public の画像と動画", () => {
  it("画像は WebP、動画は WebM にする（SVG は除く）", () => {
    const files = readdirSync(fileURLToPath(new URL("../public", import.meta.url)), {
      recursive: true,
      encoding: "utf8",
    });
    const other = /\.(png|apng|jpe?g|gif|avif|bmp|tiff?|ico|mp4|m4v|mov|ogv|mkv|avi)$/i;
    expect(files.filter((file) => other.test(file))).toEqual([]);
  });
});
