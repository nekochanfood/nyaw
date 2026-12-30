import { animate } from "animejs";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";

import { LoadingBubbles, useBubblesPage } from "@/bubbles/Bubbles";
import { enterBubbles } from "@/bubbles/intro";
import {
  adoptIntroLogo,
  type IntroLogo,
  introSlotElement,
  loadIntroLogo,
} from "@/layout/IntroLogo";
import { createGhosts } from "@/layout/introGhosts";
import { shapeTo, slide } from "@/layout/loadingTransition";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";

const LoadingContext = createContext({ done: false, intro: true, settled: false });

/** 読み込み画面が消え始めたか。ページの最初の動きは、これが true になってから始める */
export const useLoadingDone = () => useContext(LoadingContext).done;

/**
 * 読み込み画面が、画面全体から本文のカードの形へ縮み終えて消えたか（イントロのないページでは、done と同時）。
 * 角のボタンの登場は、本文の枠（外枠とカード）が収まってから始める
 */
export const useLoadingSettled = () => useContext(LoadingContext).settled;

/** イントロのロゴを再生中で、これからランディングページの配置先へ渡すか（その間、配置先は空けておく） */
export const useIntroPending = () => useContext(LoadingContext).intro;

/** 再生し終えてから、配置先の登録を待つ上限（ms） */
const SLOT_LIMIT_MS = 5000;

/**
 * 読み込み画面を進める。ランディングページ（イントロの配置先があるページ）では、HTML を読み終えた時点
 * （DOMContentLoaded）で、スピナーをフルロゴのイントロに替えて再生する。背景は最初からブランドの色で、丸のイントロは再生の途中で始まる。
 * 背景は、ロゴの再生と丸のイントロの両方が終わるまで残す。
 * 画像やフォントの読み込みは待たない。
 *
 * 両方が終わったら、再生したロゴをそのまま配置先へ滑らかに移しながら、読み込み画面を画面全体から本文カードの
 * 形へ変える（背景は透過させず、丸は動かさない）。重なると下のページと同じ見た目になるので、そのまま入れ替える。
 * ほかのページのとき、動きを減らす設定のとき、イントロを読み込めないときは、再生せずに読み込み画面をフェードアウトする
 */
export function LoadingProvider({ children }: { children: ReactNode }) {
  const [done, setDone] = useState(false);
  const [intro, setIntro] = useState(true);
  const [settled, setSettled] = useState(false);
  useEffect(() => {
    const screen = document.getElementById("loading-screen");
    let cancelled = false;
    let fading: ReturnType<typeof animate> | undefined;

    const run = async () => {
      if (!screen) {
        enterBubbles();
        setIntro(false);
        setDone(true);
        setSettled(true);
        return;
      }
      const release = () => {
        screen.setAttribute("aria-busy", "false");
        screen.style.pointerEvents = "none";
      };
      const hide = () => {
        screen.style.display = "none";
      };
      // ページの最初の動きは、読み込み画面のフェードと同時に始める（終わってからだと、一瞬だけ本文が見える）
      const plain = async () => {
        // ランディングページでロゴのイントロを出せないときは、丸のイントロだけをここで始める
        if (document.querySelector("[data-intro-static]")) enterBubbles();
        setIntro(false);
        release();
        setDone(true);
        setSettled(true);
        fading = animate(screen, {
          opacity: 0,
          duration: reducedMotion() ? 0 : duration("normal"),
          ease: "out(2)",
        });
        await fading;
        hide();
      };

      // イントロはランディングページだけで出す。配置先の登録（introSlotElement）はハイドレーション後なので、
      // この時点では HTML にある配置先の静止画で判別する
      if (reducedMotion() || !document.querySelector("[data-intro-static]")) return plain();
      let logo: IntroLogo;
      try {
        logo = await loadIntroLogo();
      } catch {
        return plain();
      }
      if (cancelled) return;
      screen.querySelector<SVGElement>(":scope > svg")?.style.setProperty("display", "none");
      screen.append(logo.node);
      await logo.play(enterBubbles);
      // イントロは、ロゴの再生と丸のイントロの両方が終わるまで
      await enterBubbles();
      if (cancelled) return;

      // 配置先は、ページのハイドレーションが終わってから登録される。React はこのハイドレーションを後回しにするため、
      // 再生より遅れることがある。ここで done を変えると、未完了なら React が先に処理する
      setDone(true);
      const target = await waitIntroSlot(() => cancelled);
      if (cancelled) return;
      // 再生中にほかのページへ遷移すると、配置先がなくなる
      if (!target) {
        await plain();
        logo.destroy();
        return;
      }

      release();
      // 背景は透かさず、ロゴが移るのと同じ動きで、読み込み画面を画面全体から本文のカードの形へ変える
      const card = document.getElementById("main")?.parentElement;
      // 下の見出しとボタンは、本文のカードの形に縮む間も見えるよう、写しを読み込み画面の上に出す（introGhosts.ts）
      const ghosts = createGhosts(screen, logo.node);
      await slide(
        logo.node,
        target,
        () => cancelled,
        (k, elapsed) => {
          if (card) shapeTo(screen, card, k);
          ghosts?.update(elapsed);
        },
      );
      // 再生中にほかのページへ遷移して戻ったときは、丸が再実行を待っている
      enterBubbles();
      // 配置先へ移したロゴが描画されるまでの1フレームは、ロゴが消える。移す間は、同じ位置のクローンを読み込み画面に残し、
      // 下で本物が描画されてから画面を消す。クローンも、描画されてから本物と入れ替える
      const cover = logo.node.cloneNode(true) as HTMLElement;
      screen.append(cover);
      await frames(2);
      if (!adoptIntroLogo(logo)) logo.destroy();
      await frames(2);
      // 写し（introGhosts.ts）は、画面を消すのと同じフレームで外す。先に外すと、見出しとボタンが消える
      if (cancelled) ghosts?.destroy();
      else ghosts?.finish();
      hide();
      cover.remove();
      setIntro(false);
      setSettled(true);
    };

    const start = () => void run();
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", start, { once: true });
    } else {
      start();
    }
    return () => {
      cancelled = true;
      document.removeEventListener("DOMContentLoaded", start);
      fading?.cancel();
    };
  }, []);
  return (
    <LoadingContext.Provider value={{ done, intro, settled }}>{children}</LoadingContext.Provider>
  );
}

