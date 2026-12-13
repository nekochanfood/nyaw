import type { Node } from "fumadocs-core/page-tree";
import { describe, expect, it } from "vitest";

import { lineDelays, NO_FLOW, restingFlow } from "@/docs/linePlan";
import { lineDuration, MAX_LINE_DURATION } from "@/docs/tween";

const page = (url: string) => ({ type: "page", $id: url, name: url, url }) as Node;
const folder = (id: string, children: Node[]) =>
  ({ type: "folder", $id: id, name: id, children }) as Node;

// users: [/install, features: [/f1, /f2], /updates]、developers: [/build]
const tree = [
  folder("users", [
    page("/install"),
    folder("features", [page("/f1"), page("/f2")]),
    page("/updates"),
  ]),
  folder("developers", [page("/build")]),
];

describe("lineDelays", () => {
  it("入れ子の中から外へ移るときは、入れ子の線が戻ってから、親の線が戻る", () => {
    const { delays, total } = lineDelays(tree, "/f2", "/install");
    expect(delays.get("features")).toBe(0);
    expect(delays.get("users")).toBe(lineDuration(-2));
    expect(total).toBe(lineDuration(-2) + lineDuration(-1));
  });

  it("外から入れ子の中へ移るときは、親の線が伸びてから、入れ子の線が伸びる", () => {
    const { delays } = lineDelays(tree, "/install", "/f2");
    expect(delays.get("users")).toBe(0);
    expect(delays.get("features")).toBe(lineDuration(1));
  });

  it("別のカテゴリへ移るときは、戻る線が先、伸びる線が後になる", () => {
    const { delays } = lineDelays(tree, "/f1", "/build");
    expect(delays.get("features")).toBe(0);
    expect(delays.get("users")).toBe(lineDuration(-1));
    expect(delays.get("developers")).toBe(lineDuration(-1) + lineDuration(-2));
  });

  it("同じページなら、動くカテゴリはない", () => {
    expect(lineDelays(tree, "/f1", "/f1").delays.size).toBe(0);
  });

  it("前の移動で縮み続けている線があるときは、それが終わってから次の移動を始める", () => {
    const first = lineDelays(tree, "/f1", "/install", new Map(), 1000);
    const second = lineDelays(tree, "/install", "/build", first.ends, 1100);
    const remaining = first.ends.get("features")! - 1100;
    expect(second.delays.get("users")).toBe(remaining);
    expect(second.delays.get("developers")).toBe(remaining + MAX_LINE_DURATION);
  });

  it("縮み途中のカテゴリを再ターゲットするときは、最大時間を確保して親が先に動かないようにする", () => {
    const first = lineDelays(tree, "/f2", "/f1", new Map(), 1000);
    const second = lineDelays(tree, "/f1", "/updates", first.ends, 1100);
    expect(second.delays.get("users")).toBe(MAX_LINE_DURATION);
  });
});

describe("restingFlow", () => {
  const [users] = tree as [Node];
  const features = (users as Extract<Node, { type: "folder" }>).children[1]!;

  it("開いているページを含まないカテゴリやページは、線を中へ続けない", () => {
    expect(restingFlow(features, "/install")).toEqual(NO_FLOW);
    expect(restingFlow(page("/f1"), "/f1")).toEqual(NO_FLOW);
  });

  it("開いているページを含むカテゴリは線を中へ続け、その後に項目があれば次の点を中に持つ", () => {
    expect(restingFlow(features, "/f1")).toEqual({ continues: true, hasNext: true });
    expect(restingFlow(features, "/f2")).toEqual({ continues: true, hasNext: false });
  });

  it("線の先が入れ子のカテゴリなら、その中に次の点があるかを見る", () => {
    expect(restingFlow(users, "/f1")).toEqual({ continues: true, hasNext: true });
  });
});
