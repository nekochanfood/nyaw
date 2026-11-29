import { expect, type Page, test } from "@playwright/test";

import { gotoStill, watchErrors } from "./helpers";

const article = (page: Page) => page.locator("#nd-page");
const title = (page: Page) => article(page).getByRole("heading", { level: 1 });

/** ページの一覧。広い画面は左の目次、狭い画面はボタンで開く目次 */
async function openPageList(page: Page, isMobile: boolean, button = "Open page list") {
  if (!isMobile) return page.locator("#nd-sidebar");
  await page.getByRole("button", { name: button }).click();
  const drawer = page.locator("#nd-sidebar-mobile");
  await expect(drawer).toBeVisible();
  return drawer;
}

/** 閉じているカテゴリを開く */
async function openCategory(list: ReturnType<Page["locator"]>, name: string) {
  const category = list.getByRole("button", { name });
  if ((await category.getAttribute("aria-expanded")) !== "true") await category.click();
  await expect(category).toHaveAttribute("aria-expanded", "true");
}

/** 開いた目次は、スクロールしていても画面の上端から下端までを覆い、ヘッダーより手前に出る */
async function expectDrawerCoversViewport(page: Page) {
  const drawer = page.locator("#nd-sidebar-mobile");
  const height = page.viewportSize()!.height;
  // 横からの入場が終わるまで待つ
  await expect
    .poll(async () => {
      const box = await drawer.boundingBox();
      return box && [Math.round(box.y), Math.round(box.height), Math.round(box.x + box.width)];
    })
    .toEqual([0, height, page.viewportSize()!.width]);
  // ヘッダーの高さにある点で、いちばん手前の要素が目次の中にある
  const onTop = await drawer.evaluate((el) => {
    const box = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(box.right - 16, 32));
  });
  expect(onTop).toBe(true);
}

for (const [path, heading] of [
  ["/en/docs", "Introduction"],
  ["/ja/docs", "はじめに"],
  ["/en/docs/building", "Build from source"],
  ["/ja/docs/installation", "インストール"],
  ["/en/docs/updates", "Updates and autostart"],
] as const) {
  test(`${path} がエラーなく開く`, async ({ page }) => {
    const assertNoErrors = watchErrors(page);
    await gotoStill(page, path);
    await expect(page.locator("html")).toHaveAttribute("lang", path.slice(1, 3));
    await expect(title(page)).toHaveText(heading);
    await expect(page.getByRole("banner").first()).toBeVisible();
    await expect(page.getByRole("contentinfo")).toBeVisible();
    // 本文の <main> は 1 つだけ（サイトの枠と fumadocs-ui で重ねない）
    await expect(page.locator("main")).toHaveCount(1);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBe(0);
    assertNoErrors();
  });
}

test("サーバーが描画した本文は、ハイドレーションの間も消えない", async ({ page }) => {
  // 本文が出たあとで消えたら印を付ける
  await page.addInitScript(() => {
    let shown = false;
    new MutationObserver(() => {
      const visible = !!document.querySelector("#nd-page")?.getClientRects().length;
      if (shown && !visible) document.documentElement.dataset.blanked = "";
      shown ||= visible;
    }).observe(document, { subtree: true, childList: true, attributes: true });
  });
  // 本文のファイルの読み込みが遅い回線を模す
  await page.route(/\/assets\/building-[\w-]+\.js$/, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    await route.continue();
  });
  await gotoStill(page, "/en/docs/building");
  await expect(title(page)).toHaveText("Build from source");
  await expect(page.locator("html")).not.toHaveAttribute("data-blanked");
});

