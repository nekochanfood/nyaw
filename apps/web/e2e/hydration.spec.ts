import { expect, test } from "@playwright/test";

import { gotoStill } from "./helpers";

test("外部スクリプトを待たずにハイドレーションを待つ", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let requested = false;
  await page.route("**/__stalled_script__.js", async (route) => {
    requested = true;
    await held;
    await route.fulfill({ contentType: "application/javascript", body: "" });
  });
  await page.route("**/ja/docs/e2e-components", async (route) => {
    const response = await route.fetch();
    const html = (await response.text()).replace(
      "<head>",
      '<head><script async src="/__stalled_script__.js"></script>',
    );
    await route.fulfill({ response, body: html });
  });

  let timer: ReturnType<typeof setTimeout> | undefined;
  const navigation = gotoStill(page, "/ja/docs/e2e-components");
  try {
    await expect.poll(() => requested).toBe(true);
    await Promise.race([
      navigation,
      new Promise<never>(
        (_, reject) => (timer = setTimeout(() => reject(new Error("hydration timed out")), 15_000)),
      ),
    ]);
    await expect(page.locator("html")).toHaveAttribute("data-hydrated", "");
  } finally {
    clearTimeout(timer);
    release();
    await navigation.catch(() => {});
  }
});
