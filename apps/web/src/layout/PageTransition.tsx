import { useRouter, useRouterState } from "@tanstack/react-router";
import { animate, createTimeline } from "animejs";
import { type ReactNode, useLayoutEffect, useRef } from "react";
import { createPortal } from "react-dom";

import { waitForBubbles } from "@/bubbles/intro";
import { isDocsPath } from "@/docs/path";
import { handOffLanding } from "@/about/handoff";
import { stopPreparingAbout } from "@/about/prepare";
import { isLocale } from "@/i18n/config";
import { SWEEP_MS } from "@/layout/brandWipe";
import { useLoadingDone } from "@/layout/Loading";
import { reducedMotion } from "@/motion/reducedMotion";
import { waitSettled } from "@/motion/stage";
import { scrollToTop } from "@/motion/useSmoothScroll";

/** ページのフェードアウトとフェードインの時間（ms） */
const FADE_MS = 400;

/**
 * 言語を除いたパス。言語だけが違う移動は同じページとみなし、フェードしない。ドキュメントの中の移動も
 * 同じページとみなし、目次を出したまま本文だけを入れ替える
 */
const page = (pathname: string) => {
  if (isDocsPath(pathname)) return "/docs";
  const [, first, ...rest] = pathname.split("/");
  return `/${(isLocale(first) ? rest : [first, ...rest]).filter(Boolean).join("/")}`;
};

/**
 * 遷移の進み具合を示す線。画面の上端に、画面の幅いっぱいに出す。`line` は線の場所で、出入りのときに不透明度だけを変える。
 * `bar` は線の幅いっぱいの棒で、左へずらしておき、右へ送って進み具合を見せる。始めは素早く 18% まで出し、
 * そのあとは読み込みが終わるまで 85% へゆっくり近づける。終わったら端まで送り、少し置いて消す
 */
function progress(line: HTMLElement | null, bar: HTMLElement | null) {
  if (!line || !bar || reducedMotion()) return { finish: () => {} };
  const timeline = createTimeline()
    .add(line, { opacity: [0, 1], duration: 150 }, 0)
    .add(bar, { x: ["-100%", "-82%"], duration: 200, ease: "out(2)" }, 0)
    .add(bar, { x: "-15%", duration: 8000, ease: "out(1)" });
  return {
    finish: () => {
      timeline.cancel();
      createTimeline()
        .add(line, { opacity: 1, duration: 100 }, 0)
        .add(bar, { x: "0%", duration: 180, ease: "out(2)" }, 0)
        .add(line, { opacity: 0, duration: 200 }, "+=50")
        .set(bar, { x: "-100%" });
    },
  };
}

/** ロゴと同時に丸をイントロの軌道で外へ戻し、すべての丸が出るまで次のページを待たせる。 */
async function leaveLanding(el: HTMLElement) {
  const card = el.closest<HTMLElement>("[data-card]")!;
  const bubbles = card.querySelector<HTMLElement>(".bubbles");
  // 回り込みの途中でも角度が跳ばないよう、今の角度を保ったまま外へ出す（退場は回らない）
  const held = [...(bubbles?.querySelectorAll<HTMLElement>(".bubble") ?? [])];
  for (const b of held) b.style.rotate = getComputedStyle(b).rotate;
  if (bubbles) bubbles.dataset.bubblesOut = "";
  const exit = animate(el.querySelectorAll("[data-landing-logo]"), {
    opacity: { to: 0, ease: "inOutSine" },
    y: -36,
    duration: 1400,
    ease: "out(2)",
  });
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const finish = () => exit.complete();
  motion.addEventListener("change", finish);
  await Promise.all([exit, waitForBubbles()]);
  motion.removeEventListener("change", finish);
  return () => {
    exit.revert();
    bubbles?.removeAttribute("data-bubbles-out");
    for (const b of held) b.style.removeProperty("rotate");
  };
}

/**
 * ページの出入りの動き。遷移の前に今のページをフェードアウトし、次のページの描画が落ち着いてからフェードインする。
 */