test("言語のないパスと jp のパスは、言語のパスへ転送する", async ({ request }) => {
  for (const [from, to] of [
    ["/docs", "/ja/docs"],
    ["/jp/docs", "/ja/docs"],
    ["/jp/docs/installation", "/ja/docs/installation"],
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
    "nyaw をダウンロードして、Windows か Linux にインストールします。",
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
  await gotoStill(page, "/ja/docs/building");
  await expect(article(page).getByRole("button", { name: "コードをコピー" }).first()).toBeVisible();
  await expect(page.getByText("次のページ")).toHaveCount(0);
  await expect(page.getByText("前のページ")).toHaveCount(0);
  if (isMobile) {
    await expect(page.getByRole("button", { name: "ページの一覧を開く" })).toBeVisible();
  } else {
    await expect(page.getByText("このページの内容")).toBeVisible();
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
  if (isMobile) await expect(page.locator("#nd-sidebar-mobile")).toBeHidden();
  assertNoErrors();
});

test("言語を替えると、同じページの訳を出す", async ({ page, isMobile }) => {
  test.skip(isMobile, "言語メニューの操作はデスクトップで確かめる");
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs/installation");
  await page.getByRole("button", { name: "Change language" }).click();
  await page.getByRole("menuitemradio", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja\/docs\/installation$/);
  await expect(title(page)).toHaveText("インストール");
  await expect(page.locator("#nd-sidebar").getByRole("link", { name: "はじめに" })).toBeVisible();
  assertNoErrors();
});

test("ヘッダーかメニューから、ドキュメントを開ける", async ({ page, isMobile }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en");
  if (isMobile) {
    await page.getByRole("button", { name: "Open menu" }).click();
    await page.getByRole("dialog").getByRole("link", { name: "Docs" }).click();
  } else {
    await page.getByRole("banner").getByRole("link", { name: "Docs" }).click();
  }
  await expect(page).toHaveURL(/\/en\/docs$/);
  await expect(title(page)).toHaveText("Introduction");
  assertNoErrors();
});

test("色はサイトのテーマに従う", async ({ page }) => {
  await gotoStill(page, "/en/docs/building");
  const colours = () =>
    page.evaluate(() => {
      const style = (selector: string) => getComputedStyle(document.querySelector(selector)!);
      return {
        body: style("body").backgroundColor,
        card: style("#nd-docs-layout").color,
        code: style("#nd-page .shiki code span").color,
        callout: style("#nd-page [data-callout]").backgroundColor,
      };
    });
  const light = await colours();
  // body は面を持たず、帯の色（html の背景）が見える
  expect(light.body).toBe("rgba(0, 0, 0, 0)");
  expect(light.callout).not.toBe("rgba(0, 0, 0, 0)");
  // 本文の色は Catppuccin Latte の Text
  expect(light.card).toBe("rgb(76, 79, 105)");
  await page.getByRole("button", { name: "Toggle theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  const dark = await colours();
  // 本文の色は Catppuccin Frappé の Text。コードと Callout の色も切り替わる
  expect(dark.card).toBe("rgb(198, 208, 245)");
  expect(dark.code).not.toBe(light.code);
  expect(dark.callout).not.toBe(light.callout);
});

test("左の目次はカテゴリに分け、折りたためる", async ({ page, isMobile }) => {
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en/docs");
  let list = await openPageList(page, isMobile);
  const development = list.getByRole("button", { name: "Development" });
  // 「Setup」は最初から開き、「Development」は閉じている
  await expect(list.getByRole("link", { name: "Installation" })).toBeVisible();
  await expect(development).toHaveAttribute("aria-expanded", "false");
  await expect(list.getByRole("link", { name: "Build from source" })).toBeHidden();
  await development.click();
  await expect(list.getByRole("link", { name: "Build from source" })).toBeVisible();
  await development.click();
  await expect(list.getByRole("link", { name: "Build from source" })).toBeHidden();
  // 閉じているカテゴリのページを開くと、そのカテゴリは開く
  await gotoStill(page, "/en/docs/building");
  list = await openPageList(page, isMobile);
  await expect(list.getByRole("link", { name: "Build from source" })).toBeVisible();
  assertNoErrors();
});

test("左の目次に、題名のリンクを置かない", async ({ page, isMobile }) => {
  await gotoStill(page, "/ja/docs/installation");
  const list = await openPageList(page, isMobile, "ページの一覧を開く");
  await expect(list.getByRole("link", { name: "はじめに" })).toBeVisible();
  await expect(
    page.locator("#nd-docs-layout").getByRole("link", { name: "ドキュメント" }),
  ).toHaveCount(
    // 下のフッターのリンクは、本文の領域の外にある
    0,
  );
});

test("左の目次の項目には、アイコンを付ける", async ({ page, isMobile }) => {
  await gotoStill(page, "/ja/docs");
  const list = await openPageList(page, isMobile, "ページの一覧を開く");
  await openCategory(list, "開発");
  for (const [role, name] of [
    ["link", "はじめに"],
    ["button", "導入と更新"],
    ["link", "インストール"],
    ["link", "アップデートと自動起動"],
    ["button", "開発"],
    ["link", "ソースからのビルド"],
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

test("左の目次は、帯と本文の中間の色の面にする", async ({ page, isMobile }) => {
  await gotoStill(page, "/en/docs");
  const list = await openPageList(page, isMobile);
  // Catppuccin の Mantle（ライトは Latte、ダークは Frappé）
  await expect(list).toHaveCSS("background-color", "rgb(230, 233, 239)");
  await page.evaluate(() => (document.documentElement.dataset.theme = "dark"));
  await expect(list).toHaveCSS("background-color", "rgb(41, 44, 60)");
});

test("右の見出しの一覧は、読み進めた位置まで点と線を塗る", async ({ page, isMobile }) => {
  test.skip(isMobile, "右の一覧は広い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/building");
  const toc = page.locator("#nd-toc");
  const lit = toc.locator("li[data-lit]");
  const current = toc.locator('[aria-current="location"]');
  const firstLine = toc.locator("li [data-segment]").first();
  await expect(toc.locator("li")).toHaveCount(4);
  // ページの先頭では、どの見出しも読んでいない
  await expect(lit).toHaveCount(0);
  await expect(current).toHaveCount(0);
  await expect(firstLine).toHaveCSS("clip-path", "inset(0px 0px 100%)");

  const scrollToHeading = (id: string, top: number) =>
    page.evaluate(
      ([id, top]) => {
        const heading = document.getElementById(id as string)!;
        window.scrollTo(0, scrollY + heading.getBoundingClientRect().top - (top as number));
      },
      [id, top] as const,
    );
  // 2 つめの見出しが読む位置を過ぎたら、そこまでの 2 つを塗り、間の線を引ききる
  await scrollToHeading("packages-for-linux", 100);
  await expect(current).toHaveText("Packages for Linux");
  await expect(lit).toHaveCount(2);
  await expect(firstLine).toHaveCSS("clip-path", "inset(0px 0px 0%)");

  // 本文の末尾が画面に入れば、下のフッターを送りきる前に、最後の見出しまで塗る
  const left = await page.evaluate(() => {
    const body = document.querySelector("#nd-page .prose")!.getBoundingClientRect();
    window.scrollTo(0, scrollY + body.bottom - innerHeight + 1);
    return document.documentElement.scrollHeight - innerHeight - scrollY;
  });
  expect(left).toBeGreaterThan(200);
  await expect(current).toHaveText("Choose a runtime");
  await expect(lit).toHaveCount(4);
  assertNoErrors();
});

test("右の見出しの一覧の項目を押すと、その見出しまで塗る", async ({ page, isMobile }) => {
  test.skip(isMobile, "右の一覧は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await page.goto("/en/docs/building");
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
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
  await gotoStill(page, "/en/docs/building");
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

test("左右の列は、ページの末尾まで画面に留まる", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1440, height: 700 });
  await gotoStill(page, "/en/docs/building");
  const box = async (selector: string) => (await page.locator(selector).boundingBox())!;
  const columns = isMobile ? ["#nd-subnav"] : ["#nd-sidebar", "#nd-toc"];
  for (const position of [0.5, 1]) {
    await page.evaluate(
      (position) => window.scrollTo(0, document.documentElement.scrollHeight * position),
      position,
    );
    for (const selector of columns) {
      // ヘッダー（上辺の帯）の下に留まる
      await expect.poll(async () => Math.round((await box(selector)).y), selector).toBe(64);
    }
  }
  if (!isMobile) {
    for (const selector of columns) {
      await expect(page.locator(selector).getByRole("link").first()).toBeInViewport();
    }
    // 本文の領域より下は切り取られ、フッターに重ならない。フッターの位置で手前にあるのはフッターになる
    const footerOnTop = await page.getByRole("contentinfo").evaluate((footer) => {
      const box = footer.getBoundingClientRect();
      return [32, box.width - 32].every((x) =>
        footer.contains(document.elementFromPoint(box.x + x, box.y + 24)),
      );
    });
    expect(footerOnTop).toBe(true);
  }
});

test("左右の列は、スクロールの途中で揺れない", async ({ page, isMobile }) => {
  test.skip(isMobile, "左右の列は広い画面だけに出る");
  await page.setViewportSize({ width: 1440, height: 700 });
  await page.goto("/en/docs/building");
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  // 描画のたびに列の位置と大きさを記録しながら、末尾までスクロールする
  await page.evaluate(() => {
    const seen = new Set<string>();
    (window as unknown as { seen: Set<string> }).seen = seen;
    const record = () => {
      seen.add(
        ["#nd-sidebar", "#nd-toc"]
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
  expect(seen).toEqual(["64:624 64:624"]);
});

test("フッターは、ほかのページと同じく本文のカードの下に置く", async ({ page }) => {
  await gotoStill(page, "/en/docs/building");
  const layout = (await page.locator("#nd-docs-layout").boundingBox())!;
  const footer = (await page.getByRole("contentinfo").boundingBox())!;
  expect(footer.y).toBeGreaterThanOrEqual(layout.y + layout.height - 1);
  // 本文の列ではなく、カードの幅いっぱいに置く
  expect(footer.width).toBeGreaterThanOrEqual(layout.width - 1);
});

test("目次と本文の余白は、サイトの本文の左右の余白にそろう", async ({ page, isMobile }) => {
  test.skip(isMobile, "3 つの列が並ぶのは広い画面だけ");
  await page.setViewportSize({ width: 1440, height: 800 });
  await gotoStill(page, "/en/docs/building");
  const box = async (selector: string) => (await page.locator(selector).first().boundingBox())!;
  const [card, logo, sidebarIcon, sidebarText, title, tocTitle] = await Promise.all(
    [
      "#nd-docs-layout",
      "header [data-logo]",
      '#nd-sidebar [role="presentation"] a svg',
      "#nd-sidebar .fd-page-tree-item-name",
      "#nd-page > :first-child",
      "#toc-title",
    ].map(box),
  );
  // 目次の項目の左端は、ヘッダーのロゴと同じく、カードの端から --content-pad-x（2rem）
  expect(Math.abs(sidebarIcon!.x - card!.x - 32)).toBeLessThanOrEqual(1);
  expect(Math.abs(logo!.x - sidebarIcon!.x)).toBeLessThanOrEqual(1);
  // 本文の 1 行目（パンくずか題名）と右の見出しの一覧は、カードの上端から --docs-pad-top（5rem）の同じ高さで始まる
  for (const first of [title, tocTitle]) {
    expect(Math.abs(first!.y - card!.y - 80)).toBeLessThanOrEqual(2);
  }
  // 左の目次の 1 行目は、左右の余白と同じ高さから始まる
  expect(Math.abs(sidebarText!.y - card!.y - 32)).toBeLessThanOrEqual(2);
  // 見出しの一覧が本文の上の帯になる幅でも、題名の位置は変えない
  await page.setViewportSize({ width: 1024, height: 800 });
  for (const [selector, top] of [
    ["#nd-sidebar .fd-page-tree-item-name", 32],
    ["#nd-page > :first-child", 80],
  ] as const) {
    await expect
      .poll(async () => Math.abs((await box(selector)).y - (await box("#nd-docs-layout")).y - top))
      .toBeLessThanOrEqual(2);
  }
});

test("ドキュメントの部品の色は、ゆっくり変わる", async ({ page, isMobile }) => {
  await gotoStill(page, "/en/docs/building");
  const duration = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((el) => getComputedStyle(el).transitionDuration);
  // 目次の項目は、乗せた瞬間もトランジションを止めない
  const item = isMobile ? "#nd-page figure button" : "#nd-sidebar a[data-active='false']";
  await page.locator(item).first().hover();
  expect(await duration(item)).toContain("0.3s");
  expect(await duration("#nd-page [role='tab']")).toContain("0.3s");
});

test("タブの波紋は、箱の中に収まる", async ({ page }) => {
  await gotoStill(page, "/en/docs/building");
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
  await page.goto("/en/docs");
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  // ページ全体の不透明度が下がったら印を付ける
  await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>("[data-page]")!;
    new MutationObserver(() => {
      if (Number(el.style.opacity || 1) < 1) document.documentElement.dataset.faded = "";
    }).observe(el, { attributes: true, attributeFilter: ["style"] });
  });
  await openCategory(page.locator("#nd-sidebar"), "Development");
  await page.locator("#nd-sidebar").getByRole("link", { name: "Build from source" }).click();
  await expect(title(page)).toHaveText("Build from source");
  await expect(page.locator("html")).not.toHaveAttribute("data-faded");
  assertNoErrors();
});

test("動きがあるときも、ページの出入りのあとに狭い画面の目次が画面を覆う", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "ボタンで開く目次は狭い画面だけに出る");
  const assertNoErrors = watchErrors(page);
  await page.goto("/en/docs/installation");
  await expect(page.locator("#loading-screen")).toBeHidden();
  // フェードインに使う transform が残ると、目次はページを基準に置かれる
  await expect(page.locator("[data-page]")).not.toHaveAttribute("style", /transform/);
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight / 2));
  await openPageList(page, true);
  await expectDrawerCoversViewport(page);
  assertNoErrors();
});

test("見出しへのリンクは、固定した帯の下に見出しを出す", async ({ page, isMobile }) => {
  await page.goto("/en/docs/building");
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  if (isMobile) await page.locator("[data-toc-popover-trigger]").click();
  const toc = page.locator(isMobile ? "[data-toc-popover-content]" : "#nd-toc");
  await toc.getByRole("link", { name: "Build and run" }).click();
  await expect(page).toHaveURL(/#build-and-run$/);
  const heading = article(page).locator("#build-and-run");
  // 固定した帯（ヘッダー、狭い画面の見出しの帯）の下端
  const covered = await page.evaluate(() =>
    Math.max(
      ...["header", "#nd-subnav", "[data-toc-popover-trigger]"].map((selector) => {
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
