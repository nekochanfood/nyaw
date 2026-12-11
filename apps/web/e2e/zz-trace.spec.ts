import { expect, test } from "@playwright/test";

// 一時的な計測（計測だけの PR 用。マージしない）。特徴のカルーセルをスワイプしている間の Chrome のトレースを取り、
// フレームの間隔が長かったところで、どのスレッドのどの処理に時間がかかったかを集計して、失敗のメッセージとして出す

type Ev = {
  name: string;
  cat: string;
  ph: string;
  ts: number;
  dur?: number;
  pid: number;
  tid: number;
  args?: { name?: string };
};
type Seg = { key: string; s: number; e: number };

const categories = [
  "toplevel",
  "devtools.timeline",
  "disabled-by-default-devtools.timeline",
  "disabled-by-default-devtools.timeline.frame",
  "blink.user_timing",
  "v8",
  "v8.execute",
  "blink",
  "cc",
  "gpu",
  "viz",
  "loading",
];

/** スレッドごとに、処理の入れ子をたどって「自分だけの時間」の区間に分ける */
function selfSegments(events: Ev[], threadName: (e: Ev) => string): Seg[] {
  const byThread = new Map<string, { name: string; s: number; e: number; t: string }[]>();
  const open = new Map<string, Ev[]>();
  const push = (e: Ev, s: number, end: number) => {
    const k = `${e.pid}:${e.tid}`;
    if (!byThread.has(k)) byThread.set(k, []);
    byThread.get(k)!.push({ name: e.name, s, e: end, t: threadName(e) });
  };
  for (const e of events) {
    if (e.ph === "X" && e.dur !== undefined) push(e, e.ts, e.ts + e.dur);
    else if (e.ph === "B") {
      const k = `${e.pid}:${e.tid}:${e.name}`;
      if (!open.has(k)) open.set(k, []);
      open.get(k)!.push(e);
    } else if (e.ph === "E") {
      const b = open.get(`${e.pid}:${e.tid}:${e.name}`)?.pop();
      if (b) push(b, b.ts, e.ts);
    }
  }
  const segs: Seg[] = [];
  for (const list of byThread.values()) {
    list.sort((a, b) => a.s - b.s || b.e - a.e);
    const stack: { name: string; t: string; e: number; cur: number }[] = [];
    const close = (top: { name: string; t: string; e: number; cur: number }) => {
      if (top.e > top.cur) segs.push({ key: `${top.t} | ${top.name}`, s: top.cur, e: top.e });
    };
    for (const ev of list) {
      while (stack.length && stack.at(-1)!.e <= ev.s) close(stack.pop()!);
      const top = stack.at(-1);
      const end = top ? Math.min(ev.e, top.e) : ev.e;
      if (top) {
        if (ev.s > top.cur) segs.push({ key: `${top.t} | ${top.name}`, s: top.cur, e: ev.s });
        top.cur = Math.max(top.cur, end);
      }
      stack.push({ name: ev.name, t: ev.t, e: end, cur: ev.s });
    }
    while (stack.length) close(stack.pop()!);
  }
  return segs;
}

function sumIn(segs: Seg[], a: number, b: number, n: number) {
  const m = new Map<string, number>();
  for (const s of segs) {
    const o = Math.min(s.e, b) - Math.max(s.s, a);
    if (o > 0) m.set(s.key, (m.get(s.key) ?? 0) + o);
  }
  return [...m]
    .sort((x, y) => y[1] - x[1])
    .slice(0, n)
    .map(([k, v]) => `${(v / 1000).toFixed(1)} ${k}`);
}

