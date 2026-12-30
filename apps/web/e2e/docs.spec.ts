import { expect, type Page, test } from "@playwright/test";

import { fixFrameTime, gotoStill, waitForFonts, watchErrors } from "./helpers";

const article = (page: Page) => page.locator("#nd-page");
const title = (page: Page) => article(page).getByRole("heading", { level: 1 });

const boxOf = async (page: Page, selector: string) =>
  (await page.locator(selector).first().boundingBox())!;

/** 動きを減らさずにページを開き、読み込み画面が消えて、本文のフェードインが終わるまで待つ */
async function gotoMoving(page: Page, path: string) {
  // Windows の WebKit は、動画のあるページで load イベントを出さない
  await page.goto(path, { waitUntil: "domcontentloaded" });
  await page.locator("html[data-hydrated]").waitFor({ state: "attached" });
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  await waitForFonts(page);
}

/** ページの一覧。広い画面は左の目次、狭い画面は左上のメニューの隣のボタンで開くページ一覧 */
async function openPageList(page: Page, isMobile: boolean, button = "Pages") {
  if (!isMobile) return page.locator("#docs-sidebar");
  await page.locator("header").getByRole("button", { name: button }).click();
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  return sheet;
}

const usersCategory = (list: ReturnType<Page["locator"]>) =>
  list.getByRole("button", { name: "For users", exact: true }).locator("../..");
const usersLine = (list: ReturnType<Page["locator"]>) =>
  usersCategory(list).locator("> [data-category-line]");

/** 閉じているカテゴリーを開く */
async function openCategory(list: ReturnType<Page["locator"]>, name: string) {
  const category = list.getByRole("button", { name });
  if ((await category.getAttribute("aria-expanded")) !== "true") await category.click();
  await expect(category).toHaveAttribute("aria-expanded", "true");
}

/** 開いたページ一覧は、スクロールしていても画面の左上の角に、ボタンと同じ余白を空けて出て、ヘッダーより手前になる */
async function expectSheetOnTop(page: Page) {
  const panel = page.locator("[data-menu-panel]");
  // ボタンから広がり終わるまで待つ
  await expect
    .poll(async () => {
      const box = await panel.boundingBox();
      return box && [box.x, box.y, box.width].map(Math.round);
    })
    .toEqual([16, 16, 320]);
  const onTop = await panel.evaluate((el) => {
    const box = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(box.left + 32, 32));
  });
  expect(onTop).toBe(true);
}

for (const [path, heading] of [
  ["/en/docs", "About nyaw"],
  ["/ja/docs", "nyaw について"],
  ["/en/docs/building", "Build from source"],
  ["/ja/docs/installation", "インストール"],
  ["/en/docs/updates", "How to update"],
] as const) {
  test(`${path} がエラーなく開く`, async ({ page }) => {
    const assertNoErrors = watchErrors(page);
    await gotoStill(page, path);
    await expect(page.locator("html")).toHaveAttribute("lang", path.slice(1, 3));
    await expect(title(page)).toHaveText(heading);
    await expect(page.getByRole("banner").first()).toBeVisible();
    await expect(page.getByRole("contentinfo")).toBeVisible();
    // 本文の `<main>` は1つだけ（サイトの枠と `fumadocs-ui` で重ねない）
    await expect(page.locator("main")).toHaveCount(1);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBe(0);
    assertNoErrors();
  });
}

test("サーバーが描画した本文は、ハイドレーションの間も消えない", async ({ page }) => {
  // 本文が表示されたあとで消えたらフラグを付ける
  await page.addInitScript(() => {
    let shown = false;
    new MutationObserver(() => {
      const visible = !!document.querySelector("#nd-page")?.getClientRects().length;
      if (shown && !visible) document.documentElement.dataset.blanked = "";
      shown ||= visible;
    }).observe(document, { subtree: true, childList: true, attributes: true });
  });
  // 本文のファイルの読み込みが遅い回線を模す
  await page.route(/\/assets\/e2e-components-[\w-]+\.js$/, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    await route.continue();
  });
  await gotoStill(page, "/en/docs/e2e-components");
  await expect(title(page)).toHaveText("Docs component fixture");
  await expect(page.locator("html")).not.toHaveAttribute("data-blanked");
});

test("言語のないパス、jp のパス、古いパスは、対応するページへ転送する", async ({ request }) => {
  for (const [from, to] of [
    ["/docs", "/ja/docs"],
    ["/jp/docs", "/ja/docs"],
    ["/jp/docs/installation", "/ja/docs/installation"],
    ["/en/docs/faq", "/en/docs/support"],
    ["/en/docs/troubleshooting", "/en/docs/support"],
    ["/ja/docs/faq", "/ja/docs/support"],
    ["/ja/docs/troubleshooting", "/ja/docs/support"],
  ] as const) {
    const res = await request.get(from, {
      headers: { "Accept-Language": "ja" },
      maxRedirects: 0,
    });
    expect(res.status(), from).toBe(308);
    expect(res.headers().location, from).toBe(to);
  }
});

test("存在しないページは、サイトの枠の中に 404 を出す", async ({ page }) => {
  const response = await page.goto("/en/docs/missing");
  expect(response?.status()).toBe(404);
  await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
  await expect(page.getByRole("banner")).toBeVisible();
  await expect(page.getByRole("contentinfo")).toBeVisible();
  await expect(page.locator("main")).toHaveCount(1);
});

test("head に SEO のタグがあり、サイトマップに載る", async ({ page, request, baseURL }) => {
  await gotoStill(page, "/ja/docs/installation");
  await expect(page).toHaveTitle("インストール / nyaw");
  await expect(page.locator('meta[name="description"]')).toHaveAttribute(
    "content",
    "nyaw を PC にインストールします。",
  );
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute(
    "href",
    `${baseURL}/ja/docs/installation`,
  );
  await expect(page.locator('link[hreflang="en"]')).toHaveAttribute(
    "href",
    `${baseURL}/en/docs/installation`,
  );
  expect(await (await request.get("/sitemap.xml")).text()).toContain(
    `<loc>${baseURL}/en/docs/installation</loc>`,
  );
});

test("fumadocs-ui の部品の文言は、ページの言語で出る", async ({ page, isMobile }) => {
  await gotoStill(page, "/ja/docs/e2e-components");
  await expect(article(page).getByRole("button", { name: "コードをコピー" }).first()).toBeVisible();
  await expect(page.getByText("次のページ")).toHaveCount(0);
  await expect(page.getByText("前のページ")).toHaveCount(0);
  if (isMobile) {
    await expect(page.getByRole("button", { name: "ページ一覧" })).toBeVisible();
  } else {
    await expect(page.getByRole("heading", { name: "目次" })).toBeVisible();
  }
});

test("目次からページを移り、言語を保つ", async ({ page, isMobile }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs");
  const list = await openPageList(page, isMobile);
  await list.getByRole("link", { name: "Installation" }).click();
  await expect(page).toHaveURL(/\/en\/docs\/installation$/);
  await expect(title(page)).toHaveText("Installation");
  await expect(page).toHaveTitle("Installation / nyaw");
  if (isMobile) await expect(page.getByRole("dialog")).toHaveCount(0);
  assertNoErrors();
});

test("ドキュメントの中で移るときは、サーバーに問い合わせず、本文だけを読み込む", async ({
  page,
  isMobile,
}) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs");
  // 最初のページで受け取った目次とページの一覧から、移る先の本文のファイルを引く（pageIndex.ts）
  const serverFns: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("/_serverFn/")) serverFns.push(request.url());
  });
  const list = await openPageList(page, isMobile);
  await list.getByRole("link", { name: "Installation" }).click();
  await expect(title(page)).toHaveText("Installation");
  await expect(page).toHaveTitle("Installation / nyaw");
  expect(serverFns).toEqual([]);
  assertNoErrors();
});

