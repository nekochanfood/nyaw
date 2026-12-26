import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { enterBubbles } from "@/bubbles/intro";
import { BUBBLES_FROM, finishBrand, sweepBrand, WIPE_FROM, WIPE_TO } from "@/layout/brandWipe";
import { bakedIntro } from "./bakedIntro";
import { Logo } from "@/layout/Logo";
import { reducedMotion } from "@/motion/reducedMotion";
import { cx } from "@/ui/variants";

/*
  フルロゴのイントロ（assets/animations/logo-full）。初回表示時は読み込み画面の中央で再生し、ランディングページでは
  再生した DOM をそのままページのロゴ配置先（IntroLogoSlot）へ移して継続利用する。この流れは Loading.tsx が制御する。
  別ページからランディングページへ遷移した場合は、配置先自身がイントロを再生する。
*/

/** フルロゴの viewBox の大きさ（assets/logos の SVG） */
const VIEW_BOX = { w: 352.49, h: 150.19 };
/** Lottie の合成の四辺にある余白（assets/animations/logo-full/build.mjs の MARGIN） */
const MARGIN = 24;

/**
 * イントロロゴのサイズ。読み込み画面とランディングページの配置先で統一し、移行時にサイズが変わらないようにする。
 * ページの主役として見える大きさにしつつ、狭い画面では幅の72%に収める
 */
export const introLogoClass = "relative aspect-[352.49/150.19] w-[min(34rem,72vw)]";

/** 再生の準備ができたイントロのロゴ */
export interface IntroLogo {
  /** ロゴの外形サイズのコンテナ（introLogoClass）。合成余白の分は内部で外側へはみ出す */
  node: HTMLDivElement;
  readonly playing: boolean;
  /**
   * イントロの区間を再生する。再生し終えたら、耳やしっぽを押すと、その部品がぴくっとするようになる
   * （押せる範囲と反応の区間は、Lottie の中にある。assets/animations/logo-full/README.md を参照）
   */
  play: (onSweep?: () => void) => Promise<void>;
  /** イントロを再生し終えた状態（完成形）にし、部品を押せるようにする */
  finish: () => void;
  destroy: () => void;
}

