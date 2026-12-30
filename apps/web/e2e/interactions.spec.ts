import { expect, test } from "@playwright/test";

import { fixFrameTime, gotoStill, waitForShown, watchErrors } from "./helpers";

test("メニューで言語を替え、cookie に残し、メニューは開いたままにする", async ({
  page,
  context,
}) => {
  await gotoStill(page, "/en/about?ref=release%2Fnotes&source=docs#details");
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Change language" }).click();
  const japanese = dialog.getByRole("button", { name: "日本語" });
  await japanese.click();
  await expect(page).toHaveURL(/\/ja\/about\?ref=release%2Fnotes&source=docs#details$/);
  await expect(page.locator("html")).toHaveAttribute("lang", "ja");
  await expect(dialog).toBeVisible();
  await expect(japanese).toHaveAttribute("aria-pressed", "true");
  const cookie = (await context.cookies()).find((c) => c.name === "locale");
  expect(cookie?.value).toBe("ja");
});

test("ネストしたメニューは同じパネルに留まり、一覧の先頭の「戻る」で親の一覧に戻る", async ({
  page,
}) => {
  await gotoStill(page, "/en");
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  const panel = page.locator("[data-menu-panel]");
  await panel.evaluate((el) => {
    (window as unknown as { menuPanel: Element }).menuPanel = el;
  });
  await expect(dialog.getByRole("link", { name: "Home" })).toHaveCSS("opacity", "1");

  await dialog.getByRole("button", { name: "Change language" }).click();
  const back = dialog.getByRole("button", { name: "Back", exact: true });
  await expect(back).toBeVisible();
  await expect(back.locator("svg")).toHaveCount(1);
  await expect(dialog.getByRole("link", { name: "Home" })).toHaveCount(0);
  await expect(panel).toHaveCount(1);
  expect(
    await page.evaluate(
      () =>
        document.querySelector("[data-menu-panel]") ===
        (window as unknown as { menuPanel: Element }).menuPanel,
    ),
  ).toBe(true);

  const tops = await dialog
    .locator("[data-menu-screen] button")
    .evaluateAll((els) => els.map((el) => el.getBoundingClientRect().top));
  expect(tops[0]).toBe(Math.min(...tops));

  await back.click();
  await expect(dialog.getByRole("link", { name: "Home" })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Back", exact: true })).toHaveCount(0);

  await dialog.getByRole("button", { name: "Change language" }).click();
  await dialog.getByRole("button", { name: "日本語" }).click();
  await dialog.getByRole("button", { name: "戻る", exact: true }).click();
  await expect(dialog.getByRole("link", { name: "ホーム" })).toHaveCSS("opacity", "1");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await page.getByRole("button", { name: "メニューを開く" }).click();
  await expect(dialog.getByRole("link", { name: "ホーム" })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "戻る", exact: true })).toHaveCount(0);
});

test("動きがあるとき、ネストしたメニューは面を開いたまま横にスライドする", async ({ page }) => {
  await page.goto("/en/about", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("link", { name: "About" })).toHaveCSS("opacity", "1");
  await expect(page.locator("[data-menu-panel]")).toHaveCSS("overflow-y", "auto");

  await fixFrameTime(page, 16);
  await page.evaluate(() => {
    const panel = document.querySelector<HTMLElement>("[data-menu-panel]")!;
    const stack = panel.querySelector<HTMLElement>("[data-menu-stack]")!;
    const log = {
      xs: [] as number[],
      width: stack.clientWidth,
      panel,
    };
    Object.assign(window, { slideLog: log });
    const record = () => {
      const screen = stack.querySelector<HTMLElement>('[data-menu-screen="language"]');
      if (!screen) return;
      const transform = screen.style.transform;
      const x = transform ? new DOMMatrixReadOnly(transform).m41 : 0;
      log.xs.push(x);
    };
    record();
    new MutationObserver(record).observe(stack, {
      subtree: true,
      attributes: true,
      attributeFilter: ["style"],
    });
  });
  await dialog.getByRole("button", { name: "Change language" }).click();
  await expect(dialog.getByRole("button", { name: "Back", exact: true })).toBeVisible();
  await expect
    .poll(() => page.locator('[data-menu-screen="language"]').evaluate((el) => el.style.transform))
    .toBe("");
  const result = await page.evaluate(() => {
    const log = (window as unknown as { slideLog: { xs: number[]; width: number; panel: Element } })
      .slideLog;
    return {
      xs: log.xs,
      width: log.width,
      samePanel: document.querySelector("[data-menu-panel]") === log.panel,
    };
  });
  expect(result.samePanel).toBe(true);
  expect(result.xs[0]).toBeGreaterThan(result.width * 0.8);
  expect(result.xs.some((x) => x > 0 && x < result.width * 0.8)).toBe(true);
});