test("言語を替えると、同じページの訳を出す", async ({ page, isMobile }) => {
  test.skip(isMobile, "デスクトップのサイドバーに訳が出ることも確かめる");
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs/installation");
  await page.getByRole("button", { name: "Open menu" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Change language" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja\/docs\/installation$/);
  // ネストした一覧では、Esc でいったん親の一覧へ戻り、もう一度押すとメニューが閉じる
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog").getByRole("button", { name: "言語を変更" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(title(page)).toHaveText("インストール");
  await expect(
    page.locator("#docs-sidebar").getByRole("link", { name: "nyaw について" }),
  ).toBeVisible();
  assertNoErrors();
});

test("メニューから、ドキュメントを開ける", async ({ page }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en");
  await page.getByRole("button", { name: "Open menu" }).click();
  await page.getByRole("dialog").getByRole("link", { name: "Docs" }).click();
  await expect(page).toHaveURL(/\/en\/docs$/);
  await expect(title(page)).toHaveText("About nyaw");
  assertNoErrors();
});

test("色は標準の役割の色になる", async ({ page }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  const colours = () =>
    page.evaluate(() => {
      const style = (selector: string) => getComputedStyle(document.querySelector(selector)!);
      return {
        body: style("body").backgroundColor,
        text: style("#nd-docs-layout").color,
        code: style("#nd-page .shiki code span").color,
        callout: style("#nd-page [data-callout]").backgroundColor,
      };
    });
  const light = await colours();
  // body は面を持たず、帯の色（html の背景）が見える
  expect(light.body).toBe("rgba(0, 0, 0, 0)");
  expect(light.callout).not.toBe("rgba(0, 0, 0, 0)");
  // 本文の色は標準のライトの neutral-text
  expect(light.text).toBe("oklch(0.2435 0 0)");
});

test("検証用ページの図を表示する", async ({ page }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs/e2e-components");
  const diagram = article(page).getByRole("img", { name: /Diagram of the licences/ });
  await expect(diagram).toHaveCount(1);
  const loaded = () => diagram.evaluate((el: HTMLImageElement) => el.naturalWidth);
  await expect(diagram).toHaveAttribute("src", /license-en-light/);
  await diagram.scrollIntoViewIfNeeded();
  await expect.poll(loaded).toBe(840);
  assertNoErrors();
});

test("左の目次はカテゴリに分け、折りたためる", async ({ page, isMobile }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs");
  let list = await openPageList(page, isMobile);
  const development = list.getByRole("button", { name: "For developers" });
  // 「For users」は最初から開き、「For developers」は閉じている
  await expect(list.getByRole("link", { name: "Installation" })).toBeVisible();
  await expect(development).toHaveAttribute("aria-expanded", "false");
  await expect(list.getByRole("link", { name: "Build from source" })).toBeHidden();
  await development.click();
  await expect(list.getByRole("link", { name: "Build from source" })).toBeVisible();
  await development.click();
  await expect(list.getByRole("link", { name: "Build from source" })).toBeHidden();
  // 閉じているカテゴリーのページを開くと、そのカテゴリーは開く
  await gotoStill(page, "/en/docs/building");
  list = await openPageList(page, isMobile);
  await expect(list.getByRole("link", { name: "Build from source" })).toBeVisible();
  assertNoErrors();
});

test("カテゴリの線と点は項目のボタンの中に置き、線の上端は丸めてアイコンから離す", async ({
  page,
  isMobile,
}) => {
  await gotoStill(page, "/en/docs/usage");
  const list = await openPageList(page, isMobile);
  const category = usersCategory(list);
  const layout = await category.evaluate((el) => {
    const box = (node: Element) => node.getBoundingClientRect();
    const items = [...el.querySelectorAll(":scope > div > ul > li")].filter((li) =>
      li.querySelector(":scope > [data-dot]"),
    );
    // 点が、その項目のボタンの中にあるか
    const inside = items.map((li) => {
      const link = box(li.querySelector(":scope > a, :scope > div > div > button")!);
      const dot = box(li.querySelector(":scope > [data-dot] > span")!);
      return (
        dot.left >= link.left &&
        dot.right <= link.right &&
        dot.top >= link.top &&
        dot.bottom <= link.bottom
      );
    });
    const start = el.querySelector(":scope > [data-category-line]")!;
    const icon = start.parentElement!.querySelector("button svg")!;
    return {
      inside,
      states: items.map((li) => li.querySelector(":scope > [data-dot]")!.getAttribute("data-dot")),
      gap: box(start).top - box(icon).bottom,
      radius: parseFloat(getComputedStyle(start).borderTopLeftRadius),
    };
  });
  // 線は、下の項目の背景（開いているページの背景）より手前に描画する。ポインター透過指定を一時的に外して、
  // カテゴリーの線の上端から開いているページのドットまで、最前面の要素が線かドットであることを確認する
  const hidden = await category.evaluate((el) => {
    const parts = [...el.querySelectorAll<HTMLElement>("span.pointer-events-none")];
    for (const part of parts) part.style.pointerEvents = "auto";
    const start = el.querySelector(":scope > [data-category-line]")!.getBoundingClientRect();
    const dot = el.querySelector('[data-dot="current"]')!.getBoundingClientRect();
    const x = start.left + start.width / 2;
    const covered: number[] = [];
    for (let y = Math.ceil(start.top) + 1; y < dot.top + dot.height / 2; y++) {
      if (!parts.some((part) => part.contains(document.elementFromPoint(x, y)))) covered.push(y);
    }
    for (const part of parts) part.style.pointerEvents = "";
    return covered;
  });
  expect(hidden).toEqual([]);
  // 「For users」の5項目のうち、開いている2番目までを塗る
  expect(layout.states).toEqual(["lit", "current", "next", "ahead", "ahead"]);
  expect(layout.inside).toEqual(layout.states.map(() => true));
  expect(layout.gap).toBeGreaterThanOrEqual(5);
  expect(layout.radius).toBeGreaterThan(0);
});

/** 最初のカテゴリーの線の下端と、開いているページのドット中心の上下の差（px） */
const lineEnd = (list: ReturnType<Page["locator"]>) =>
  usersCategory(list).evaluate((el) => {
    const line = el.querySelector(":scope > [data-category-line]")!.getBoundingClientRect();
    const dot = el.querySelector('[data-dot="current"]')!.getBoundingClientRect();
    return Math.abs(line.bottom - (dot.top + dot.height / 2));
  });

test("カテゴリの線は 1 本で、開いているページの点で終わる", async ({ page, isMobile }) => {
  await gotoStill(page, "/en/docs/installation");
  const list = await openPageList(page, isMobile);
  const items = list.locator("li:has(> [data-dot])");
  await expect(items.locator("> [data-dot]").first()).toHaveAttribute("data-dot", "current");
  await expect(items.locator("> [data-dot]").nth(1)).toHaveAttribute("data-dot", "next");
  // 区切った線を並べると、丸い端の間に隙間が見えるため、カテゴリーごとに1本にする
  const lines = list.locator("[data-category-line]");
  // 入れ子のカテゴリーは線を持たず、最も外側のカテゴリーの線が中のドットまでつながる
  const outer = await list
    .locator("button[aria-expanded]")
    .evaluateAll((all) => all.filter((button) => !button.closest("li[data-nav-item]")).length);
  await expect(lines).toHaveCount(outer);
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  // 開いているページがないカテゴリーには、線を引かない
  await expect(
    list
      .getByRole("button", { name: "For developers" })
      .locator("../..")
      .locator("> [data-category-line]"),
  ).toHaveCSS("height", "0px");
});

test("カテゴリの外のページへ移ると、点を下から 1 つずつ消灯して線を戻す", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/updates");
  const list = page.locator("#docs-sidebar");
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  // 線が速く動く中ほどでも、各状態を描画できるよう、時刻を細かく進める
  await fixFrameTime(page, 8);
  // 「For users」の先頭の4つのドットの状態を、DOM に反映された順に記録する
  await list.evaluate((el) => {
    const seen: string[] = ((window as unknown as { states: string[] }).states = []);
    const record = () => {
      const dots = [...el.querySelectorAll("[data-dot]")].slice(0, 4);
      const states = dots.map((dot) => dot.getAttribute("data-dot")).join(",");
      if (seen.at(-1) !== states) seen.push(states);
    };
    record();
    new MutationObserver(record).observe(el, {
      subtree: true,
      attributes: true,
      attributeFilter: ["data-dot"],
    });
  });
  await list.getByRole("link", { name: "About nyaw" }).click();
  // 1フレームを8ms ずつ進めるため、描画の遅い環境では完了まで実時間がかかる
  await expect(usersLine(list)).toHaveCSS("height", "0px", { timeout: 20_000 });
  const states = () => page.evaluate(() => (window as unknown as { states: string[] }).states);
  await expect
    .poll(states)
    .toEqual([
      "lit,lit,lit,current",
      "lit,lit,current,next",
      "lit,current,next,ahead",
      "current,next,ahead,ahead",
      "ahead,ahead,ahead,ahead",
    ]);
});

test("カテゴリを折りたたむと、線はパネルの下端と一緒に縮む", async ({ page, isMobile }) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/updates");
  const list = page.locator("#docs-sidebar");
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  // 描画のたびに、線の長さとカテゴリーの高さを記録する
  await usersCategory(list).evaluate((el) => {
    const line = el.querySelector(":scope > [data-category-line]")!;
    const seen: [number, number][] = ((
      window as unknown as { heights: [number, number][] }
    ).heights = []);
    const record = () => {
      seen.push([
        line.getBoundingClientRect().height,
        line.parentElement!.getBoundingClientRect().height,
      ]);
      requestAnimationFrame(record);
    };
    record();
  });
  await list.getByRole("button", { name: "For users" }).click();
  await expect(usersLine(list)).toHaveCSS("height", "0px");
  const frames = await page.evaluate(
    () => (window as unknown as { heights: [number, number][] }).heights,
  );
  const full = frames[0]![0];
  // どの描画でも、線の長さは、開いていたときの長さとパネルの高さ（行の高さ 36px を除いた分）の短いほう
  for (const [length, category] of frames) {
    expect(Math.abs(length - Math.min(full, Math.max(0, category - 36)))).toBeLessThanOrEqual(1);
  }
});

test("左の目次の線は、開いているページが変わると長さをなめらかに変える", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/installation");
  const list = page.locator("#docs-sidebar");
  const line = usersLine(list);
  const height = () => line.evaluate((el) => el.getBoundingClientRect().height);
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  const before = await height();
  await fixFrameTime(page);
  // 描画のたびに線の長さを記録する
  await line.evaluate((el) => {
    const seen: [number, number][] = ((
      window as unknown as { lengths: [number, number][] }
    ).lengths = []);
    const record = (time: number) => {
      seen.push([time, el.getBoundingClientRect().height]);
      requestAnimationFrame(record);
    };
    requestAnimationFrame(record);
  });
  await list.getByRole("link", { name: "Usage" }).click();
  // 伸びきって、変わらない長さを何回か記録するまで待つ。途中で測ると、着いた長さの記録がない
  await page.waitForFunction((min) => {
    const seen = (window as unknown as { lengths: [number, number][] }).lengths.slice(-5);
    return seen.length === 5 && seen.every(([, length]) => length > min && length === seen[0]![1]);
  }, before + 30);
  expect(await lineEnd(list)).toBeLessThanOrEqual(1);
  const after = await height();
  const lengths = await page.evaluate(
    () => (window as unknown as { lengths: [number, number][] }).lengths,
  );
  // 途中の長さを経て伸びる
  expect(lengths.some(([, length]) => length > before + 2 && length < after - 2)).toBe(true);
  // `ease-in-out` なので、伸び始めてから着くまでの4分の1の時間ではまだ短く、4分の3ではほぼ伸びきる
  const start = lengths.findLast(([, length]) => length <= before + 0.5)![0];
  const end = lengths.find(([, length]) => length >= after - 0.5)![0];
  const progressAt = (ratio: number) => {
    const [, length] = lengths.find(([time]) => time >= start + (end - start) * ratio)!;
    return (length - before) / (after - before);
  };
  expect(progressAt(0.25)).toBeLessThan(0.25);
  expect(progressAt(0.75)).toBeGreaterThan(0.75);
});