/** イントロを読み込み、最初のフレームで止めた状態で返す */
export async function loadIntroLogo(wipe = false): Promise<IntroLogo> {
  const [{ default: lottie }, { default: animationData }, mono] = await Promise.all([
    import("lottie-web/build/player/lottie_svg"),
    import("@assets/animations/logo-full/logo-full-light.json"),
    wipe ? import("@assets/animations/logo-full/logo-full-mono.json") : null,
  ]);
  const node = document.createElement("div");
  node.className = introLogoClass;
  node.setAttribute("role", "img");
  node.setAttribute("aria-label", "nyaw");
  // 合成はロゴ外形の四辺に余白を足したサイズ。余白の分だけ外側へ広げ、ロゴ外形をコンテナに合わせる
  const stage = document.createElement("div");
  Object.assign(stage.style, {
    position: "absolute",
    left: `${(-MARGIN / VIEW_BOX.w) * 100}%`,
    top: `${(-MARGIN / VIEW_BOX.h) * 100}%`,
    width: `${(animationData.w / VIEW_BOX.w) * 100}%`,
    height: `${(animationData.h / VIEW_BOX.h) * 100}%`,
  });
  node.append(stage);
  const anim = lottie.loadAnimation({
    container: stage,
    renderer: "svg",
    loop: false,
    autoplay: false,
    animationData,
  });
  // `lottie-web` は既定で画面更新ごとに小数フレームでも再描画する。Lottie は60fps なので、90Hz・120Hz の画面（Android に多い）では
  // 同じ画像を再描画するだけになり、SVG 更新が無駄に増えてフレームレートが落ちる。整数フレームだけを描画する
  anim.setSubframe(false);
  const outside = stage.cloneNode(false) as HTMLDivElement;
  const silhouette =
    mono &&
    lottie.loadAnimation({
      container: outside,
      renderer: "svg",
      loop: false,
      autoplay: false,
      animationData: mono.default,
    });
  if (silhouette) {
    silhouette.setSubframe(false);
    outside.querySelector("svg")?.style.setProperty("transform", "none");
    node.append(outside);
    stage.className = "brand-mask";
    outside.className = "brand-mask intro-outside";
  }
  const clearMask = () => {
    if (!outside.parentNode) return;

    outside.remove();
    stage.className = "";
    stage.style.visibility = "";
    stage.style.removeProperty("--wipe");
  };
  // 押せる範囲（class が "intro-hit <部品>" の path）を押したら、その部品の反応の区間（"twitch-<部品>"）を再生する。
  // イントロの再生中は受け付けない
  node.addEventListener("click", (e) => {
    const hit = e.target instanceof Element && e.target.closest(".intro-hit");
    if (!hit || !("introReady" in node.dataset)) return;
    anim.playSegments(segment(animationData, `twitch-${hit.classList[1]}`), true);
  });
  // `lottie-web` は SVG に translate3d を付けて独立した描画レイヤーにする。外側要素の位置が変わると、このレイヤーが端数のピクセル位置で
  // 再描画され、コンテナの端に古いピクセルが残る。レイヤーを分けず、外側要素と一緒に描画させる
  const svg = stage.querySelector("svg")!;
  svg.style.transform = "none";
  const baked = wipe ? bakedIntro(stage, svg) : undefined;
  if (wipe) stage.style.visibility = "hidden";
  // 代わりにロゴ外形のコンテナ（node）を独立したレイヤーにする。レイヤーを分けないと、再生中に毎フレーム塗り替わる背景（brandWipe.ts）や丸と
  // 同じレイヤーにロゴの SVG が描画され、塗り替えのたびに SVG ごと再描画される。Android ではこの再描画が間に合わず、ロゴが点滅して
  // フレームレートが落ちる。コンテナごと動かすため、SVG レイヤーだけが端数の位置にずれることはない。配置先へ渡すときに外れる（IntroLogoSlot）
  node.style.willChange = "transform";
  return {
    node,
    get playing() {
      return !anim.isPaused || !("introReady" in node.dataset);
    },
    play: (onSweep) =>
      new Promise((resolve) => {
        // 塗り替え中は単色版を時計にする。カラー版の SVG は可視フレームで連番がない場合だけ進める。
        const clock = silhouette ?? anim;
        let swept = false;
        let previous = -1;
        const watch = () => {
          const frame = clock.currentFrame;
          if (previous === frame) return;
          previous = frame;
          if (silhouette && frame >= WIPE_FROM) {
            stage.style.visibility = "";
            if (!baked?.draw(frame)) anim.goToAndStop(frame, true);
          }
          if (frame >= WIPE_TO) clearMask();
          sweepBrand(frame);
          if (swept || frame < BUBBLES_FROM) return;
          swept = true;
          onSweep?.();
        };
        clock.addEventListener("enterFrame", watch);
        const done = () => {
          clock.removeEventListener("enterFrame", watch);
          clock.removeEventListener("complete", done);
          if (outside.parentNode) finishBrand();
          if (silhouette) anim.goToAndStop(clock.currentFrame, true);
          baked?.close();
          clearMask();
          silhouette?.destroy();
          node.dataset.introReady = "";
          resolve();
        };
        clock.addEventListener("complete", done);
        clock.playSegments(segment(animationData, "intro"), true);
      }),
    finish: () => {
      baked?.close();
      clearMask();
      silhouette?.destroy();
      anim.goToAndStop(segment(animationData, "intro")[1], true);
      node.dataset.introReady = "";
    },
    destroy: () => {
      baked?.close();
      clearMask();
      silhouette?.destroy();
      anim.destroy();
    },
  };
}

/** Lottie のマーカーの区間を [始め, 終わり] で返す */
function segment(
  data: { markers: { tm: number; cm: string; dr: number }[] },
  name: string,
): [number, number] {
  const marker = data.markers.find((m) => m.cm === name);
  if (!marker) throw new Error(`イントロに区間 ${name} がない`);
  return [marker.tm, marker.tm + marker.dr];
}

/** ランディングページのロゴ配置先。イントロを受け取れるのは現在表示している1つだけ */
let slot: ((logo: IntroLogo) => void) | null = null;
let slotHost: HTMLElement | null = null;

/** 現在のページにイントロの配置先があれば、その要素（ロゴ外形のコンテナ）を返す */
export const introSlotElement = () => slotHost;

