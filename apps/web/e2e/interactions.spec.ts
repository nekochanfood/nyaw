import { expect, test } from "@playwright/test";

import { gotoStill, waitForShown, watchErrors } from "./helpers";

test("テーマの切り替えを保存し、読み込み直しても保つ", async ({ page }) => {
  // フォントの配信は fonts.spec.ts で確かめる。ここではテーマの保存だけを検査する
  await page.route("https://use.typekit.net/*.js", (route) =>
    route.fulfill({ contentType: "application/javascript", body: "" }),
  );
  const assertNoErrors = watchErrors(page);
  await gotoStill(page, "/en");
  const html = page.locator("html");
  await page.getByRole("button", { name: "Toggle theme" }).click();
  await expect(html).toHaveAttribute("data-theme", "dark");
  // 切り替える瞬間だけ付く、トランジションを止める印は残らない
  await expect(html).not.toHaveAttribute("data-theme-switching");
  expect(await page.evaluate(() => localStorage.getItem("nyaw-theme"))).toBe("dark");
  await page.reload();
  await expect(html).toHaveAttribute("data-theme", "dark");
  assertNoErrors();
});

test("言語メニューで言語を替え、cookie に残し、メニューは閉じる", async ({
  page,
  context,
  isMobile,
}) => {
  test.skip(isMobile, "言語メニューの操作はデスクトップで確かめる");
  await gotoStill(page, "/en/about?ref=release%2Fnotes&source=docs#details");
  await page.getByRole("button", { name: "Change language" }).click();
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await page.getByRole("menuitemradio", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja\/about\?ref=release%2Fnotes&source=docs#details$/);
  await expect(page.locator("html")).toHaveAttribute("lang", "ja");
  // 退場の動きのために引き止めたポップアップが、終わったあとに外れる
  await expect(menu).toHaveCount(0);
  const cookie = (await context.cookies()).find((c) => c.name === "locale");
  expect(cookie?.value).toBe("ja");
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

test("ヘッダーかメニューと、フッターから、サポートのページへ移る", async ({ page, isMobile }) => {
  await gotoStill(page, "/en");
  if (isMobile) await page.getByRole("button", { name: "Open menu" }).click();
  const nav = isMobile ? page.getByRole("dialog") : page.getByRole("banner");
  await nav.getByRole("link", { name: "Support" }).click();
  await expect(page).toHaveURL(/\/en\/support$/);
  await waitForShown(page, "/support");
  await gotoStill(page, "/en");
  await page.getByRole("contentinfo").getByRole("link", { name: "Support" }).click();
  await expect(page).toHaveURL(/\/en\/support$/);
});

test("ヘッダーは、開いているページと、その上位のページのリンクに点を出す", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "ナビゲーションのリンクはデスクトップの幅だけに出る");
  const nav = page.getByRole("banner").getByRole("navigation");
  // 点が中央の下にあるリンクの名前。点が消えているときは null
  const dotted = () =>
    nav.evaluate((el) => {
      const dot = el.querySelector("[data-nav-dot][data-visible]")?.getBoundingClientRect();
      if (!dot) return null;
      const center = (r: DOMRect) => r.left + r.width / 2;
      return [...el.querySelectorAll("a")].find(
        (a) => Math.abs(center(a.getBoundingClientRect()) - center(dot)) < 1,
      )?.textContent;
    });
  await gotoStill(page, "/en");
  await expect.poll(dotted).toBe(null);
  await nav.getByRole("link", { name: "Download" }).click();
  await expect.poll(dotted).toBe("Download");
  await waitForShown(page, "/download");
  // ドキュメントの配下のページ
  await gotoStill(page, "/en/docs/installation");
  await expect.poll(dotted).toBe("Docs");
});

test("動きがあるときは、ヘッダーの点が伸びて次のリンクへ移る", async ({ page, isMobile }) => {
  test.skip(isMobile, "ナビゲーションのリンクはデスクトップの幅だけに出る");
  await page.goto("/en/about");
  await expect(page.locator("#loading-screen")).toBeHidden();
  const nav = page.getByRole("banner").getByRole("navigation");
  const dot = nav.locator("[data-nav-dot]");
  await expect(dot).toHaveCSS("opacity", "1");
  // 点の幅の最大値を、要素の属性に残す
  await dot.evaluate((el) => {
    new MutationObserver(() => {
      const width = parseFloat((el as HTMLElement).style.width);
      if (width > Number(el.getAttribute("data-max") ?? 0)) el.setAttribute("data-max", `${width}`);
    }).observe(el, { attributeFilter: ["style"] });
  });
  await nav.getByRole("link", { name: "Support" }).click();
  // 点はページが出ていってから動くので、伸びたことを先に待つ
  const max = async () => Number(await dot.getAttribute("data-max"));
  await expect.poll(max).toBeGreaterThan(8);
  await expect(dot).toHaveCSS("width", "4px");
  expect(await max()).toBeLessThanOrEqual(24.1);
});

test("動きがあるときも、読み込み画面、ページの入れ替えの順に進み、最後はページが見える", async ({
  page,
}) => {
  const assertNoErrors = watchErrors(page);
  await page.goto("/en");
  // イントロを通しで待つ。描画の遅い環境（ヘッドレスの WebKit）では、並列で流すと標準の期限を超える
  await expect(page.locator("#loading-screen")).toBeHidden({ timeout: 20_000 });
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  // フェードの途中で、空を含むページ全体が縦に動かないことを確かめる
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
      if (sky?.hasAttribute("data-reveal")) state.repainted = true;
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

test("ダウンロードへの退出中に選んだサポートページに留まる", async ({ page }) => {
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
  await footer.getByRole("link", { name: "Support" }).dispatchEvent("click");
  await waitForShown(page, "/support");

  // ロゴの退出が終わり、先に押したリンクの処理が再開できるところまで待つ
  await expect.poll(() => logo.evaluate((el) => el.style.opacity)).toBe("0");
  await page.evaluate(
    () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
  );
  await expect(page).toHaveURL(/\/en\/support$/);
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
      await page.getByRole("button", { name: "Change language" }).dispatchEvent("click");
      await page.getByRole("menuitemradio", { name: "日本語" }).dispatchEvent("click");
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

// 開発サーバーでは動くのに、ビルドしたサイトでは時間が 0 に近くなって一瞬で切り替わる、という不具合を拾う
test("動きがあるときは、メニューが途中の濃さを経て出入りする", async ({ page, isMobile }) => {
  await page.goto("/en/about");
  await expect(page.locator("#loading-screen")).toBeHidden();
  // 狭い画面は全画面のメニュー、広い画面は言語のドロップダウンで確かめる
  const role = isMobile ? "dialog" : "menu";
  // 操作（ポインターを押す、キー）の時刻と、そのあとに出入りする要素へ書かれた不透明度を記録する
  await page.evaluate((selector) => {
    const fade = { start: 0, writes: [] as { t: number; opacity: number }[] };
    Object.assign(window, { fade });
    const begin = () => {
      fade.start = performance.now();
      fade.writes.length = 0;
    };
    // メニューはクリックの前の pointerdown で開く
    document.addEventListener("pointerdown", begin, true);
    document.addEventListener("keydown", begin, true);
    new MutationObserver((records) => {
      for (const { target } of records) {
        if (!(target instanceof HTMLElement) || !target.matches(selector)) continue;
        fade.writes.push({ t: performance.now(), opacity: Number(target.style.opacity || 1) });
      }
    }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["style"] });
  }, `[role=${role}]`);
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

  await page.getByRole("button", { name: isMobile ? "Open menu" : "Change language" }).click();
  await expect.poll(faded).toBe(true);
  // 入場が終わってから、退場も確かめる（Escape で記録が始め直される）
  await expect(page.getByRole(role)).toHaveCSS("opacity", "1");
  await page.keyboard.press("Escape");
  await expect.poll(faded).toBe(true);
  await expect(page.getByRole(role)).toHaveCount(0);
});

test("動きがあるときに言語を替えても、ヘッダーのリンクは見えたまま", async ({ page, isMobile }) => {
  test.skip(isMobile, "ナビゲーションのリンクはデスクトップの幅だけに出る");
  await page.goto("/en");
  const about = page.getByRole("banner").getByRole("link", { name: "About" });
  await expect(about).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "Change language" }).click();
  await page.getByRole("menuitemradio", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja$/);
  await expect(page.getByRole("banner").getByRole("link", { name: "概要" })).toHaveCSS(
    "opacity",
    "1",
  );
});

// About ページのパネルは、画面の大きさによらず同じ比率でロゴを映し、はまった後は丸を回さない（描き直し続けない）
for (const from of ["直接開いた", "ランディングページから移った"]) {
  test(`${from} About ページのパネルは、ロゴの比率をそろえ、丸を止める`, async ({ page }) => {
    if (from === "直接開いた") await page.goto("/en/about");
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

    // CSS の回転が作り直されても、止まったままになる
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
  // 文章とボタンは同じ時点で測る。書体や画像の読み込みで上の段落の高さが変わると、別々に測った 2 つの位置がずれる。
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
