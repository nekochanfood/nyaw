import { animate, eases } from "animejs";

import { keepBubbles } from "@/bubbles/intro";
import { loadScene, type Scene } from "@/about/scene";
import { type IntroLogo, takeIntroLogo } from "@/layout/IntroLogo";
import { currentTheme } from "@/theme";

/*
  ランディングページから About ページへ移るときの受け渡し。ランディングページの本文のカード（ロゴと丸）を、About ページで
  ダッシュボードに付いたパネルへ変える（DashboardStage）。ランディングページを出るときに、下の見出しとボタンを下へ
  フェードし、その間にカードの位置と大きさ、丸の回り具合を測り、移った先の舞台（scene）を読み込んでおく。About ページは
  これを受け取り、カードと同じ見た目のパネルを同じ位置から動かし始める
*/

/** 推移の全体の緩急 */
export const ease = eases.inOutCirc;
/** 下の見出しとボタンが下へフェードする時間（ms） */
export const OUT_MS = 400;
/** カードがパネルへ変わる時間（ms）。OUT_MS と合わせて 1〜2 秒に収める */
export const MORPH_MS = 1200;

export interface Handoff {
  /** 本文のカードの画面上の位置と大きさ */
  card: DOMRect;
  /** 動きを測った時刻（performance.now()） */
  at: number;
  /** 丸の常時の回転の進み（ms、Animation.currentTime）と、回転の向き */
  spin: { time: number; ccw: boolean } | null;
  /**
   * 丸ごとの、イントロで動いている途中のトランジション（並びは丸の順）。パネルの丸に同じ動きを同じ進みで掛け、
   * 途中から続ける
   */
  flights: Flight[][];
  /** 再生中のまま持ち出したロゴ。置き場所にまだなかったときは null（パネルには静止画を出す） */
  logo: IntroLogo | null;
  /** ランディングページのロゴの幅（px）。パネルのロゴはこの大きさから動き出す */
  logoWidth: number | undefined;
  scene: Scene;
}

export interface Flight {
  keyframes: Keyframe[];
  timing: EffectTiming;
  /** 測った時点（Handoff の at）の進み（ms） */
  time: number;
}

let pending: Handoff | null = null;

/** About ページが受け取る。描き直しで何度呼んでもよい */
export const peekHandoff = () => pending;
export const clearHandoff = () => {
  pending = null;
};

/** ランディングページを出る。下の見出しとボタンを下へフェードし、受け渡しを用意する */
export async function handOffLanding(locale: string) {
  const bottom = document.querySelector<HTMLElement>("[data-landing-bottom]");
  const card = document.querySelector<HTMLElement>("[data-card]");
  const [scene] = await Promise.all([
    loadScene(currentTheme(), locale).catch(() => null),
    bottom && animate(bottom, { opacity: 0, y: 32, duration: OUT_MS, ease }),
  ]);
  if (!card || !scene) return;
  const spin = card.querySelector(".bubble-layer")?.getAnimations()[0];
  // 丸のイントロの途中の状態は、パネルの丸が引き継ぐ
  keepBubbles();
  pending = {
    card: card.getBoundingClientRect(),
    at: performance.now(),
    spin: spin
      ? { time: Number(spin.currentTime), ccw: "bubblesCcw" in document.documentElement.dataset }
      : null,
    flights: [...card.querySelectorAll(".bubble")].map((bubble) =>
      bubble.getAnimations().flatMap(({ effect, currentTime }) =>
        effect instanceof KeyframeEffect
          ? [
              {
                keyframes: effect.getKeyframes(),
                timing: effect.getTiming(),
                time: Number(currentTime),
              },
            ]
          : [],
      ),
    ),
    logo: takeIntroLogo(),
    logoWidth: card.querySelector<HTMLElement>("[data-intro-static]")?.offsetWidth,
    scene,
  };
}

/**
 * パネルの丸（face の中）を、ランディングページで測った所から、測ってからの時間だけ進めて続ける。常時の回転は進みと向きを
 * 合わせ（つなぎ目で丸が飛ばないように）、イントロの途中の丸には同じ動きを掛ける
 */
export function resume(face: Element, { at, spin, flights }: Handoff) {
  const elapsed = performance.now() - at;
  const layer = face.querySelector<HTMLElement>(".bubble-layer");
  if (layer && spin) {
    layer.style.animationDirection = spin.ccw ? "reverse" : "normal";
    const animation = layer.getAnimations()[0];
    if (animation) animation.currentTime = spin.time + elapsed;
  }
  face.querySelectorAll(".bubble").forEach((bubble, i) => {
    for (const { keyframes, timing, time } of flights[i] ?? []) {
      bubble.animate(keyframes, timing).currentTime = time + elapsed;
    }
  });
}