test("左の目次に、題名のリンクを置かない", async ({ page, isMobile }) => {
  await gotoStill(page, "/ja/docs/installation");
  const list = await openPageList(page, isMobile, "ページ一覧");
  await expect(list.getByRole("link", { name: "nyaw について" })).toBeVisible();
  // 下のフッターのリンクは、本文の領域の外にある
  await expect(
    page.locator("#nd-docs-layout").getByRole("link", { name: "ドキュメント" }),
  ).toHaveCount(0);
});

test("左の目次の項目には、アイコンを付ける", async ({ page, isMobile }) => {
  await gotoStill(page, "/ja/docs");
  const list = await openPageList(page, isMobile, "ページ一覧");
  await openCategory(list, "開発者向け");
  for (const [role, name] of [
    ["link", "nyaw について"],
    ["button", "利用者向け"],
    ["link", "インストール"],
    ["link", "アップデートするには？"],
    ["button", "開発者向け"],
    ["link", "ビルド方法"],
  ] as const) {
    const item = list.getByRole(role, { name });
    await expect(item.locator("svg").first()).toBeVisible();
    // アイコンは文字の左に、行の高さを広げずに置く。狭い画面の目次は入場の途中で動くので、同じ描画の
    // 位置を比べる
    const layout = await item.evaluate((el) => {
      const icon = el.querySelector("svg")!.getBoundingClientRect();
      const text = el.querySelector(".fd-page-tree-item-name")!.getBoundingClientRect();
      return {
        gap: text.left - icon.right,
        offset: icon.top + icon.height / 2 - (text.top + text.height / 2),
      };
    });
    expect(layout.gap).toBeGreaterThanOrEqual(0);
    expect(Math.abs(layout.offset)).toBeLessThanOrEqual(2);
  }
});

test("左の目次は、カードの色の面を持つ角丸のパネルにする", async ({ page, isMobile }) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoStill(page, "/en/docs");
  const list = (await openPageList(page, isMobile)).locator("nav");
  // 標準の `card`（ページ全体の背景より少し暗い）
  await expect(list).toHaveCSS("background-color", "oklch(0.9551 0 0)");
  // 角は、中の項目の半径に、項目までの余白（8px）を足した同心円にする
  const radii = await list.evaluate((nav) => ({
    panel: parseFloat(getComputedStyle(nav).borderTopLeftRadius),
    item: parseFloat(getComputedStyle(nav.querySelector("a")!).borderTopLeftRadius),
  }));
  expect(radii.panel).toBeCloseTo(radii.item + 8, 0);
  // 最後の項目から下端までの余白は、項目から左右の端までと同じにする
  const inset = await list.evaluate((nav) => {
    const box = nav.getBoundingClientRect();
    const items = nav.querySelectorAll("a, button");
    const first = items[0]!.getBoundingClientRect();
    const last = items[items.length - 1]!.getBoundingClientRect();
    return { side: first.left - box.left, bottom: box.bottom - last.bottom };
  });
  expect(inset.bottom).toBeCloseTo(inset.side, 0);
  // 列の端から離れ、本文とは線ではなく余白で区切る
  const gap = await page.locator("#docs-sidebar").evaluate((column) => {
    const panel = column.querySelector("nav")!.getBoundingClientRect();
    const box = column.getBoundingClientRect();
    return { left: panel.left - box.left, right: box.right - panel.right };
  });
  expect(gap.left).toBeGreaterThan(0);
  expect(gap.right).toBeGreaterThan(0);
  await expect(page.locator("#docs-sidebar")).toHaveCSS("border-right-width", "0px");
});

test("左の目次のパネルは、目次の終わりで切れず、本文の終わりで止まる", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/building");
  const layout = page.locator("#nd-docs-layout");
  const panel = page.locator("#docs-sidebar nav");
  // 項目に合わせた高さで、列いっぱいには広げない
  const box = (await panel.boundingBox())!;
  expect(box.height).toBeLessThan(700 - 8 - 24);
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  // 本文の終わりでは、パネルの下端が本文の領域の下端を越えない（越えると、フッターの手前で下が切れて見える）
  await expect
    .poll(async () => {
      const end = (await layout.boundingBox())!;
      const now = (await panel.boundingBox())!;
      return now.y + now.height <= end.y + end.height + 1;
    })
    .toBe(true);
});

test("左の目次の上でのホイールは、端まで来てもページを動かさない", async ({ page, isMobile }) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 480 });
  // アニメーションを有効にして開き、`lenis`（ページの滑らかなスクロール）が動いている状態で確認する
  await gotoMoving(page, "/en/docs/building");
  // Windows の WebKit は `overscroll-behavior` に未対応（実機の Safari は16から対応）
  test.skip(!(await page.evaluate(() => CSS.supports("overscroll-behavior", "contain"))));
  await expect(page.locator("html")).toHaveClass(/lenis/);
  const panel = page.locator("#docs-sidebar nav");
  const room = await panel.evaluate((nav) => nav.scrollHeight - nav.clientHeight);
  expect(room).toBeGreaterThan(0);
  await panel.hover();
  for (let i = 0; i < 8; i++) await page.mouse.wheel(0, 400);
  await expect.poll(() => panel.evaluate((nav) => Math.round(nav.scrollTop))).toBe(room);
  // 端の先へ回しても、ページは動かない
  for (let i = 0; i < 4; i++) await page.mouse.wheel(0, 400);
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
});

test("左の目次のパネルは、押し上げられても上の角を丸く保つ", async ({ page, isMobile }) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/building");
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  // パネルは帯の下へ押し上げられ、上の角を描く部品は帯のすぐ下（8px）に留まる
  await expect.poll(async () => (await boxOf(page, "#docs-sidebar nav")).y).toBeLessThan(64);
  expect(Math.round((await boxOf(page, "[data-panel-cap]")).y)).toBe(8);
});

test("本文の上下端は、スクロールした中身をページの地へ溶かす", async ({ page }) => {
  await gotoStill(page, "/en/docs");
  const article = page.locator("#nd-page");
  for (const edge of ["::before", "::after"]) {
    const style = await article.evaluate((el, pseudo) => {
      const s = getComputedStyle(el, pseudo);
      return { position: s.position, image: s.backgroundImage, height: s.height };
    }, edge);
    expect(style.position).toBe("sticky");
    expect(style.image).toContain("linear-gradient");
    expect(style.height).not.toBe("0px");
  }
  // スクロール前は、題名にグラデーションを掛けない（本文の上の余白に収める）
  const overlap = await article.evaluate((el) => {
    const title = el.querySelector("[data-docs-title]")!.getBoundingClientRect();
    const top = parseFloat(getComputedStyle(el, "::before").height);
    return el.getBoundingClientRect().top + top - title.top;
  });
  expect(overlap).toBeLessThanOrEqual(0);
});

test("右の見出しの一覧は、読み進めた位置まで点と線を塗る", async ({ page, isMobile }) => {
  test.skip(isMobile, "右の一覧は広い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/e2e-components");
  const toc = page.locator("#nd-toc");
  const lit = toc.locator("li[data-lit]");
  const current = toc.locator('[aria-current="location"]');
  const lines = toc.locator("li path[data-line]");
  await expect(toc.locator("li")).toHaveCount(7);
  // ページの先頭では、どの見出しも読んでいない
  await expect(lit).toHaveCount(0);
  await expect(current).toHaveCount(0);
  await expect(lines).toHaveCount(0);

  const scrollToHeading = (id: string, top: number) =>
    page.evaluate(
      ([id, top]) => {
        const heading = document.getElementById(id as string)!;
        window.scrollTo(0, scrollY + heading.getBoundingClientRect().top - (top as number));
      },
      [id, top] as const,
    );
  // 2つ目の見出しが読む位置を過ぎたら、そこまでの2つを塗り、間の線を引ききる
  await scrollToHeading("packages-for-linux", 40);
  await expect(current).toHaveText("Packages for Linux");
  await expect(lit).toHaveCount(2);
  // 読んでいる見出しの点は、左の目次の開いているページの点と同じく、大きくしない（直径 10px）
  const dot = toc.locator("li[data-lit]").last().locator("a[aria-hidden] > span");
  await expect.poll(async () => (await dot.boundingBox())!.width).toBe(10);
  // 読んだ区間の線は最後まで引き、先端は丸くする
  await expect(lines.first()).toHaveCSS("stroke-dashoffset", "0px");
  await expect(lines.first()).toHaveCSS("stroke-linecap", "round");

  // 本文の末尾が画面に入れば、下のフッターを送りきる前に、最後の見出しまで塗る。Adobe Fonts のフォントなどが
  // 遅れて届くと本文の高さが変わり、末尾が画面の下へ出ることがあるため、末尾を再計測して送り直しながら待つ
  const scrollToBodyEnd = () =>
    page.evaluate(() => {
      const body = document.querySelector("#nd-page .prose")!.getBoundingClientRect();
      window.scrollTo(0, scrollY + body.bottom - innerHeight + 1);
      return document.documentElement.scrollHeight - innerHeight - scrollY;
    });
  await expect
    .poll(async () => ({
      footerLeft: (await scrollToBodyEnd()) > 200,
      current: await current.textContent(),
    }))
    .toEqual({ footerLeft: true, current: "Design documents" });
  await expect(lit).toHaveCount(7);
  assertNoErrors();
});

