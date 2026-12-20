import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { enterBubbles } from "@/bubbles/intro";
import { BUBBLES_FROM, finishBrand, sweepBrand, WIPE_FROM, WIPE_TO } from "@/layout/brandWipe";
import { bakedIntro } from "./bakedIntro";
import { Logo } from "@/layout/Logo";
import { reducedMotion } from "@/motion/reducedMotion";
import { cx } from "@/ui/variants";

/*
  フルロゴのイントロ（assets/animations/logo-full）。最初に開いたときは読み込み画面の中央で再生し、ランディングページでは
  再生した DOM をそのままページのロゴの置き場所（IntroLogoSlot）へ移して使い続ける。この流れは Loading.tsx が進める。
  別のページからランディングページへ移ってきたときは、置き場所が自分でイントロを再生する。
*/

/** フルロゴの viewBox の大きさ（assets/logos の SVG） */
const VIEW_BOX = { w: 352.49, h: 150.19 };
/** Lottie の合成の四辺にある余白（assets/animations/logo-full/build.mjs の MARGIN） */
const MARGIN = 24;

/**
 * イントロのロゴの大きさ。読み込み画面とランディングページの置き場所で同じにし、移るときに大きさが変わらないようにする。
 * ページの主役として見える大きさにしつつ、狭い画面では幅の 72% に収める
 */
export const introLogoClass = "relative aspect-[352.49/150.19] w-[min(34rem,72vw)]";

/** 再生の準備ができたイントロのロゴ */
export interface IntroLogo {
  /** ロゴの外形の大きさの箱（introLogoClass）。合成の余白の分は、中で外側へはみ出す */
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
  // 合成は、ロゴの外形の四辺に余白を足した大きさ。余白の分だけ外側へ広げ、ロゴの外形を箱に合わせる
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
  // lottie-web は既定で、画面の更新ごとに小数のフレームでも描き直す。Lottie は 60fps なので、90Hz や 120Hz の画面（Android に多い）では
  // 同じ絵を描き直すだけになり、SVG の更新が無駄に増えてフレームレートが落ちる。整数のフレームだけを描く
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
  // lottie-web は SVG に translate3d を付けて、独立した描画の層にする。外側の要素の位置が変わると、この層が端数のピクセル位置で
  // 描き直され、箱の端に古い画素が残る。層を分けず、外側の要素と一緒に描かせる
  const svg = stage.querySelector("svg")!;
  svg.style.transform = "none";
  const baked = wipe ? bakedIntro(stage, svg) : undefined;
  if (wipe) stage.style.visibility = "hidden";
  // 代わりに、ロゴの外形の箱（node）を独立した層にする。層を分けないと、再生中に毎フレーム塗り替わる背景（brandWipe.ts）や丸と
  // 同じ層にロゴの SVG が描かれ、塗り替えのたびに SVG ごと描き直される。Android ではこの描き直しが間に合わず、ロゴが点滅して
  // フレームレートが落ちる。箱ごと動かすので、SVG の層だけが端数の位置にずれることはない。置き場所へ渡すときに外れる（IntroLogoSlot）
  node.style.willChange = "transform";
  return {
    node,
    get playing() {
      return !anim.isPaused || !("introReady" in node.dataset);
    },
    play: (onSweep) =>
      new Promise((resolve) => {
        // 塗り替え中は単色版を時計にする。カラー版の SVG は見えるコマで連番がない場合だけ進める。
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

/** ランディングページの置き場所。イントロを受け取れるのは、今表示している 1 つだけ */
let slot: ((logo: IntroLogo) => void) | null = null;
let slotHost: HTMLElement | null = null;

/** 今のページにイントロの置き場所があれば、その要素（ロゴの外形の箱）を返す */
export const introSlotElement = () => slotHost;

/** 置き場所に今あるイントロのロゴ。置き場所が外れるときに片付ける。持ち出されたら（takeIntroLogo）片付けない */
let placed: IntroLogo | null = null;

/**
 * 置き場所のイントロのロゴを、再生中のまま持ち出す（About ページのパネルへ移す。about/handoff.ts）。持ち出したロゴは、
 * 持ち出した側が置き直して片付ける
 */
export function takeIntroLogo() {
  // 完成形はパネルの静止画で描く。耳やしっぽが動いている間は DOM ごと引き継ぐ。
  if (!placed?.playing) return null;
  const logo = placed;
  placed = null;
  return logo;
}

/** 置き場所へイントロのロゴを渡す。置き場所がなければ false を返す */
export function adoptIntroLogo(logo: IntroLogo) {
  if (!slot) return false;
  slot(logo);
  return true;
}

/**
 * ランディングページのロゴの置き場所。イントロを受け取ったらそれを、受け取っていなければ静止画のロゴを出す。
 * - `pending` の間（最初に開いたときで、読み込み画面のイントロがこれから渡される）は、静止画も出さずに場所だけを取っておく。
 * - 別のページから移ってきたとき（置いた時点で `pending` でない）は、自分でイントロを読み込み、ページが見え始めたら再生する。
 *   読み込む間は場所だけを取っておき、動きを減らす設定のときと、読み込めないときは静止画を出す。
 */
export function IntroLogoSlot({ pending }: { pending: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const [adopted, setAdopted] = useState<IntroLogo | null>(null);
  // 今入れ物にあるイントロ。置き場所が外れるときに片付ける
  const current = useRef<IntroLogo | null>(null);
  // サーバーと、最初に開いたときのハイドレーションでは pending が true なので、どちらでも false になり食い違わない
  const [selfPlay] = useState(() => !pending && !reducedMotion());
  const [failed, setFailed] = useState(false);

  // 入れ物のイントロを logo に替える。箱の大きさは置き場所が決めるので、ロゴの中身だけを置き場所の箱いっぱいに広げる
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
      // 持ち出されていなければ片付ける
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