/** 画面を count 回更新するまで待つ */
async function frames(count: number) {
  for (let i = 0; i < count; i++) await new Promise(requestAnimationFrame);
}

/**
 * ランディングページの配置先が登録されるのを待って返す。ほかのページにいるとき（HTML に配置先の静止画がない）と、
 * SLOT_LIMIT_MS を超えたときは null
 */
function waitIntroSlot(cancelled: () => boolean) {
  const begin = performance.now();
  return new Promise<HTMLElement | null>((resolve) => {
    const tick = () => {
      const slot = introSlotElement();
      const landing = document.querySelector("[data-intro-static]");
      if (slot || !landing || cancelled() || performance.now() - begin >= SLOT_LIMIT_MS) {
        resolve(slot);
      } else {
        requestAnimationFrame(tick);
      }
    };
    tick();
  });
}

/*
  CSS を読み込む前から描画できるよう、読み込み画面の見た目はここに直接記述する。読み込み画面は外枠と同じく黒で固定し、
  ランディングページだけは最初からブランドの色（styles.css の [data-brand] と --brand-card。スピナーのリングは --neutral-border-subtle）にする。
  背景色は外枠の黒（#000000）、スピナーのリングの背景色はそれより一段明るい色（メニューボタンと同じ #282828）にし、アクセントカラーだけは
  styles.css の役割（--accent）があればそれを、まだなら標準の値を直接使う。
  スピナーの指定は直下の SVG に限る（読み込み画面に置くイントロの SVG に当てると回転してしまう）。
*/
const STYLE = `
#loading-screen{position:fixed;inset:0;z-index:100;display:flex;align-items:center;justify-content:center;background-color:#000000}
#loading-screen[data-brand]{background-color:#eff1f5}
#loading-screen>svg circle{stroke:#282828}
#loading-screen[data-brand]>svg circle{stroke:#ccd0da}
#loading-screen>svg circle+circle{stroke:var(--accent,oklch(0.5558 0.1622 252.19))}
#loading-screen[data-brand]>svg circle+circle{stroke:#7287fd}
#loading-screen>svg{animation:loading-spin .8s linear infinite}
@keyframes loading-spin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion:reduce){#loading-screen>svg{animation-duration:2.4s}}
#loading-screen .sr-only{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap}
`;

/** アクセスした直後に、ページの上に重ねる読み込み画面。ランディングページでは、読み込みを終えると中央でフルロゴのイントロを再生する */
export function LoadingScreen() {
  const landing = useBubblesPage();
  return (
    <>
      <style>{STYLE}</style>
      {/* JavaScript が動かない環境では消す処理が動かないので、最初から出さない */}
      <noscript>
        <style>
          {"#loading-screen{display:none}[data-intro-static]{visibility:visible!important}"}
        </style>
      </noscript>
      <output id="loading-screen" aria-busy="true" data-brand={landing ? "" : undefined}>
        <svg aria-hidden width="48" height="48" viewBox="0 0 50 50">
          <circle cx="25" cy="25" r="20" fill="none" strokeWidth="6" />
          <circle
            cx="25"
            cy="25"
            r="20"
            fill="none"
            strokeWidth="6"
            strokeLinecap="round"
            strokeDasharray="31.4 94.2"
            transform="rotate(-90 25 25)"
          />
        </svg>
        <LoadingBubbles />
        <span className="sr-only">Loading / 読み込み中</span>
      </output>
    </>
  );
}