test("右の見出しの一覧の項目を押すと、その見出しまで塗る", async ({ page, isMobile }) => {
  test.skip(isMobile, "右の一覧は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoMoving(page, "/en/docs/e2e-components");
  const toc = page.locator("#nd-toc");
  await toc.getByRole("link", { name: "Build and run" }).click();
  await expect(page).toHaveURL(/#build-and-run$/);
  await expect(toc.locator('[aria-current="location"]')).toHaveText("Build and run");
  await expect(toc.locator("li[data-lit]")).toHaveCount(3);
  // 自分でスクロールすると、位置への追従に戻る
  await page.mouse.move(700, 400);
  for (let i = 0; i < 10; i++) await page.mouse.wheel(0, -400);
  await expect(toc.locator("li[data-lit]")).toHaveCount(0);
});

test("表の見出しのセルは、本文のセルとも枠線とも違う面にする", async ({ page }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  const style = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((el) => {
        const { backgroundColor, borderBottomColor, fontWeight } = getComputedStyle(el);
        return { backgroundColor, borderBottomColor, fontWeight };
      });
  const [table, head, cell] = await Promise.all(
    ["#nd-page table", "#nd-page th", "#nd-page td"].map(style),
  );
  // 本文のセルは面を持たず、表の面（カードの色）が見える
  expect(cell!.backgroundColor).toBe("rgba(0, 0, 0, 0)");
  expect(head!.backgroundColor).not.toBe(table!.backgroundColor);
  expect(head!.backgroundColor).not.toBe(cell!.borderBottomColor);
  expect(head!.fontWeight).toBe("700");
});

test("列は、スクロール中は画面に留まり、右の列と右上の角のボタンは末尾まで留まる", async ({
  page,
  isMobile,
}) => {
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/e2e-components");
  // 左の目次は、パネルが本文の領域の下端で止まる（上へ押し上げられる）ため、末尾では位置を確認しない
  const columns = isMobile ? ["[data-outline-trigger]"] : ["#docs-sidebar", "#nd-toc"];
  for (const position of [0.5, 1]) {
    await page.evaluate(
      (position) => window.scrollTo(0, document.documentElement.scrollHeight * position),
      position,
    );
    for (const selector of columns) {
      if (selector === "#docs-sidebar" && position === 1) continue;
      // 上辺の帯の下に留まる。角のボタンは、さらに凹みの空き（8px）を置く
      await expect
        .poll(async () => Math.round((await boxOf(page, selector)).y), selector)
        .toBe(isMobile ? 16 : 8);
    }
  }
  if (!isMobile) {
    await expect(page.locator("#nd-toc").getByRole("link").first()).toBeInViewport();
    // 本文の領域より下は切り取られ、フッターに重ならない。フッターの位置で手前にあるのはフッターになる
    const footerOnTop = await page.getByRole("contentinfo").evaluate((footer) => {
      const area = footer.getBoundingClientRect();
      return [32, area.width - 32].every((x) =>
        footer.contains(document.elementFromPoint(area.x + x, area.y + 24)),
      );
    });
    expect(footerOnTop).toBe(true);
  }
});

test("右の列は、スクロールの途中で揺れない", async ({ page, isMobile }) => {
  test.skip(isMobile, "右の列は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoMoving(page, "/en/docs/e2e-components");
  // 描画のたびに列の位置と大きさを記録しながら、末尾までスクロールする
  await page.evaluate(() => {
    const seen = new Set<string>();
    (window as unknown as { seen: Set<string> }).seen = seen;
    const record = () => {
      seen.add(
        ["#nd-toc"]
          .map((selector) => {
            const box = document.querySelector(selector)!.getBoundingClientRect();
            return `${Math.round(box.y)}:${Math.round(box.height)}`;
          })
          .join(" "),
      );
      requestAnimationFrame(record);
    };
    record();
  });
  await page.mouse.move(700, 400);
  for (let i = 0; i < 20; i++) await page.mouse.wheel(0, 200);
  await expect
    .poll(() =>
      page.evaluate(() => Math.ceil(scrollY + innerHeight - document.documentElement.scrollHeight)),
    )
    .toBeGreaterThanOrEqual(0);
  const seen = await page.evaluate(() => [...(window as unknown as { seen: Set<string> }).seen]);
  expect(seen).toHaveLength(1);
  // 上下の帯の間をほぼ満たす（700px の画面で、上下の帯 8px ずつを引いた高さに近い）
  expect(seen[0]).toMatch(/^8:/);
  const height = Number(seen[0].split(":")[1]);
  expect(height).toBeGreaterThan(700 - 2 * 8 - 80);
  // 下端は下の帯（8px）を越えない
  expect(8 + height).toBeLessThanOrEqual(700 - 8);
});

test("フッターは、ほかのページと同じく本文のカードの下に置く", async ({ page }) => {
  await gotoStill(page, "/en/docs/building");
  // カードとフッターは同じ時点で計測する（別々に計測すると、間に読み込みでカードの高さが変わった CI でずれる）。高さが
  // 収束するまで再計測する。
  const measure = () =>
    page.getByRole("contentinfo").evaluate((element) => {
      const layout = document.querySelector("#nd-docs-layout")!.getBoundingClientRect();
      const footer = element.getBoundingClientRect();
      return {
        gap: Math.round(footer.top - layout.bottom),
        narrower: Math.round(layout.width - footer.width),
      };
    });
  await expect.poll(async () => (await measure()).gap).toBeGreaterThanOrEqual(-1);
  // 本文の列ではなく、カードの幅いっぱいに置く
  expect((await measure()).narrower).toBeLessThanOrEqual(1);
});

test("題名は画面幅によらず角のボタンの下に一定の余白を取る", async ({ page }) => {
  await gotoStill(page, "/ja/docs");
  for (const [width, height, gap] of [
    [390, 800, 32],
    [767, 800, 32],
    [768, 800, 32],
    [1440, 800, 32],
    [1440, 540, 24],
    [1440, 1200, 40],
  ] as const) {
    await page.setViewportSize({ width, height });
    const card = await boxOf(page, "#nd-docs-layout");
    const heading = await boxOf(page, "#nd-page h1");
    const notch = width < 768 ? 72 : 80;
    expect(Math.abs(heading.y - card.y - notch - gap)).toBeLessThan(1);
  }
});

test("目次と本文の余白は、サイトの本文の左右の余白にそろう", async ({ page, isMobile }) => {
  test.skip(isMobile, "3 つの列が並ぶのは広い画面だけ");
  await page.setViewportSize({ width: 1440, height: 800 });
  await gotoStill(page, "/en/docs/e2e-components");
  const [card, sidebarIcon, sidebarText, title, tocTitle] = await Promise.all(
    [
      "#nd-docs-layout",
      "#docs-sidebar a svg",
      "#docs-sidebar .fd-page-tree-item-name",
      "#nd-page [data-docs-title]",
      "#toc-title",
    ].map((selector) => boxOf(page, selector)),
  );
  // 目次の項目の左端は、カードの端から --content-pad-x（2rem）
  expect(Math.abs(sidebarIcon!.x - card!.x - 32)).toBeLessThanOrEqual(1);
  // 題名の外枠と右の見出しの一覧は、カードの上端から --docs-pad-top（2.5rem）の同じ高さで始まる
  for (const first of [title, tocTitle]) {
    expect(Math.abs(first!.y - card!.y - 40)).toBeLessThanOrEqual(2);
  }
  // 左の目次の1行目は、左右の余白と同じ高さから、角のノッチの深さだけ下がって始まる
  const notch = await page.evaluate(() => {
    const probe = document.createElement("div");
    probe.style.height = "var(--notch-depth)";
    document.body.append(probe);
    const depth = probe.getBoundingClientRect().height;
    probe.remove();
    return depth;
  });
  expect(Math.abs(sidebarText!.y - card!.y - 32 - notch)).toBeLessThanOrEqual(2);
  // 見出しの一覧が右上の角のボタンになる幅では、角のノッチの下を1rem 空ける
  await page.setViewportSize({ width: 1024, height: 800 });
  for (const [selector, top] of [
    ["#docs-sidebar .fd-page-tree-item-name", 32 + notch],
    ["#nd-page [data-docs-title]", notch + 16],
  ] as const) {
    await expect
      .poll(async () =>
        Math.abs((await boxOf(page, selector)).y - (await boxOf(page, "#nd-docs-layout")).y - top),
      )
      .toBeLessThanOrEqual(2);
  }
});

test("題名の上にカテゴリの名前を、下に説明を出さない", async ({ page }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  await expect(page.locator("#nd-page [data-docs-title] p")).toHaveCount(0);
  // 題名の次は、すぐ本文
  await expect(page.locator("#nd-page > [data-docs-title] + .prose")).toHaveCount(1);
  // 題名は、節の見出しより大きい
  const size = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  expect(await size("#nd-page h1")).toBeGreaterThan(await size("#nd-page .prose h2"));
});

test("ドキュメントの部品の色は、ゆっくり変わる", async ({ page, isMobile }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  const duration = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((el) => getComputedStyle(el).transitionDuration);
  // 目次の項目は、乗せた瞬間もトランジションを止めない
  const item = isMobile ? "#nd-page figure button" : "#docs-sidebar a:not([aria-current])";
  await page.locator(item).first().hover();
  expect(await duration(item)).toContain("0.3s");
  expect(await duration("#nd-page [role='tab']")).toContain("0.3s");
  if (!isMobile) expect(await duration("#nd-toc li > a:not([aria-hidden])")).toContain("0.3s");
});

test("タブの波紋は、箱の中に収まる", async ({ page }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  const box = page.locator("#nd-page :has(> [role='tablist'])");
  await expect(box).toHaveCSS("overflow", "clip");
  await page.getByRole("tab", { name: "Debian / Ubuntu" }).click();
  // 切り替えの途中は、前のタブの内容も残る
  await expect(page.getByRole("tabpanel", { name: "Debian / Ubuntu" })).toContainText(
    "sudo apt install",
  );
});

test("動きがあるときも、ドキュメントの中の移動で目次を出したままにする", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "目次が常に出るのは広い画面だけ");
  const assertNoErrors = watchErrors(page);
  await gotoMoving(page, "/en/docs");
  // ページ全体の不透明度が下がったらフラグを付ける
  await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>("[data-page]")!;
    new MutationObserver(() => {
      if (Number(el.style.opacity || 1) < 1) document.documentElement.dataset.faded = "";
    }).observe(el, { attributes: true, attributeFilter: ["style"] });
  });
  await openCategory(page.locator("#docs-sidebar"), "For developers");
  await page.locator("#docs-sidebar").getByRole("link", { name: "Build from source" }).click();
  await expect(title(page)).toHaveText("Build from source");
  await expect(page.locator("html")).not.toHaveAttribute("data-faded");
  assertNoErrors();
});