export function PageTransition({ children }: { children: ReactNode }) {
  const router = useRouter();
  const loaded = useLoadingDone();
  const key = useRouterState({ select: (s) => page((s.resolvedLocation ?? s.location).pathname) });
  const ref = useRef<HTMLDivElement>(null);
  const lineRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const finishProgress = useRef(() => {});
  const previous = useRef<string | null>(null);

  // 出る: ページを替える移動（リンク、戻る・進む）を、フェードアウトが終わるまで止めておく
  useLayoutEffect(
    () =>
      router.history.block({
        enableBeforeUnload: false,
        blockerFn: async ({ currentLocation, nextLocation }) => {
          if (page(nextLocation.pathname) === page(currentLocation.pathname)) return false;
          if (page(currentLocation.pathname) === "/" && page(nextLocation.pathname) !== "/about") {
            stopPreparingAbout();
          }
          const finish = progress(lineRef.current, barRef.current).finish;
          finishProgress.current = finish;
          const el = ref.current;
          if (el && !reducedMotion()) {
            // フェードアウトと同じ時間をかけて、ページの先頭へ滑らかに戻る。次のページは先頭から始まる
            scrollToTop(FADE_MS);
            if (
              page(currentLocation.pathname) === "/" &&
              page(nextLocation.pathname) === "/download"
            ) {
              // 読み込みが遅くても、配布情報を待つ間はロゴと水玉を残す。
              const locale = nextLocation.pathname.split("/")[1];
              const bottomExit = animate(el.querySelectorAll("[data-landing-bottom]"), {
                opacity: 0,
                y: 40,
                duration: FADE_MS,
                ease: "inOutCirc",
              });
              await Promise.all([
                router
                  .preloadRoute({ to: "/$locale/download", params: { locale } })
                  .catch(() => {}),
                bottomExit,
              ]);
              const stillLeaving = () => {
                const location = router.history.location;
                return (
                  el.isConnected &&
                  location.href === currentLocation.href &&
                  location.state.__TSR_key === currentLocation.state.__TSR_key
                );
              };
              const cancel = (restoreExit?: () => void) => {
                if (el.isConnected && page(router.history.location.pathname) === "/") {
                  bottomExit.revert();
                  restoreExit?.();
                  if (finishProgress.current === finish) finish();
                }
                return true;
              };
              if (!stillLeaving()) return cancel();
              const restoreExit = reducedMotion() ? undefined : await leaveLanding(el);
              if (!stillLeaving()) return cancel(restoreExit);
              el.style.opacity = "0";
              return false;
            }
            // ランディングページから About ページへは、本文のカードを残したまま下の見出しとボタンだけを下へフェードし、
            // About ページがカードをパネルに変えて引き継ぐ（about/handoff.ts）
            if (
              page(currentLocation.pathname) === "/" &&
              page(nextLocation.pathname) === "/about"
            ) {
              const locale = nextLocation.pathname.split("/")[1];
              // 移る先のページ（three.js を含む）も、フェードの間に読み込んでおき、移ってすぐ動き出せるようにする
              const preload = { to: "/$locale/about", params: { locale } } as const;
              await Promise.all([
                handOffLanding(locale),
                router.preloadRoute(preload).catch(() => {}),
              ]);
              return false;
            }
            // 背景の丸は本文の外にあるので、本文と一緒に消す（移った先にはない）
            const bubbles = document.querySelector<HTMLElement>(".isolate .bubbles");
            if (bubbles) animate(bubbles, { opacity: 0, duration: FADE_MS, ease: "in(2)" });
            await animate(el, { opacity: 0, y: 40, duration: FADE_MS, ease: "in(2)" });
          }
          return false;
        },
      }),
    [router],
  );

  // 入る: 読み込み画面が消えたとき（最初のページ）と、ページが替わったとき
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el) return;
    const from = previous.current;
    previous.current = key;
    if (from) scrollToTop();
    if (reducedMotion()) {
      el.style.opacity = "1";
      el.style.transform = "none";
      finishProgress.current();
      return;
    }
    // About はランディングのカードを引き継いで自分で出てくる。
    if (from && el.querySelector("[data-handoff]")) {
      finishProgress.current();
      return;
    }
    // カードの色は、ダウンロードへ入るときは白からブランドの色へ、ダウンロードから出るときはブランドの色から白へ切り替える。
    // ランディングとの間は、カードの色が同じなので切り替えない。
    const tint =
      key === "/download" && from !== "/"
        ? "white"
        : from === "/download" && key !== "/"
          ? "brand"
          : null;
    const card = tint ? el.closest<HTMLElement>("[data-card]") : null;
    if (card) card.dataset.tint = tint!;
    const clearTint = () => {
      if (!card) return;
      delete card.dataset.tint;
      card.style.removeProperty("transition");
    };
    el.style.opacity = "0";
    const abort = new AbortController();
    let anim: ReturnType<typeof createTimeline> | undefined;
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    const finish = () => anim?.complete();
    motion.addEventListener("change", finish);
    void waitSettled(router, abort.signal).then(() => {
      finishProgress.current();
      anim = createTimeline({ autoplay: false, onComplete: clearTint });
      if (card) {
        // 入るときは、ランディングのロゴと同じ時間と緩急（circInOut と同じ曲線）で切り替える。出るときは、次のページの出入りと同じ時間で
        card.style.transition =
          tint === "white"
            ? `background-color ${SWEEP_MS}ms cubic-bezier(0.85, 0, 0.15, 1)`
            : `background-color ${FADE_MS}ms ease-out`;
        delete card.dataset.tint;
      }
      // 色が切り替わり始めたところで街と本文を入れる。ページ全体は縦に動かさない。
      anim.add(
        el,
        {
          opacity: [0, 1],
          y: [key === "/download" ? 0 : 40, 0],
          duration: FADE_MS,
          ease: "out(2)",
        },
        tint === "white" ? SWEEP_MS * 0.5 : 0,
      );
      if (motion.matches) anim.complete();
      else anim.play();
    });
    return () => {
      motion.removeEventListener("change", finish);
      abort.abort();
      anim?.cancel();
      clearTint();
    };
  }, [key, loaded, router]);

  return (
    <>
      {/*
        線の場所。左へずらした棒や先端の光は画面の外へはみ出すので、横は線の場所で切る。本文のカードは重なりを分ける（isolate）ので、
        中に置くと帯の下に隠れる。body の直下に出す（読み込み画面が消えるまでは出さない。サーバーでは描けない）
      */}
      {loaded &&
        createPortal(
          <div
            ref={lineRef}
            aria-hidden
            className="pointer-events-none fixed inset-x-0 top-0 z-(--layer-progress) h-0.5 overflow-x-clip opacity-0"
          >
            <div
              ref={barRef}
              className="relative h-full w-full rounded-full bg-progress text-progress"
              style={{ transform: "translateX(-100%)" }}
            >
              {/* 先端の光。線の色のぼかした帯を、棒の右端に重ねる */}
              <span className="absolute top-1/2 -right-4 h-3 w-32 -translate-y-1/2 rounded-full bg-[linear-gradient(90deg,transparent_0%,currentColor_82%,transparent_100%)] opacity-80 blur-[4px]" />
            </div>
          </div>,
          document.body,
        )}
      {/* data-page の値は表示しているページ（移る先のコードを読み込んだ後に変わる）。E2E テストが待つ */}
      <div ref={ref} data-page={key} className="flex grow flex-col">
        {children}
      </div>
    </>
  );
}