for (const [rate, kit] of [
  [4, true],
  [1, true],
  [4, false],
] as const) {
  test(`trace: カルーセルのスワイプ cpu=${rate}x kit=${kit}`, async ({
    page,
    browserName,
    isMobile,
  }) => {
    test.skip(browserName !== "chromium", "CDP を使う");
    test.setTimeout(120_000);
    if (!kit) await page.route(/typekit\.net/, (r) => r.abort());
    await page.goto("/ja/about");
    await expect(page.locator("#loading-screen")).toBeHidden();
    const list = page.locator("section[aria-labelledby=highlights] ul");
    await list.scrollIntoViewIfNeeded();
    await page.waitForTimeout(1500);
    const gpu = await page.evaluate(() => {
      const gl = document.createElement("canvas").getContext("webgl");
      const ext = gl?.getExtension("WEBGL_debug_renderer_info");
      return gl && ext ? String(gl.getParameter(ext.UNMASKED_RENDERER_WEBGL)) : "none";
    });
    const box = (await list.boundingBox())!;
    const y = box.y + Math.min(box.height / 2, 200);
    const cdp = await page.context().newCDPSession(page);
    if (rate > 1) await cdp.send("Emulation.setCPUThrottlingRate", { rate });
    const events: Ev[] = [];
    cdp.on("Tracing.dataCollected", (d) => {
      events.push(...(d.value as unknown as Ev[]));
    });
    await cdp.send("Tracing.start", {
      transferMode: "ReportEvents",
      traceConfig: { includedCategories: categories },
    } as never);
    for (let round = 0; round < 3; round++) {
      await page.evaluate((round) => {
        const d = { run: true };
        Object.assign(window, { diag: d });
        performance.mark(`hs${round}`);
        const tick = () => {
          if (!d.run) return;
          performance.mark("hf");
          requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }, round);
      const from = box.x + box.width * 0.7;
      const to = box.x + box.width * 0.15;
      const steps = 8;
      if (isMobile) {
        await cdp.send("Input.dispatchTouchEvent", {
          type: "touchStart",
          touchPoints: [{ x: from, y }],
        });
        for (let i = 1; i <= steps; i++)
          await cdp.send("Input.dispatchTouchEvent", {
            type: "touchMove",
            touchPoints: [{ x: from + ((to - from) * i) / steps, y }],
          });
        await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        await page.mouse.move(from, y);
        await page.mouse.down();
        await page.mouse.move(to, y, { steps });
        await page.mouse.up();
      }
      await page.waitForTimeout(1500);
      await page.evaluate((round) => {
        (window as unknown as { diag: { run: boolean } }).diag.run = false;
        performance.mark(`he${round}`);
      }, round);
    }
    const done = new Promise((r) => cdp.once("Tracing.tracingComplete", r));
    await cdp.send("Tracing.end");
    await done;

    const threads = new Map<string, string>();
    const procs = new Map<number, string>();
    for (const e of events)
      if (e.ph === "M" && e.name === "thread_name")
        threads.set(`${e.pid}:${e.tid}`, String(e.args?.name ?? "").replace(/\d+$/, ""));
      else if (e.ph === "M" && e.name === "process_name")
        procs.set(e.pid, String(e.args?.name ?? ""));
    const threadName = (e: Ev) =>
      `${(procs.get(e.pid) ?? "?").replace(/ Process$/, "")}/${threads.get(`${e.pid}:${e.tid}`) ?? e.tid}`;
    const marks = events
      .filter((e) => e.cat.includes("blink.user_timing") && /^h[sfe]\d*$/.test(e.name))
      .sort((a, b) => a.ts - b.ts);
    const segs = selfSegments(
      events.filter((e) => !e.cat.includes("blink.user_timing")),
      threadName,
    );
    const rounds = [];
    for (let round = 0; round < 3; round++) {
      const s = marks.find((m) => m.name === `hs${round}`)?.ts ?? 0;
      const e = marks.find((m) => m.name === `he${round}`)?.ts ?? 0;
      const f = marks.filter((m) => m.name === "hf" && m.ts > s && m.ts < e).map((m) => m.ts);
      const gaps = f.slice(1).map((t, i) => ({ a: f[i], b: t, g: t - f[i] }));
      const worst = [...gaps].sort((x, y) => y.g - x.g).slice(0, 2);
      rounds.push({
        frames: f.length,
        over34: gaps.filter((g) => g.g > 34_000).length,
        worst: worst.map((w) => ({
          gap: Math.round(w.g / 1000),
          at: Math.round((w.a - s) / 1000),
          top: sumIn(segs, w.a, w.b, 9),
        })),
      });
    }
    const all0 = marks.find((m) => m.name === "hs0")?.ts ?? 0;
    const all1 = marks.find((m) => m.name === "he2")?.ts ?? 0;
    expect(
      JSON.stringify({
        rate,
        kit,
        isMobile,
        gpu,
        events: events.length,
        rounds,
        total: sumIn(segs, all0, all1, 30),
      }),
    ).toBe("trace");
  });
}