test("ネストした一覧からメニューの外を押して閉じるとき、画面を入れ替えず中身も消える", async ({
  page,
}) => {
  await page.goto("/en/about", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  await expect(page.locator("[data-menu-panel]")).toHaveCSS("overflow-y", "auto");
  await dialog.getByRole("button", { name: "Change language" }).click();
  await expect(dialog.getByRole("button", { name: "Back", exact: true })).toBeVisible();
  await expect
    .poll(() => page.locator('[data-menu-screen="language"]').evaluate((el) => el.style.transform))
    .toBe("");

  await page.evaluate(() => {
    const panel = document.querySelector<HTMLElement>("[data-menu-panel]")!;
    const stack = panel.querySelector<HTMLElement>("[data-menu-stack]")!;
    const log = { screens: new Set<string>(), maxHeightShift: 0, height: stack.offsetHeight };
    Object.assign(window, { closeLog: log });
    const record = () => {
      if (!stack.isConnected) return;
      for (const el of panel.querySelectorAll("[data-menu-screen]")) {
        log.screens.add(el.getAttribute("data-menu-screen")!);
      }
      log.maxHeightShift = Math.max(
        log.maxHeightShift,
        Math.abs(stack.getBoundingClientRect().height - log.height),
      );
    };
    new MutationObserver(record).observe(panel, {
      subtree: true,
      childList: true,
      attributes: true,
    });
  });
  const box = (await page.locator("[data-menu-panel]").boundingBox())!;
  await page.mouse.click(box.x + box.width / 2, box.y + box.height + 50);
  await expect(dialog.getByRole("button", { name: "日本語" })).toHaveCSS("opacity", "0");
  await expect(dialog).toHaveCount(0);
  const seen = await page.evaluate(() => {
    const log = (
      window as unknown as { closeLog: { screens: Set<string>; maxHeightShift: number } }
    ).closeLog;
    return { screens: [...log.screens], maxHeightShift: log.maxHeightShift };
  });
  expect(seen.screens).toEqual(["language"]);
  expect(seen.maxHeightShift).toBeLessThan(1);

  await page.getByRole("button", { name: "Open menu" }).click();
  await expect(dialog.getByRole("link", { name: "Home" })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Back", exact: true })).toHaveCount(0);
});

test("狭い画面のメニューからページへ移り、メニューは閉じる", async ({ page, isMobile }) => {
  test.skip(!isMobile, "メニューのボタンは狭い画面だけに出る");
  await gotoStill(page, "/en");
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("link", { name: "Download" }).click();
  await expect(page).toHaveURL(/\/en\/download$/);
  await expect(dialog).toHaveCount(0);
});

test("メニューのボタンを押すと、面がボタンの大きさから中身の大きさまで広がる", async ({ page }) => {
  await gotoStill(page, "/en");
  const trigger = page.getByRole("button", { name: "Open menu" });
  const button = await trigger.boundingBox();
  await trigger.click();
  const panel = page.locator("[data-menu-panel]");
  await expect(panel.getByRole("link", { name: "Donate" })).toBeVisible();
  await expect
    .poll(async () => (await panel.boundingBox())?.width ?? 0)
    .toBeGreaterThan(button!.width * 3);
  await expect.poll(async () => (await panel.boundingBox())?.height ?? 0).toBeGreaterThan(200);
});

test("メニューと、フッターから、寄付のページへ移る", async ({ page }) => {
  await gotoStill(page, "/en");
  await page.getByRole("button", { name: "Open menu" }).click();
  await page.getByRole("dialog").getByRole("link", { name: "Donate" }).click();
  await expect(page).toHaveURL(/\/en\/donate$/);
  await waitForShown(page, "/donate");
  await gotoStill(page, "/en");
  await page.getByRole("contentinfo").getByRole("link", { name: "Donate" }).click();
  await expect(page).toHaveURL(/\/en\/donate$/);
});

test("動きがあるときも、読み込み画面、ページの入れ替えの順に進み、最後はページが見える", async ({
  page,
}) => {
  const assertNoErrors = watchErrors(page);
  await page.goto("/en");
  // イントロを通しで待つ。描画の遅い環境（ヘッドレスの WebKit）では、並列で流すと標準の期限を超える
  await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  // フェードの途中で、空を含むページ全体が縦に動かないことを確認する
  const entrance = await page.evaluateHandle(() => {
    const offsets: number[] = [];
    const bubbles = document.querySelector("[data-card] > .bubbles")!;
    const logo = document.querySelector<HTMLElement>("[data-landing-logo]")!;
    const state = { parallel: false, escaped: false, repainted: false };
    const observer = new MutationObserver(() => {
      const sky = document.querySelector<HTMLElement>(".download-sky");
      if (!sky && bubbles.hasAttribute("data-bubbles-out")) {
        const opacity = Number(logo.style.opacity);
        const moving = bubbles.querySelector(".bubble")!.getAnimations().length > 0;
        if (moving && opacity > 0 && opacity < 1) state.parallel = true;
        return;
      }
      const el = document.querySelector<HTMLElement>('[data-page="/download"]');
      if (!el || !(Number(el.style.opacity) > 0 && Number(el.style.opacity) < 1)) return;
      const transform = getComputedStyle(el).transform;
      offsets.push(transform === "none" ? 0 : new DOMMatrixReadOnly(transform).m42);
      if (sky?.hasAttribute("data-tint")) state.repainted = true;
    });
    observer.observe(logo, { attributeFilter: ["style"] });
    bubbles.addEventListener("transitionend", (event) => {
      if (
        (event as TransitionEvent).propertyName === "transform" &&
        !document.querySelector(".download-sky")
      )
        state.escaped = true;
    });
    observer.observe(document.querySelector("[data-page]")!, {
      attributes: true,
      attributeFilter: ["style"],
    });
    return { offsets, state, observer };
  });
  // フッターのリンクはどの幅でも出る
  await page.getByRole("contentinfo").getByRole("link", { name: "Download" }).click();
  await expect(page).toHaveURL(/\/en\/download$/);
  await waitForShown(page, "/download");
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  const { offsets, state } = await entrance.evaluate(({ offsets, state, observer }) => {
    observer.disconnect();
    return { offsets, state };
  });
  expect(state.parallel).toBe(true);
  expect(state.escaped).toBe(true);
  expect(state.repainted).toBe(false);
  await expect(page.locator(".download-sky")).toHaveCSS("mask-image", "none");
  await expect(page.locator("[data-card] > .bubbles")).toHaveCount(0);
  expect(offsets.length).toBeGreaterThan(0);
  expect(Math.max(...offsets.map(Math.abs))).toBeLessThan(0.01);
  await expect(page.locator("[data-arrive]").last()).toHaveCSS("opacity", "1");
  await expect(page.locator("[data-building]").last()).toHaveCSS(
    "transform",
    "matrix(1, 0, 0, 1, 0, 0)",
  );
  assertNoErrors();
});

test("ダウンロードへの退出中に選んだ寄付ページに留まる", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.route("**/_serverFn/**", (route) =>
    route.fulfill({ json: { result: { os: "windows", releases: null } } }),
  );
  await page.goto("/en", { waitUntil: "domcontentloaded" });
  await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  const logo = await page.locator("[data-landing-logo]").elementHandle();
  const footer = page.getByRole("contentinfo");
  await footer.getByRole("link", { name: "Download" }).dispatchEvent("click");
  await expect(page.locator(".bubbles[data-bubbles-out]")).toBeAttached();
  await footer.getByRole("link", { name: "Donate" }).dispatchEvent("click");
  await waitForShown(page, "/donate");

  // ロゴの退出が終わり、先に押したリンクの処理が再開できるところまで待つ
  await expect.poll(() => logo.evaluate((el) => el.style.opacity)).toBe("0");
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  );
  await expect(page).toHaveURL(/\/en\/donate$/);
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
});