test("動きがあるときも、スクロールしてからページ一覧を開くと、画面の手前に出る", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "ページ一覧のボタンは狭い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await gotoMoving(page, "/en/docs/installation");
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight / 2));
  await openPageList(page, true);
  await expectSheetOnTop(page);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  assertNoErrors();
});

test("狭い画面では、ページ一覧のボタンを左上のメニューの隣に、見出しの一覧のボタンを右上の角に置く", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "ページ一覧のボタンは狭い画面だけに出る");
  await gotoStill(page, "/ja/docs/e2e-components");
  const pagesButton = page.locator("header").getByRole("button", { name: "ページ一覧" });
  const pages = (await pagesButton.boundingBox())!;
  const outline = (await page.locator("[data-outline-trigger]").boundingBox())!;
  const menu = (await page.locator("[data-menu-trigger]").boundingBox())!;
  const { width } = page.viewportSize()!;
  expect([pages.x, pages.y, pages.width]).toEqual([menu.x + menu.width + 8, menu.y, menu.width]);
  expect(width - outline.x - outline.width).toBeCloseTo(menu.x, 0);
  expect([outline.y, outline.height]).toEqual([menu.y, menu.height]);
  // 2つのノッチ（周囲の8px と、上辺へつなぐ丸み）は重ならない
  expect(outline.x - pages.x - pages.width).toBeGreaterThan(16);
});

test("角のボタンは、左上、右上、右下の順に登場する", async ({ page, isMobile }) => {
  test.skip(!isMobile, "左上の並びと右上の角のボタンは狭い画面に出る");
  // 各ボタンが見え始めた時刻を記録する。途中の見出しへのリンクで開くと、右下のボタンも登場に加わる
  await page.addInitScript(() => {
    const seen: string[] = [];
    const frames: number[] = [];
    let frame = 0;
    Object.assign(window, { seen, frames });
    const targets = {
      menu: () => document.querySelector("[data-menu-trigger]"),
      pages: () =>
        document
          .querySelector("[data-menu-trigger]")
          ?.closest("header")
          ?.querySelectorAll("button")[1],
      outline: () => document.querySelector("[data-outline-trigger]"),
      top: () => document.querySelector('[data-corner="bottom-right"] button'),
    };
    const look = () => {
      frame++;
      const loading = document.querySelector("#loading-screen");
      const covered = !loading || getComputedStyle(loading).display !== "none";
      for (const [name, find] of Object.entries(targets)) {
        const el = find();
        if (seen.includes(name) || !el || covered) continue;
        const box = el.getBoundingClientRect();
        const inside =
          box.bottom > 24 &&
          box.top < innerHeight - 24 &&
          box.right > 24 &&
          box.left < innerWidth - 24;
        if (inside && getComputedStyle(el).visibility === "visible") {
          seen.push(name);
          frames.push(frame);
        }
      }
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  });
  await page.goto("/en/docs/building#build-and-run");
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { seen: string[] }).seen))
    .toEqual(["menu", "pages", "outline", "top"]);
  // 同じフレームで一斉に出ていない
  const frames = await page.evaluate(() => (window as unknown as { frames: number[] }).frames);
  expect(frames.at(-1)).toBeGreaterThan(frames[0]!);
});

test("並びのボタンの 1 つをパネルにすると、ほかのボタンは出ていき、閉じると動いて戻る", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "左上の並びは狭い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await gotoMoving(page, "/en/docs/building");
  const buttons = page.locator('[data-corner="top-left"] button');
  await expect(buttons).toHaveCount(2);
  // 並びが降りきって、定位置に着くのを待つ
  await expect(page.locator('[data-notch="top-left"]').first()).toHaveAttribute(
    "data-extend",
    "56",
  );
  for (const [pressed, other] of [
    [0, 1],
    [1, 0],
  ]) {
    const neighbour = buttons.nth(other);
    // ポインターが乗ったボタンは大きくなるため、位置は中心で比較する
    const centre = async () => {
      const box = (await neighbour.boundingBox())!;
      return box.y + box.height / 2;
    };
    const home = await centre();
    await buttons.nth(pressed).click();
    // 画面の上の外まで出ていく
    await expect
      .poll(() => neighbour.evaluate((el) => el.getBoundingClientRect().bottom))
      .toBeLessThanOrEqual(0);
    // 閉じ始めてから、見え始めるまでの時間（ms）
    await neighbour.evaluate((el) => {
      let start = Infinity;
      Object.assign(window, { returned: undefined });
      addEventListener("keydown", () => (start = performance.now()), { capture: true, once: true });
      const look = () => {
        if (el.getBoundingClientRect().bottom <= 0) return requestAnimationFrame(look);
        Object.assign(window, { returned: performance.now() - start });
      };
      look();
    });
    await page.keyboard.press("Escape");
    await expect.poll(() => neighbour.evaluate((el) => el.style.transform)).toBe("");
    await expect.poll(centre).toBeCloseTo(home, 0);
    // いきなり現れず、パネルが縮んでから戻る。描画が遅い環境でも変わらないよう、途中のフレームではなく時間で判定する
    const returned = await page.evaluate(
      () => (window as unknown as { returned: number }).returned,
    );
    expect(returned).toBeGreaterThan(150);
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
  assertNoErrors();
});

test("ページ一覧のリンクは、ページ全体を読み込み直さずに移る", async ({ page, isMobile }) => {
  await gotoMoving(page, "/en/docs/building");
  await page.evaluate(() => Object.assign(window, { kept: true }));
  const list = await openPageList(page, isMobile);
  await list.getByRole("link", { name: "About nyaw" }).click();
  await expect(page).not.toHaveURL(/building/);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await page.evaluate(() => "kept" in window)).toBe(true);
});

test("角の一覧を開いたまま、戻るでページを移ると閉じる", async ({ page, isMobile }) => {
  test.skip(!isMobile, "角の一覧は狭い画面だけに出る");
  for (const open of ["pages", "outline"]) {
    await gotoMoving(page, "/en/docs/building");
    const list = await openPageList(page, isMobile);
    await list.getByRole("link", { name: "About nyaw" }).click();
    await expect(page).not.toHaveURL(/building/);
    await expect(page.getByRole("dialog")).toHaveCount(0);
    if (open === "pages") await openPageList(page, isMobile);
    else await page.locator("[data-outline-trigger]").click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.goBack();
    await expect(page).toHaveURL(/building/);
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
});

test("メニューが閉じ終わる前にページ一覧を開いても、凹みは本来の角の形に戻る", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "左上の並びは狭い画面だけに出る");
  await gotoMoving(page, "/en/docs/building");
  const buttons = page.locator('[data-corner="top-left"] button');
  await expect(buttons).toHaveCount(2);
  await buttons.nth(0).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await buttons.nth(1).evaluate((el: HTMLElement) => el.click());
  const curve = page.locator('[data-notch="top-left"] path[data-final]').first();
  // 前のメニューの面が外れた後も、後のメニューが描いた形のまま
  await expect(page.locator("[data-menu-panel]")).toHaveCount(1);
  await expect(page.getByRole("dialog", { name: "Pages" })).toBeVisible();
  expect(await buttons.nth(0).evaluate((el) => el.getBoundingClientRect().bottom)).toBeLessThan(0);
  await expect(curve).toHaveAttribute("d", "");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // ノッチは、ポインターが乗って大きくなったボタンにも合わせるため、外して比較する
  await page.mouse.move(200, 600);
  await expect
    .poll(() => curve.evaluate((el: SVGElement) => el.getAttribute("d") === el.dataset.final))
    .toBe(true);
});

test("ページ一覧をスクロールして閉じても、ボタンの絵は面の中心にある", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "ページ一覧のボタンは狭い画面だけに出る");
  await page.setViewportSize({ width: 390, height: 400 });
  await gotoMoving(page, "/en/docs/building");
  await openPageList(page, isMobile);
  const panel = page.locator("[data-menu-panel]");
  await expect(panel).toHaveCSS("overflow-y", "auto");
  const gap = await panel.evaluate(async (el) => {
    el.scrollTop = 80;
    if (el.scrollTop !== 80) throw new Error("not scrollable");
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
    // 閉じる動きが始まり、面の下側が切り取られるまで待つ。決まった時間だけ待つと、混んだ CI ではまだ閉じ始めていない
    const cut = () => {
      const inset = getComputedStyle(el)
        .clipPath.split(" round")[0]
        .match(/[\d.]+px/g);
      return inset?.[2] ? parseFloat(inset[2]) : 0;
    };
    const deadline = performance.now() + 5000;
    while (el.style.overflowY !== "hidden" || cut() < 20) {
      if (!el.isConnected || performance.now() > deadline) throw new Error("not closing");
      await new Promise(requestAnimationFrame);
    }
    const middle = (target: Element) => {
      const box = target.getBoundingClientRect();
      return box.top + box.height / 2;
    };
    // コンテナの下側でクリッピングされた分を除き、見えている領域の中心と比較する
    return middle(el.querySelector("[data-menu-icon]")!) - (middle(el) - cut() / 2);
  });
  expect(Math.abs(gap)).toBeLessThan(1);
});

