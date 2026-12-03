import { expect, test } from "@playwright/test";

import { gotoStill, watchErrors } from "./helpers";

test("テーマの切り替えを保存し、読み込み直しても保つ", async ({ page }) => {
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
  await gotoStill(page, "/en/features");
  await page.getByRole("button", { name: "Change language" }).click();
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await page.getByRole("menuitemradio", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja\/features$/);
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
  // ドキュメントの配下のページ
  await gotoStill(page, "/en/docs/installation");
  await expect.poll(dotted).toBe("Docs");
});

test("動きがあるときは、ヘッダーの点が伸びて次のリンクへ移る", async ({ page, isMobile }) => {
  test.skip(isMobile, "ナビゲーションのリンクはデスクトップの幅だけに出る");
  await page.goto("/en/features");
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
  await expect(page.locator("#loading-screen")).toBeHidden();
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  // フッターのリンクはどの幅でも出る
  await page.getByRole("contentinfo").getByRole("link", { name: "Download" }).click();
  await expect(page).toHaveURL(/\/en\/download$/);
  await expect(page.locator("[data-page]")).toHaveCSS("opacity", "1");
  assertNoErrors();
});

// 開発サーバーでは動くのに、ビルドしたサイトでは時間が 0 に近くなって一瞬で切り替わる、という不具合を拾う
test("動きがあるときは、メニューが途中の濃さを経て出入りする", async ({ page, isMobile }) => {
  await page.goto("/en/features");
  await expect(page.locator("#loading-screen")).toBeHidden();
  // CI では、ヘッダーの項目が降りてくる途中に押した回だけ印が付かずに落ちた。登場が終わってから押す
  await expect(page.locator("html")).toHaveAttribute("data-header-ready");
  // 狭い画面は全画面のメニュー、広い画面は言語のドロップダウンで確かめる
  const role = isMobile ? "dialog" : "menu";
  const html = page.locator("html");
  // 出入りする要素に、0 と 1 の間の不透明度が書かれたら <html> に印を付ける
  await page.evaluate((selector) => {
    new MutationObserver((records) => {
      for (const { target } of records) {
        if (!(target instanceof HTMLElement) || !target.matches(selector)) continue;
        const opacity = Number(target.style.opacity || 1);
        if (opacity > 0 && opacity < 1) document.documentElement.dataset.faded = "";
      }
    }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["style"] });
  }, `[role=${role}]`);

  await page.getByRole("button", { name: isMobile ? "Open menu" : "Change language" }).click();
  await expect(html).toHaveAttribute("data-faded");
  // 入場が終わってから印を外し、退場も確かめる
  await expect(page.getByRole(role)).toHaveCSS("opacity", "1");
  await html.evaluate((el) => el.removeAttribute("data-faded"));
  await page.keyboard.press("Escape");
  await expect(html).toHaveAttribute("data-faded");
  await expect(page.getByRole(role)).toHaveCount(0);
});

test("動きがあるときに言語を替えても、ヘッダーのリンクは見えたまま", async ({ page, isMobile }) => {
  test.skip(isMobile, "ナビゲーションのリンクはデスクトップの幅だけに出る");
  await page.goto("/en");
  const features = page.getByRole("banner").getByRole("link", { name: "Features" });
  await expect(features).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "Change language" }).click();
  await page.getByRole("menuitemradio", { name: "日本語" }).click();
  await expect(page).toHaveURL(/\/ja$/);
  await expect(page.getByRole("banner").getByRole("link", { name: "機能" })).toHaveCSS(
    "opacity",
    "1",
  );
});
