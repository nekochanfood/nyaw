import type { Node } from "fumadocs-core/page-tree";
import { describe, expect, it } from "vitest";

import { flatIds, lineDelays, pathTo, remapPosition, tipIndex } from "@/docs/linePlan";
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
const users = (tree[0] as Extract<Node, { type: "folder" }>).children;
const open = () => true;
const closed = () => false;

describe("pathTo", () => {
  it("ページへ向かう項目を、浅いものから順に返す", () => {
    expect(pathTo(tree, "/f2")).toEqual(["users", "features", "/f2"]);
    expect(pathTo(tree, "/nowhere")).toEqual([]);
  });
});

describe("flatIds", () => {
  it("開いている入れ子のカテゴリの項目は、そのカテゴリの直後に並べる", () => {
    expect(flatIds(users, open)).toEqual(["/install", "features", "/f1", "/f2", "/updates"]);
  });

  it("閉じている入れ子のカテゴリの項目は並べない", () => {
    expect(flatIds(users, closed)).toEqual(["/install", "features", "/updates"]);
  });
});

describe("tipIndex", () => {
  it("線の先は、開いているページの点", () => {
    expect(tipIndex(users, flatIds(users, open), "/f2")).toBe(3);
    expect(tipIndex(users, flatIds(users, open), "/updates")).toBe(4);
  });

  it("閉じた入れ子のカテゴリの中のページなら、そのカテゴリの点", () => {
    expect(tipIndex(users, flatIds(users, closed), "/f2")).toBe(1);
  });

  it("カテゴリの外のページなら、線の始まり", () => {
    expect(tipIndex(users, flatIds(users, open), "/build")).toBe(-1);
  });
});

describe("remapPosition", () => {
  const opened = flatIds(users, open);
  const shut = flatIds(users, closed);

  it("入れ子のカテゴリを閉じると、後ろの点を指す位置は同じ点を指したままにする", () => {
    expect(remapPosition(opened, shut, 4)).toBe(2);
  });

  it("閉じたカテゴリの中を指していた位置は、そのカテゴリの点にする", () => {
    expect(remapPosition(opened, shut, 3)).toBe(1);
  });

  it("動きの途中の位置は、間の割合を保つ", () => {
    expect(remapPosition(shut, opened, 1.5)).toBe(1 + (4 - 1) * 0.5);
  });

  it("線の始まりは線の始まりのまま", () => {
    expect(remapPosition(opened, shut, -1)).toBe(-1);
  });
});

describe("lineDelays", () => {
  it("入れ子の中へ移るときも、いちばん外のカテゴリの線だけが 1 回で動く", () => {
    const { delays, durations, total } = lineDelays(tree, "/updates", "/f1");
    expect([...delays.keys()]).toEqual(["users"]);
    expect(delays.get("users")).toBe(0);
    // /updates（4 番目）から /f1（2 番目）まで、間の点を 1 本の線で戻る
    expect(durations.get("users")).toBe(lineDuration(-2));
    expect(total).toBe(lineDuration(-2));
  });

  it("入れ子の中から外へ移るときも、止まらずに 1 回で動く", () => {
    const { delays, durations } = lineDelays(tree, "/install", "/f2");
    expect([...delays.keys()]).toEqual(["users"]);
    expect(durations.get("users")).toBe(lineDuration(3));
  });

  it("別のカテゴリへ移るときは、戻る線が先、伸びる線が後になる", () => {
    const { delays } = lineDelays(tree, "/f1", "/build");
    expect(delays.get("users")).toBe(0);
    expect(delays.get("developers")).toBe(lineDuration(-3));
  });

  it("同じページなら、動くカテゴリはない", () => {
    expect(lineDelays(tree, "/f1", "/f1").delays.size).toBe(0);
  });

  it("前の移動で動き続けている線があるときは、それが終わってから次の移動を始める", () => {
    const first = lineDelays(tree, "/build", "/install", new Map(), 1000);
    const second = lineDelays(tree, "/install", "/f1", first.ends, 1100);
    const remaining = first.ends.get("developers")! - 1100;
    expect(second.delays.get("users")).toBe(remaining);
  });

  it("動き途中の線の行き先が変わるときは、最大時間をかける", () => {
    const first = lineDelays(tree, "/install", "/updates", new Map(), 1000);
    const second = lineDelays(tree, "/updates", "/f1", first.ends, 1100);
    expect(second.durations.get("users")).toBe(MAX_LINE_DURATION);
  });
});