test("メニューを閉じてすぐ開き直しても、凹みは本来の角の形に戻る", async ({ page }) => {
  await gotoMoving(page, "/en/docs/building");
  await page.locator("[data-menu-trigger]").click();
  const curve = page.locator('[data-notch="top-left"] path[data-final]').first();
  await expect(curve).toHaveAttribute("d", "");
  // 凹みがまだ押し込まれていない、閉じ始めに開き直す
  await page.evaluate(async () => {
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
    await new Promise(requestAnimationFrame);
    document.querySelector<HTMLElement>("[data-menu-trigger]")!.click();
  });
  // 開く動きが終わると、面は中をスクロールできるようになる
  await expect(page.locator("[data-menu-panel]")).toHaveCSS("overflow-y", "auto");
  await expect(curve).toHaveAttribute("d", "");
});

test("閉じ終わる前のメニューを、隣の一覧をはさんで開き直しても、凹みは本来の角の形に戻る", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "左上の並びは狭い画面だけに出る");
  await gotoMoving(page, "/en/docs/building");
  const buttons = page.locator('[data-corner="top-left"] button');
  await expect(buttons).toHaveCount(2);
  await buttons.nth(0).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  // 閉じるアニメーション（0.66秒）の間に続けて操作するため、ページ内で押す
  await page.evaluate(async () => {
    const [menu, pages] = document.querySelectorAll<HTMLElement>('[data-corner="top-left"] button');
    const wait = () => new Promise((done) => setTimeout(done, 60));
    const escape = () =>
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
      );
    escape();
    await wait();
    pages!.click();
    await wait();
    escape();
    await wait();
    menu!.click();
  });
  // 一覧の面が外れ、開き直したメニューだけが残る
  await expect(page.locator("[data-menu-panel]")).toHaveCount(1);
  await expect(page.getByRole("dialog", { name: "Open menu" })).toBeVisible();
  await expect(page.locator('[data-notch="top-left"] path[data-final]').first()).toHaveAttribute(
    "d",
    "",
  );
});

test("メニューを開いたまま画面を狭めても、増えたボタンは凹みの外にあり、閉じると定位置に戻る", async ({
  page,
}) => {
  await page.setViewportSize({ width: 900, height: 800 });
  await gotoMoving(page, "/en/docs/building");
  const buttons = page.locator('[data-corner="top-left"] button');
  await buttons.first().click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.setViewportSize({ width: 390, height: 800 });
  await expect(buttons).toHaveCount(2);
  const notch = page.locator('[data-notch="top-left"]').first();
  await expect(notch).toHaveAttribute("data-extend", "56");
  const pages = buttons.nth(1);
  // ボタンは行き過ぎてから止まる。アニメーション途中でもちょうど定位置を通るフレームで `data-extend` が付くため、止まるまで待つ
  await expect
    .poll(() => pages.evaluate((el) => el.getBoundingClientRect().bottom))
    .toBeLessThanOrEqual(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.mouse.move(200, 600);
  await expect.poll(() => pages.evaluate((el) => el.getBoundingClientRect().top)).toBe(16);
  const curve = notch.locator("path[data-final]");
  await expect
    .poll(() => curve.evaluate((el: SVGElement) => el.getAttribute("d") === el.dataset.final))
    .toBe(true);
});

test("ドキュメントを離れると、並びのボタンをしまい、凹みもメニューの分だけに戻す", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "ページ一覧のボタンは狭い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await gotoMoving(page, "/en/docs/building");
  const extend = () =>
    page
      .locator('[data-notch="top-left"]')
      .first()
      .evaluate((notch) => Number((notch as SVGElement).dataset.extend ?? 0));
  const pages = page.locator("header").getByRole("button", { name: "Pages" });
  await expect(pages).toBeVisible();
  await expect.poll(extend).toBe(56);
  await page.getByRole("contentinfo").getByRole("link", { name: "Donate" }).click();
  await expect(page).toHaveURL(/\/en\/donate$/);
  await expect(pages).toHaveCount(0);
  await expect(page.locator("[data-outline-trigger]")).toHaveCount(0);
  expect(await extend()).toBe(0);
  assertNoErrors();
});

