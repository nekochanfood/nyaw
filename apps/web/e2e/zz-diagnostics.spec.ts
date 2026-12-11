import { expect, test } from "@playwright/test";

// 一時的な計測（PR の検証用。マージ前に消す）。CPU を 4 倍遅くして、カルーセルをスワイプしたときのフレームの間隔、
// 長いタスク、ページの横のはみ出しを測り、結果を失敗のメッセージとして出す
for (const video of [true]) {
  test(`diagnostics: カルーセルのスワイプ video=${video}`, async ({
    page,
    browserName,
    isMobile,
  }) => {
    test.skip(browserName !== "chromium", "CDP を使う");
    if (!video)
      await page.addInitScript(() => {
        HTMLMediaElement.prototype.play = () => Promise.reject(new Error("stub"));
      });
    await page.goto("/ja/about");
    await expect(page.locator("#loading-screen")).toBeHidden();
    const list = page.locator("section[aria-labelledby=highlights] ul");
    await list.scrollIntoViewIfNeeded();
    await page.waitForTimeout(1500);
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });
    const box = (await list.boundingBox())!;
    const y = box.y + Math.min(box.height / 2, 200);
    const results = [];
    await cdp.send("Profiler.enable");
    await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
    await cdp.send("Profiler.start");
    for (let round = 0; round < 3; round++) {
      await page.evaluate(() => {
        const root = document.scrollingElement!;
        const d = {
          frames: [] as number[],
          long: [] as string[],
          over: 0,
          width: innerWidth,
          run: true,
        };
        Object.assign(window, { diag: d });
        const t0 = performance.now();
        new PerformanceObserver((l) => {
          for (const e of l.getEntries())
            if (d.run) d.long.push(`${Math.round(e.startTime - t0)}+${Math.round(e.duration)}`);
        }).observe({ type: "longtask" });
        const tick = (t: number) => {
          if (!d.run) return;
          d.frames.push(t);
          d.over = Math.max(d.over, root.scrollWidth - root.clientWidth);
          d.width = Math.max(d.width, innerWidth);
          requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      });
      const from = box.x + box.width * 0.7;
      const to = box.x + box.width * 0.15;
      const steps = 8;
      if (isMobile) {
        await cdp.send("Input.dispatchTouchEvent", {
          type: "touchStart",
          touchPoints: [{ x: from, y }],
        });
        for (let i = 1; i <= steps; i++) {
          await cdp.send("Input.dispatchTouchEvent", {
            type: "touchMove",
            touchPoints: [{ x: from + ((to - from) * i) / steps, y }],
          });
        }
        await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        await page.mouse.move(from, y);
        await page.mouse.down();
        await page.mouse.move(to, y, { steps });
        await page.mouse.up();
      }
      await page.waitForTimeout(1500);
      const d = await page.evaluate(() => {
        const d = (
          window as unknown as {
            diag: { frames: number[]; long: string[]; over: number; width: number; run: boolean };
          }
        ).diag;
        d.run = false;
        const gaps = d.frames.slice(1).map((t, i) => t - d.frames[i]);
        return {
          frames: d.frames.length,
          over33: gaps.filter((g) => g > 34).length,
          maxGap: Math.round(Math.max(...gaps)),
          long: d.long,
          over: d.over,
          width: d.width,
        };
      });
      results.push(d);
    }
    const { profile } = (await cdp.send("Profiler.stop")) as unknown as {
      profile: {
        nodes: {
          id: number;
          callFrame: { functionName: string; url: string; lineNumber: number };
          children?: number[];
        }[];
        samples: number[];
        timeDeltas: number[];
      };
    };
    const byId = new Map(profile.nodes.map((n) => [n.id, n]));
    const parent = new Map<number, number>();
    for (const n of profile.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
    const self = new Map<string, number>();
    const total = new Map<string, number>();
    const name = (id: number) => {
      const f = byId.get(id)!.callFrame;
      return `${f.functionName || "(anon)"}@${f.url.split("/").pop()?.split("?")[0]}:${f.lineNumber}`;
    };
    profile.samples.forEach((id, i) => {
      const dt = (profile.timeDeltas[i + 1] ?? 0) / 1000;
      self.set(name(id), (self.get(name(id)) ?? 0) + dt);
      const seen = new Set<string>();
      for (let n: number | undefined = id; n !== undefined; n = parent.get(n)) {
        const k = name(n);
        if (seen.has(k)) continue;
        seen.add(k);
        total.set(k, (total.get(k) ?? 0) + dt);
      }
    });
    const top = (m: Map<string, number>) =>
      [...m]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 25)
        .map(([k, v]) => `${Math.round(v)} ${k}`);
    const selected = await page
      .locator("section[aria-labelledby=highlights] [aria-live] h3")
      .last()
      .textContent();
    expect(
      JSON.stringify({ video, isMobile, selected, results, self: top(self), total: top(total) }),
    ).toBe("diagnostics");
  });
}