/** 配置先に現在あるイントロのロゴ。配置先のアンマウント時に破棄する。持ち出された場合（takeIntroLogo）は破棄しない */
let placed: IntroLogo | null = null;

/**
 * 配置先のイントロロゴを、再生中のまま持ち出す（About ページのパネルへ移す。about/handoff.ts）。持ち出したロゴは、
 * 持ち出した側が再配置して破棄する
 */
export function takeIntroLogo() {
  // 完成形はパネルの静止画で描く。耳やしっぽが動いている間は DOM ごと引き継ぐ。
  if (!placed?.playing) return null;
  const logo = placed;
  placed = null;
  return logo;
}

/** 配置先へイントロのロゴを渡す。配置先がなければ false を返す */
export function adoptIntroLogo(logo: IntroLogo) {
  if (!slot) return false;
  slot(logo);
  return true;
}

/**
 * ランディングページのロゴ配置先。イントロを受け取ったらそれを、受け取っていなければ静止画のロゴを表示する。
 * - `pending` の間（初回表示時で、読み込み画面のイントロがこれから渡される）は、静止画も出さずに領域だけを確保しておく。
 * - 別ページから遷移してきたとき（マウント時点で `pending` でない）は、自身でイントロを読み込み、ページが見え始めたら再生する。
 *   読み込む間は領域だけを確保しておき、動きを減らす設定のときと読み込めないときは静止画を表示する。
 */
export function IntroLogoSlot({ pending }: { pending: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const [adopted, setAdopted] = useState<IntroLogo | null>(null);
  // 現在コンテナにあるイントロ。配置先のアンマウント時に破棄する
  const current = useRef<IntroLogo | null>(null);
  // サーバーと、最初に開いたときのハイドレーションでは pending が true なので、どちらでも false になり食い違わない
  const [selfPlay] = useState(() => !pending && !reducedMotion());
  const [failed, setFailed] = useState(false);

  // コンテナのイントロを logo に差し替える。コンテナのサイズは配置先が決めるため、ロゴのコンテンツだけを配置先コンテナいっぱいに広げる
  const adopt = useCallback((logo: IntroLogo) => {
    logo.node.removeAttribute("style");
    logo.node.className = "absolute inset-0";
    host.current?.append(logo.node);
    current.current?.node.remove();
    current.current?.destroy();
    current.current = logo;
    placed = logo;
    setAdopted(logo);
  }, []);

  // 別のページから移ってきたときは、塗り替えを見せない。描く前に、はじめからブランドの色にする
  useLayoutEffect(() => {
    if (selfPlay) finishBrand();
  }, [selfPlay]);

  useEffect(() => {
    let cancelled = false;
    let destroyed = false;
    if (selfPlay) {
      loadIntroLogo().then(
        async (logo) => {
          if (cancelled) return logo.destroy();
          adopt(logo);
          await pageVisible(box.current);
          // 持ち出されたロゴは、移った先で再生を続ける
          if (!destroyed) await logo.play(enterBubbles);
        },
        () => {
          enterBubbles();
          setFailed(true);
        },
      );
    } else {
      slotHost = box.current;
      slot = adopt;
    }
    return () => {
      cancelled = true;
      slot = null;
      slotHost = null;
      // 持ち出されていなければ破棄する
      if (current.current === placed) {
        current.current?.destroy();
        destroyed = true;
        placed = null;
      }
      current.current = null;
    };
  }, [selfPlay, adopt]);

  const showIntro = adopted !== null;
  const waiting = pending || (selfPlay && !failed && !adopted);
  return (
    <div ref={box} className={introLogoClass}>
      <div
        data-intro-static
        className={cx("absolute inset-0", (waiting || showIntro) && "invisible")}
      >
        <Logo className="h-full w-full" />
      </div>
      {/* イントロの入れ物 */}
      <div ref={host} className="absolute inset-0" />
    </div>
  );
}

/** el を含むページ（PageTransition の [data-page]）のフェードインが始まるまで待つ */
export function pageVisible(el: HTMLElement | null) {
  const page = el?.closest<HTMLElement>("[data-page]");
  return new Promise<void>((resolve) => {
    const tick = () => {
      if (!page?.isConnected || Number(getComputedStyle(page).opacity) > 0) resolve();
      else requestAnimationFrame(tick);
    };
    tick();
  });
}