test("前後のページへのカードは、ページの末尾で先頭へ戻るボタンに重ならない", async ({
  page,
  isMobile,
}) => {
  await gotoStill(page, "/en/docs/building");
  const cards = [/^How to report a bug/, /^Overview/].map((name) =>
    article(page).getByRole("link", { name }).last(),
  );
  const top = page.getByRole("button", { name: "Back to top" });
  for (const width of isMobile ? [page.viewportSize()!.width] : [900, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await expect(top).toBeVisible();
    // ボタンの周りの凹み（8px）も避ける
    for (const link of cards) {
      await expect
        .poll(async () => {
          const card = (await link.boundingBox())!;
          const button = (await top.boundingBox())!;
          return card.y + card.height <= button.y - 8 || card.x + card.width <= button.x - 8;
        })
        .toBe(true);
    }
  }
});

test("fumadocs-ui の半透明の指定は使わない", async ({ page }) => {
  await gotoStill(page, "/en/docs/e2e-components");
  const blurred = await page.evaluate(() =>
    [...document.querySelectorAll("#nd-docs-layout *")]
      .filter((el) => getComputedStyle(el).backdropFilter !== "none")
      .map((el) => el.outerHTML.slice(0, 120)),
  );
  expect(blurred).toEqual([]);
});

test("狭い画面のページ一覧は、描画の重いぼかしを使わない", async ({ page, isMobile }) => {
  test.skip(!isMobile, "ページ一覧のボタンは狭い画面だけに出る");
  await gotoStill(page, "/en/docs/building");
  await openPageList(page, true);
  // 画面を広く覆って動く面（背景とパネル）を調べる。中の小さな部品の影は対象にしない
  const effects = await page.locator("[data-base-ui-portal] > *").evaluateAll((surfaces) =>
    surfaces.map((el) => {
      const style = getComputedStyle(el);
      return [style.backdropFilter, style.filter, style.boxShadow]
        .filter((value) => value && value !== "none")
        .join(" ");
    }),
  );
  expect(effects.length).toBeGreaterThanOrEqual(2);
  expect(effects.filter(Boolean)).toEqual([]);
});

test("幅の狭い画面では、右上の角のボタンから見出しの一覧を開き、読んでいる見出しを示す", async ({
  page,
}) => {
  const assertNoErrors = watchErrors(page);
  await page.setViewportSize({ width: 900, height: 700 });
  await gotoStill(page, "/ja/docs/e2e-components");
  const trigger = page.locator("[data-outline-trigger]");
  await expect(trigger).toHaveText("目次");
  await trigger.click();
  const outline = page.getByRole("dialog", { name: "目次" });
  await expect(outline.getByRole("listitem")).toHaveCount(7);
  // この一覧は、点を右に置き、見出しを右にそろえる
  const item = outline.getByRole("listitem").first();
  await expect(item.getByRole("link")).toHaveCSS("text-align", "right");
  const row = (await item.boundingBox())!;
  const dot = (await item.locator("a[aria-hidden]").boundingBox())!;
  expect(dot.x).toBeGreaterThan(row.x + row.width / 2);
  // 一覧は、ボタンの右上の角を保ったまま広がり、左の目次に重ならない
  const panel = page.locator("[data-menu-panel]");
  const button = (await trigger.boundingBox())!;
  const sidebar = (await page.locator("#docs-sidebar").boundingBox())!;
  await expect
    .poll(async () => {
      const box = (await panel.boundingBox())!;
      return [box.x + box.width - button.x - button.width, box.y - button.y].map(Math.round);
    })
    .toEqual([0, 0]);
  expect((await panel.boundingBox())!.x).toBeGreaterThanOrEqual(sidebar.x + sidebar.width);
  await outline.getByRole("link", { name: "ビルドと起動" }).click();
  await expect(page).toHaveURL(/#/);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // 前の名前は、押し出したら残さない
  await expect(trigger).toHaveText("目次: ビルドと起動");
  assertNoErrors();
});

test("目次ボタンは幅を広げてから新しい見出しを見せ、前の見出しが消えてから縮める", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await gotoMoving(page, "/ja/docs/building");
  const trigger = page.locator("[data-outline-trigger]");
  await expect(trigger).toHaveText("目次");
  // 2回目からも動くことを確認する
  for (const name of ["必要なツールと依存パッケージ", "ビルドと起動", "開発向けの起動オプション"]) {
    const transition = await trigger.evaluate(async (button, name) => {
      const heading = [...document.querySelectorAll("#nd-page h2")].find((h) =>
        h.textContent!.includes(name),
      )!;
      const label = button.querySelector<HTMLElement>("[data-outline-label]")!;
      // CI では描画の間隔が空くので、目次の動きだけを止め、指定した時点の姿を読む
      const animate = Element.prototype.animate;
      const animations: Animation[] = [];
      Element.prototype.animate = function (...args: Parameters<typeof animate>) {
        const animation = animate.apply(this, args);
        if (this === label || this.parentElement === label) {
          animation.pause();
          animation.currentTime = 0;
          animations.push(animation);
        }
        return animation;
      };
      const visible = (text: Element) => {
        const box = label.getBoundingClientRect();
        const rect = text.getBoundingClientRect();
        return Math.min(rect.bottom, box.bottom) - Math.max(rect.top, box.top) > 1;
      };
      const seek = (time: number) => {
        for (const animation of animations) animation.currentTime = time;
        return label.clientWidth;
      };
      try {
        window.scrollTo({
          top: window.scrollY + heading.getBoundingClientRect().top - 60,
          behavior: "instant",
        });
        const deadline = performance.now() + 3000;
        while (label.firstElementChild?.textContent !== name && performance.now() < deadline) {
          await new Promise(requestAnimationFrame);
        }
        const [next, previous] = label.children;
        const fit = label.getAnimations()[0]?.effect;
        const enter = next?.getAnimations()[0]?.effect;
        const leave = previous?.getAnimations()[0]?.effect;
        if (next?.textContent !== name || !previous || !fit || !enter || !leave) {
          throw new Error(`見出し「${name}」への切り替えが始まらなかった`);
        }
        const widthTiming = fit.getComputedTiming();
        const textTiming = enter.getComputedTiming();
        const resizeStart = widthTiming.delay ?? 0;
        const resizeEnd = Number(widthTiming.endTime);
        const enterStart = textTiming.delay ?? 0;
        const leaveEnd = Number(leave.getComputedTiming().endTime);
        const from = seek(0);
        // 終了イベントで前の名前が外れる前に、最終幅を読む
        const to = seek(Math.max(resizeEnd, Number(textTiming.endTime), leaveEnd) - 0.01);
        const width = seek(resizeStart + Number(widthTiming.activeDuration) / 2);
        const resizing = { width, entering: visible(next), leaving: visible(previous) };
        const slideWidth = seek(enterStart + Number(textTiming.activeDuration) / 2);
        return {
          from,
          to,
          resizing,
          sliding: { width: slideWidth, entering: visible(next) },
          resizeStart,
          resizeEnd,
          enterStart,
          leaveEnd,
        };
      } finally {
        Element.prototype.animate = animate;
        for (const animation of animations) animation.finish();
      }
    }, name);
    const { from, to, resizing, sliding, resizeStart, resizeEnd, enterStart, leaveEnd } =
      transition;
    await expect(trigger).toHaveText(`目次: ${name}`);
    expect(resizing.width, name).toBeGreaterThan(Math.min(from, to));
    expect(resizing.width, name).toBeLessThan(Math.max(from, to));
    expect(resizing.entering, name).toBe(to < from);
    expect(resizing.leaving, name).toBe(to > from);
    expect(sliding, name).toEqual({ width: Math.max(from, to), entering: true });
    if (to > from) expect(enterStart, name).toBeGreaterThanOrEqual(resizeEnd);
    if (to < from) expect(resizeStart, name).toBeGreaterThanOrEqual(leaveEnd);
  }
});

test("見出しへのリンクは、角のボタンの下に見出しを出す", async ({ page, isMobile }) => {
  await gotoMoving(page, "/en/docs/e2e-components");
  if (isMobile) await page.locator("[data-outline-trigger]").click();
  const toc = isMobile ? page.getByRole("dialog") : page.locator("#nd-toc");
  const link = toc.getByRole("link", { name: "Build and run" });
  if (isMobile) {
    // 一覧を開いた直後に自動操作で押すと、操作の前に Playwright がページを送り、`lenis` の位置同期より
    // 先に遷移先を計算する。ユーザーの操作では起きないため、要素の `click` を呼ぶ
    await link.evaluate((el: HTMLElement) => el.click());
  } else {
    await link.click();
  }
  await expect(page).toHaveURL(/#build-and-run$/);
  const heading = article(page).locator("#build-and-run");
  // 上端の帯と、狭い画面の角のボタンの下端
  const covered = await page.evaluate(() =>
    Math.max(
      ...["header", "[data-outline-trigger]"].map((selector) => {
        const box = document.querySelector(selector)?.getBoundingClientRect();
        return box?.height ? box.bottom : 0;
      }),
    ),
  );
  await expect
    .poll(async () => {
      const top = (await heading.boundingBox())!.y;
      return top >= covered && top <= covered + 48;
    })
    .toBe(true);
});

/** 「Features」の入れ子カテゴリー（開閉ボタンの親の親） */
const featuresCategory = (list: ReturnType<Page["locator"]>) =>
  list.getByRole("button", { name: "Features", exact: true }).locator("../..");

test("入れ子のカテゴリの項目は右へずらさず、点を親と同じ列に並べて、1 本の線でつなぐ", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoStill(page, "/en/docs/features/keyboard");
  const list = page.locator("#docs-sidebar");
  const features = featuresCategory(list);
  await expect(features.locator('[data-dot="current"]')).toHaveCount(1);
  const layout = await usersCategory(list).evaluate((users) => {
    const box = (node: Element) => node.getBoundingClientRect();
    const middle = (node: Element) => box(node).left + box(node).width / 2;
    const features = [...users.querySelectorAll(":scope > div > ul > li")].find((li) =>
      li.querySelector(":scope > div > div > button")?.textContent?.includes("Features"),
    )!;
    const nested = features.querySelector(":scope > div")!;
    const line = users.querySelector(":scope > [data-category-line]")!;
    const pad = (node: Element) => getComputedStyle(node).paddingInlineStart;
    return {
      // 親カテゴリーの項目、入れ子カテゴリーの行、その中の項目の左の余白
      paddings: [
        pad(users.querySelector(":scope > div > ul > li > a")!),
        pad(nested.querySelector(":scope > div > button")!),
        pad(nested.querySelector(":scope > div > ul > li > a")!),
      ],
      // 点の中心と線の中心の x 座標
      xs: [...[...users.querySelectorAll("[data-dot] > span")].map(middle), middle(line)].map(
        Math.round,
      ),
      nestedLines: nested.querySelectorAll("[data-category-line]").length,
      states: [...users.querySelectorAll("[data-dot]")].map((dot) => dot.getAttribute("data-dot")),
    };
  });
  expect(new Set(layout.paddings).size).toBe(1);
  expect(new Set(layout.xs).size).toBe(1);
  // 入れ子のカテゴリーは線を持たず、親の線が入れ子カテゴリー内の開いているページのドットまで届く
  expect(layout.nestedLines).toBe(0);
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  // 入れ子カテゴリーのドットは通過済みとし、現在のドットと次のドットは1つずつにする
  expect(layout.states.filter((state) => state === "current")).toHaveLength(1);
  expect(layout.states.filter((state) => state === "next")).toHaveLength(1);
});

test("親の線が入れ子のカテゴリを通り越すときは、中の点も塗る", async ({ page, isMobile }) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoStill(page, "/en/docs/updates");
  const list = page.locator("#docs-sidebar");
  await openCategory(list, "Features");
  const dots = featuresCategory(list).locator(":scope > div[id] li > [data-dot]");
  await expect(dots.first()).toBeVisible();
  await expect
    .poll(() => dots.evaluateAll((all) => all.map((dot) => dot.getAttribute("data-dot"))))
    .toEqual(Array.from({ length: await dots.count() }, () => "lit"));
});

/** 「For users」の線の始まりから、「Features」の点の中心までの長さ（px） */
const featuresStop = (list: ReturnType<Page["locator"]>) =>
  usersCategory(list).evaluate((users) => {
    const line = users.querySelector(":scope > [data-category-line]")!.getBoundingClientRect();
    const features = [...users.querySelectorAll(":scope > div > ul > li")].find((li) =>
      li.querySelector(":scope > div > div > button")?.textContent?.includes("Features"),
    )!;
    const dot = features.querySelector(":scope > [data-dot]")!.getBoundingClientRect();
    return dot.top + dot.height / 2 - line.top;
  });

test("入れ子のカテゴリを閉じると、線はパネルと一緒にそのカテゴリの点まで縮む", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/features/keyboard");
  const list = page.locator("#docs-sidebar");
  const trigger = list.getByRole("button", { name: "Features" });
  const category = trigger.locator("../..");
  const line = usersLine(list);
  const height = () => line.evaluate((el) => el.getBoundingClientRect().height);
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
  const full = await height();
  const stop = await featuresStop(list);
  await category.locator("> div[id]").evaluate((panel) => {
    (panel as HTMLElement).style.transitionDuration = "1s";
  });
  await trigger.click();
  // パネルと一緒に、途中の長さを経て縮む
  await expect
    .poll(async () => {
      const now = await height();
      return now > stop + 2 && now < full - 2;
    })
    .toBe(true);
  // 閉じたカテゴリーのドットで線が終わる
  await expect(category.locator("..").locator("> [data-dot]")).toHaveAttribute(
    "data-dot",
    "current",
  );
  await expect.poll(() => lineEnd(list)).toBeLessThanOrEqual(1);
});

/** 「For users」の線が開いているページのドットで止まり、入れ子のカテゴリーを開くアニメーションも終わるまで待つ */
async function waitLineStill(page: Page, list: ReturnType<Page["locator"]>) {
  const height = () => usersLine(list).evaluate((el) => el.getBoundingClientRect().height);
  // 開き始めは、パネルの高さが0で線も動かない。高負荷な CI ではこの間が300ms を超え、止まったように見えるため、
  // パネルがコンテンツの高さまで開ききるのを先に待つ
  await expect
    .poll(() =>
      list
        .locator("[data-nav-panel]")
        .evaluateAll((panels) =>
          panels.every(
            (panel) => Math.abs(panel.getBoundingClientRect().height - panel.scrollHeight) < 1,
          ),
        ),
    )
    .toBe(true);
  await expect
    .poll(async () => {
      const first = await height();
      await page.waitForTimeout(300);
      return first === (await height()) && (await lineEnd(list)) <= 1;
    })
    .toBe(true);
  return height();
}

/** 描画のたびに、「For users」の線の長さを時刻と一緒に記録する */
const recordLengths = (list: ReturnType<Page["locator"]>) =>
  usersLine(list).evaluate((el) => {
    const seen: [number, number][] = ((
      window as unknown as { lengths: [number, number][] }
    ).lengths = []);
    const record = (time: number) => {
      seen.push([time, el.getBoundingClientRect().height]);
      requestAnimationFrame(record);
    };
    requestAnimationFrame(record);
  });

