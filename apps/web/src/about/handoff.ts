import { animate, eases } from "animejs";

import { keepBubbles } from "@/bubbles/intro";
import { loadScene, type Scene } from "@/about/scene";
import { type IntroLogo, takeIntroLogo } from "@/layout/IntroLogo";

/*
  ランディングページから About ページへ遷移する際のハンドオフ処理。ランディングページの本文カード（ロゴと円）を、
  About ページでダッシュボード上のパネルへ変形させる（`DashboardStage`）。ランディングページ離脱時に下部の見出しとボタンを
  下方向へフェードアウトし、その間にカードの位置・サイズと円の回転状態を計測して遷移先のシーン（`scene`）を事前読み込みする。
  About ページはこれを受け取り、カードと同一見た目のパネルを同じ位置からアニメーション開始する
*/

/** 遷移全体のイージング */
export const ease = eases.inOutCirc;
/** 下部の見出しとボタンが下方向へフェードアウトする時間（ms） */
export const OUT_MS = 400;
/** カードがパネルへ変形する時間（ms）。`OUT_MS` と合わせて1〜2秒に収める */
export const MORPH_MS = 1200;

export interface Handoff {
  /** 本文カードの画面上の位置とサイズ */
  card: DOMRect;
  /** アニメーション状態を計測した時刻（`performance.now()`） */
  at: number;
  /** 円の常時回転の経過時間（ms、`Animation.currentTime`）と回転方向 */
  spin: { time: number; ccw: boolean } | null;
  /**
   * 円ごとのイントロ再生中トランジション一覧（円要素の順）。パネル側の円へ同一アニメーションを同じ経過時間で適用し、
   * 途中から継続する
   */
  flights: Flight[][];
  /** 再生中のまま移設するロゴ。再生済みまたは未配置の場合は `null`（パネルには静止画を表示する） */
  logo: IntroLogo | null;
  /** ランディングページのロゴ幅（px）。パネル側のロゴはこのサイズからアニメーションを開始する */
  logoWidth: number | undefined;
  scene: Scene;
}

export interface Flight {
  keyframes: Keyframe[];
  timing: EffectTiming;
  /** 計測時点（`Handoff.at`）における経過時間（ms） */
  time: number;
}

let pending: Handoff | null = null;

/** About ページ側がハンドオフ状態を参照する。再描画で複数回呼んでも安全 */
export const peekHandoff = () => pending;
export const clearHandoff = () => {
  pending = null;
};

/** ランディングページから離脱する。下部の見出しとボタンを下方向へフェードアウトし、ハンドオフ状態を準備する */
export async function handOffLanding(locale: string) {
  const bottom = document.querySelector<HTMLElement>("[data-landing-bottom]");
  const card = document.querySelector<HTMLElement>("[data-card]");
  const [scene] = await Promise.all([
    loadScene(locale).catch(() => null),
    bottom && animate(bottom, { opacity: 0, y: 32, duration: OUT_MS, ease }),
  ]);
  if (!card || !scene) return;
  const spin = card.querySelector(".bubble-layer")?.getAnimations()[0];
  // 円のイントロ途中状態はパネル側の円へ引き継ぐ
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
 * パネル内の円（`face` 配下）を、ランディングページで計測した状態から経過時間分だけ進めて継続する。
 * 常時回転は経過時間と方向を同期させ（遷移時の位置飛びを防ぐ）、イントロ途中の円には同一アニメーションを適用する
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