for (const duringExit of [false, true]) {
  test(`ダウンロードへの${duringExit ? "退出中" : "読み込み中"}に言語を替えるとトップを復元する`, async ({
    page,
    isMobile,
  }) => {
    test.skip(isMobile, "言語メニューの操作はデスクトップで確かめる");
    await page.emulateMedia({ reducedMotion: "no-preference" });
    let releaseRequest!: () => void;
    const response = new Promise<void>((resolve) => {
      releaseRequest = resolve;
    });
    if (duringExit) releaseRequest();
    await page.route("**/_serverFn/**", async (route) => {
      await response;
      await route.fulfill({ json: { result: { os: "windows", releases: null } } });
    });

    await page.goto("/en", { waitUntil: "domcontentloaded" });
    await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
    await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
    const bottom = page.locator("[data-landing-bottom]");
    const logo = page.locator("[data-landing-logo]");
    const bubbles = page.locator("[data-card] > .bubbles");
    await page
      .getByRole("contentinfo")
      .getByRole("link", { name: "Download" })
      .dispatchEvent("click");
    try {
      if (duringExit) await expect(bubbles).toHaveAttribute("data-bubbles-out", "");
      else await expect(bottom).toHaveCSS("opacity", "0");
      await page.getByRole("button", { name: "Open menu" }).dispatchEvent("click");
      await page
        .getByRole("dialog")
        .getByRole("button", { name: "Change language" })
        .dispatchEvent("click");
      await page.getByRole("dialog").getByRole("button", { name: "日本語" }).dispatchEvent("click");
      await expect(page).toHaveURL(/\/ja$/);
    } finally {
      releaseRequest();
    }
    await expect(bottom).toHaveCSS("opacity", "1");
    await expect(logo).toHaveCSS("opacity", "1");
    await expect(bubbles).not.toHaveAttribute("data-bubbles-out");
    await expect(page).toHaveURL(/\/ja$/);
  });
}