/** 記録した線の長さが `from` から変わり、変わらない長さを何回か記録するまで待って、記録を返す */
async function settledLengths(page: Page, from: number) {
  await page.waitForFunction((from) => {
    const seen = (window as unknown as { lengths: [number, number][] }).lengths.slice(-5);
    return (
      seen.length === 5 &&
      seen.every(([, length]) => Math.abs(length - from) > 2 && length === seen[0]![1])
    );
  }, from);
  return page.evaluate(() => (window as unknown as { lengths: [number, number][] }).lengths);
}

test("下のページから入れ子のカテゴリの中のページへ移ると、線は行き先の点より上へ行かずに縮む", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/updates");
  const list = page.locator("#docs-sidebar");
  await openCategory(list, "Features");
  const before = await waitLineStill(page, list);
  await fixFrameTime(page);
  await recordLengths(list);
  await list.getByRole("link", { name: "Virtual keyboard" }).click();
  const lengths = await settledLengths(page, before);
  expect(await lineEnd(list)).toBeLessThanOrEqual(1);
  const after = lengths.at(-1)![1];
  expect(after).toBeLessThan(before);
  // 途中の長さを経て縮む
  expect(lengths.some(([, length]) => length < before - 2 && length > after + 2)).toBe(true);
  // 「Features」の点まで縮んでから中の点へ伸び直さず、行き先の点で止まる
  expect(Math.min(...lengths.map(([, length]) => length))).toBeGreaterThanOrEqual(after - 1);
});

test("上のページから入れ子のカテゴリの中のページへ移ると、線は入れ子のカテゴリの点で止まらずに伸びる", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "左の目次は広い画面だけに出る");
  await gotoMoving(page, "/en/docs/installation");
  const list = page.locator("#docs-sidebar");
  await openCategory(list, "Features");
  const before = await waitLineStill(page, list);
  const stop = await featuresStop(list);
  await fixFrameTime(page);
  await recordLengths(list);
  await list.getByRole("link", { name: "Virtual keyboard" }).click();
  const lengths = (await settledLengths(page, before)).map(([, length]) => length);
  expect(await lineEnd(list)).toBeLessThanOrEqual(1);
  expect(lengths.at(-1)!).toBeGreaterThan(stop + 30);
  // 1回のアニメーションで伸び続ける
  for (const [index, length] of lengths.entries()) {
    if (index) expect(length).toBeGreaterThanOrEqual(lengths[index - 1]! - 0.5);
  }
  // 「Features」のドット付近で減速して止まらない。1本の `ease-in-out` なら、ドットの前後6px を
  // 1、2フレームで通り過ぎる
  expect(lengths.filter((length) => Math.abs(length - stop) <= 6).length).toBeLessThanOrEqual(3);
});

test("注釈の番号は見出しへのリンクとして利用できる", async ({ page }) => {
  await gotoStill(page, "/en/docs/features/keyboard");
  const badge = article(page)
    .getByRole("link", { name: "1", exact: true })
    .and(article(page).locator('svg a[href="#key-1"]'));
  await expect(badge).toBeVisible();
  await expect(
    article(page).locator("#key-1").getByRole("link", { name: "1 Function keys", exact: true }),
  ).toBeVisible();
});

test("カルーセルが行き先に着かなかったときは、表示中の枚数を選び直す", async ({ page }) => {
  await gotoStill(page, "/en/docs/features/keyboard");
  const carousel = article(page).locator('[aria-roledescription="carousel"]');
  const track = carousel.locator("> div").first();
  const first = carousel.getByRole("button", { name: "Full size" });
  const last = carousel.getByRole("button", { name: "Compact" });
  // 送りがキャンセルされ、スクロールの通知が来ない場合を再現する
  const original = await track.evaluateHandle((el) => el.scrollTo);
  await track.evaluate((el) => {
    el.scrollTo = () => {};
  });
  await last.click();
  await expect(last).toHaveAttribute("aria-current", "true");
  await expect(first).toHaveAttribute("aria-current", "true");

  await track.evaluate((el, scrollTo) => (el.scrollTo = scrollTo), original);
  await last.click();
  await expect.poll(() => track.evaluate((el) => el.scrollLeft / el.clientWidth)).toBeCloseTo(2);
  await expect(last).toHaveAttribute("aria-current", "true");
});

test("対象環境のスイッチャーで選んだ OS・WM・コントローラの内容だけを表示し、ページをまたいで保つ", async ({
  page,
}) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs/features/mirroring");
  const envBar = article(page).locator("[data-env-bar]");
  await expect(envBar).toBeVisible();
  // 既定（Windows）では Linux 固有の記述と WM チップが見えない
  await expect(envBar.locator('[data-env-trigger="wm"]')).toBeHidden();
  await expect(article(page).getByText(/built-in Wayland compositor/)).toBeHidden();
  await expect(article(page).getByText(/Mirror windows already open on the desktop/)).toBeVisible();

  // Linux へ切り替えると、Windows 固有の記述が隠れて Linux 記述と WM チップが現れる
  await envBar.locator('[data-env-trigger="os"]').click();
  await page.getByRole("menuitemradio", { name: "Linux" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-os", "linux");
  await expect(envBar.locator('[data-env-trigger="wm"]')).toBeVisible();
  await expect(article(page).getByText(/built-in Wayland compositor/)).toBeVisible();
  await expect(article(page).getByText(/Mirror windows already open on the desktop/)).toBeHidden();

  // WM を GNOME へ切り替えると GNOME 向けの内容だけが表示される
  await envBar.locator('[data-env-trigger="wm"]').click();
  await page.getByRole("menuitemradio", { name: "GNOME (Wayland)" }).click();
  await expect(article(page).getByText(/nyaw's GNOME extension/)).toBeVisible();

  // コントローラーを Valve Index へ切り替えて別ページへ移動しても、環境設定が保たれる
  await envBar.locator('[data-env-trigger="device"]').click();
  await page.getByRole("menuitemradio", { name: "Valve Index" }).click();
  await gotoStill(page, "/en/docs/features/dashboard");
  await expect(page.locator("html")).toHaveAttribute("data-os", "linux");
  await expect(page.locator("html")).toHaveAttribute("data-device", "index");
  await expect(article(page).getByText(/Press the left A button twice/)).toBeVisible();
  await expect(article(page).getByText(/Press the left X button twice/)).toBeHidden();
  assertNoErrors();
});

test("折りたたみを閉じ終わるときに、中身を開いた高さで見せない", async ({ page }) => {
  await gotoMoving(page, "/en/docs/features/keyboard");
  const details = article(page).locator("[data-docs-details]").first();
  const trigger = details.getByRole("button").first();
  if ((await trigger.getAttribute("aria-expanded")) !== "true") await trigger.click();
  // 開き終わると、高さの指定が外れる
  const panel = details.locator("> div").last();
  await expect(panel).toHaveAttribute("style", /^((?!height: [\d.]+px).)*$/);
  // style と hidden が変わるたびに記録する。描画の合間の一瞬も逃さない
  await panel.evaluate((el) => {
    const seen: number[] = ((window as unknown as { heights: number[] }).heights = []);
    new MutationObserver(() => seen.push(el.getBoundingClientRect().height)).observe(el, {
      attributes: true,
    });
  });
  await trigger.click();
  await expect(panel).toBeHidden();
  const heights = await page.evaluate(() => (window as unknown as { heights: number[] }).heights);
  expect(heights.length).toBeGreaterThan(2);
  // 閉じる間は縮むだけで、広がらない
  for (const [i, height] of heights.entries()) {
    if (i > 0) expect(height).toBeLessThanOrEqual(heights[i - 1]! + 0.5);
  }
  // 閉じた後も、もう一度開ける
  await trigger.click();
  await expect.poll(async () => (await panel.boundingBox())?.height ?? 0).toBeGreaterThan(20);
});

test("ドキュメントの中の移動は、本文をフェードして入れ替える", async ({ page, isMobile }) => {
  test.skip(isMobile, "目次が常に出るのは広い画面だけ");
  await gotoMoving(page, "/en/docs/installation");
  // 本文が入れ替わるか、不透明度が書き換わるたびに、見出しと本文の不透明度を記録する。描画のたびに記録すると、
  // 次の本文の描画でフレームが止まる環境では、消え終わったところを取りこぼす
  await page.evaluate(() => {
    const seen: [string, number][] = ((window as unknown as { seen: [string, number][] }).seen =
      []);
    new MutationObserver(() => {
      const el = document.querySelector("#nd-page");
      if (el) {
        seen.push([el.querySelector("h1")!.textContent!, Number(getComputedStyle(el).opacity)]);
      }
    }).observe(document.querySelector("[data-page]")!, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["style"],
    });
  });
  const before = await title(page).textContent();
  await page.locator("#docs-sidebar").getByRole("link", { name: "Usage" }).click();
  await expect(title(page)).not.toHaveText(before!);
  await expect(article(page)).toHaveCSS("opacity", "1");
  const seen = await page.evaluate(() => (window as unknown as { seen: [string, number][] }).seen);
  const old = seen.filter(([name]) => name === before).map(([, opacity]) => opacity);
  const next = seen.filter(([name]) => name !== before).map(([, opacity]) => opacity);
  // 前の本文は、消え終わってから入れ替わる
  expect(old.at(-1)).toBe(0);
  // 次の本文は、一瞬も見えないうちに現れ、だんだん濃くなる
  expect(next[0]).toBe(0);
  for (const [i, opacity] of next.entries()) {
    if (i > 0) expect(opacity).toBeGreaterThanOrEqual(next[i - 1]!);
  }

  // 移り終わる前に元のページへ戻っても、本文は消えたままにならない
  await page.locator("#docs-sidebar").getByRole("link", { name: "Installation" }).click();
  await page.waitForURL("**/docs/installation");
  await page.goBack();
  await expect(title(page)).not.toHaveText(before!);
  await expect(article(page)).toHaveCSS("opacity", "1");
});