// 開発サーバーでは動くのに、ビルド後のサイトでは時間が0に近くなって一瞬で切り替わる不具合を検出する
test("動きがあるときは、メニューのベールが途中の濃さを経て出入りする", async ({ page }) => {
  await page.goto("/en/about", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  const veil = "[data-menu-veil]";
  // 操作（ポインターを押す、キー）の時刻と、そのあとに出入りする要素へ書かれた不透明度を記録する
  await page.evaluate((selector) => {
    const fade = { start: 0, writes: [] as { t: number; opacity: number }[] };
    Object.assign(window, { fade });
    const begin = () => {
      fade.start = performance.now();
      fade.writes.length = 0;
    };
    document.addEventListener("pointerdown", begin, true);
    document.addEventListener("keydown", begin, true);
    new MutationObserver((records) => {
      for (const { target } of records) {
        if (!(target instanceof HTMLElement) || !target.matches(selector)) continue;
        fade.writes.push({ t: performance.now(), opacity: Number(target.style.opacity || 1) });
      }
    }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["style"] });
  }, veil);
  // 途中の濃さが書かれたか、最後の書き込みが操作の 100ms 後より遅ければ、フェードしたとみなす。描画が止まる負荷の高い
  // 環境では途中の値が飛ばされることがあるが、そのとき書き込みは遅れるだけなので、一瞬で切り替わる不具合とは区別できる
  const faded = () =>
    page.evaluate(() => {
      const { fade } = window as unknown as {
        fade: { start: number; writes: { t: number; opacity: number }[] };
      };
      const last = fade.writes.at(-1);
      return (
        fade.writes.some((w) => w.opacity > 0 && w.opacity < 1) ||
        (last !== undefined && last.t - fade.start >= 100)
      );
    });

  await page.getByRole("button", { name: "Open menu" }).click();
  await expect.poll(faded).toBe(true);
  // 入場が終わってから、退場も確認する（Escape で記録が開始し直される）
  await expect(page.locator(veil)).toHaveCSS("opacity", "1");
  await page.keyboard.press("Escape");
  await expect.poll(faded).toBe(true);
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("メニューの面が広がり始めるまでボタンを隠さない", async ({ page }) => {
  await page.goto("/en/about", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  const trigger = page.locator("[data-menu-trigger]");
  await page.evaluate(() => {
    const button = document.querySelector<HTMLElement>("[data-menu-trigger]")!;
    const width = button.offsetWidth;
    let grown = false;
    const observer = new MutationObserver(() => {
      if (button.style.opacity !== "0") {
        const panel = document.querySelector<HTMLElement>("[data-menu-panel]");
        // コンテナは初めから大きいため、クリッピングの中心にあるアイコンで見えている幅を計測する
        const icon = panel?.querySelector("[data-menu-icon]");
        if (panel && icon) {
          const rect = icon.getBoundingClientRect();
          const visibleWidth = rect.left + rect.right - 2 * panel.getBoundingClientRect().left;
          if (visibleWidth > width + 0.5) grown = true;
        }
        return;
      }
      observer.disconnect();
      button.setAttribute("data-panel-grown", String(grown));
    });
    observer.observe(document.body, {
      subtree: true,
      attributes: true,
      attributeFilter: ["style"],
    });
  });
  await trigger.click();
  await expect(trigger).toHaveAttribute("data-panel-grown", "true");
});

test("動きがあるときに言語を替えても、メニューのリンクは見える", async ({ page }) => {
  await page.goto("/en", { waitUntil: "domcontentloaded" });
  await page.locator("html[data-header-ready]").waitFor({ state: "attached" });
  await page.getByRole("button", { name: "Open menu" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Change language" }).click();
  await dialog.getByRole("button", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja$/);
  await dialog.getByRole("button", { name: "戻る", exact: true }).click();
  await expect(dialog.getByRole("link", { name: "概要" })).toHaveCSS("opacity", "1");
});

// About ページのパネルは、画面サイズによらず同じ比率でロゴを表示し、収まった後は円を回さない（再描画し続けない）
for (const from of ["直接開いた", "ランディングページから移った"]) {
  test(`${from} About ページのパネルは、ロゴの比率をそろえ、丸を止める`, async ({ page }) => {
    const strips: string[] = [];
    page.on("request", (request) => {
      if (request.url().includes("/motion/")) strips.push(new URL(request.url()).pathname);
    });
    // Windows の WebKit は、動画のあるページで load イベントを出さない
    if (from === "直接開いた") await page.goto("/en/about", { waitUntil: "domcontentloaded" });
    else {
      await page.goto("/en");
      await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
      await page.locator("#main").getByRole("link", { name: "What is nyaw?" }).click();
    }
    const layer = page.locator("section .bubble-layer");
    const state = () =>
      layer.evaluate((el) => {
        const face = el.closest("[data-brand]")!;
        const logo = face.lastElementChild!;
        return {
          spin: el.getAnimations()[0]?.playState,
          ratio: logo.getBoundingClientRect().width / face.getBoundingClientRect().width,
        };
      });
    await expect.poll(async () => (await state()).spin, { timeout: 15_000 }).toBe("paused");
    expect((await state()).ratio).toBeCloseTo(0.4, 2);
    // 最初の画面の下の説明は、舞台の動きが終わったら操作がなくても出る
    await expect(page.locator("#highlights")).toBeAttached();
    // トランジション用の画像は事前に用意したものを使い、再読み込みしない
    expect(strips.toSorted()).toEqual([
      "/scene/light-en/motion/dashboard-trimmed.webp",
      "/scene/light-en/motion/nav-bar.webp",
    ]);
    // 再生し終えた画像のピクセルデータは解放する
    const pixels = () =>
      page
        .locator("section canvas")
        .evaluateAll((all) => all.map((el) => (el as HTMLCanvasElement).width));
    await expect.poll(pixels).toEqual([0, 0]);

    // CSS の回転アニメーションが再生成されても、停止したままになる
    await layer.evaluate((el: HTMLElement) => {
      el.style.animationName = "none";
      el.getAnimations();
      el.style.removeProperty("animation-name");
    });
    await expect.poll(async () => (await state()).spin).toBe("paused");
  });
}

test("サポートの段落のボタンは、狭い画面では文章の下に、広い画面では文章の左に置く", async ({
  page,
  isMobile,
}) => {
  await gotoStill(page, "/en/about");
  const section = page.locator("section[aria-labelledby=support]");
  await expect(section.locator("p").last()).toBeVisible();
  await expect(section.getByRole("link")).toBeVisible();
  // 文章とボタンは同じ時点で計測する。フォントや画像の読み込みで上の段落の高さが変わると、別々に計測した2つの位置がずれる。
  const { text, button } = await section.evaluate((el) => {
    const box = (e: Element) => {
      const r = e.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height };
    };
    const paragraphs = el.querySelectorAll("p");
    return { text: box(paragraphs[paragraphs.length - 1]!), button: box(el.querySelector("a")!) };
  });
  if (isMobile) expect(button.y).toBeGreaterThanOrEqual(text.y + text.height);
  else expect(button.x + button.width).toBeLessThan(text.x);
});
