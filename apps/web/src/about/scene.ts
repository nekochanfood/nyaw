import { useLayoutEffect, useRef, useState } from "react";

import { mediaLocale } from "@/about/mediaLocale";
import type { Size, Strip } from "@/about/strip";
import { useLocale } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";

/*
  About ページのステージ用シーンデータ。アプリを実行して撮影したダッシュボードのシーン（`apps/web/studio/about.toml` の `hero`、
  `public/scene/light-<言語>/mirroring/`）から、バー画像とバー・パネルの姿勢を読み込む。バーの表示アニメーションと
  ナビゲーションバーの展開アニメーションは、同じく撮影したスプライト画像（`hero-motion`、`motion/`）から読み込む。
  パネルにはアプリのミラーリング画面の代わりにランディングページを表示する。長さの単位は mm（アプリ側はメートル。
  `CSS3DRenderer` では1単位が1px として描画されるため、パネルのピクセル解像度に近い単位にしてぼやけを防ぐ）
*/

/** HMD（原点）から見た姿勢。位置の単位は mm */
export interface Pose {
  position: [number, number, number];
  orientation: [number, number, number, number];
}

/** 画像（影の余白を含む）とそのサイズ（mm）および位置。正面を向ける */
export interface Plate {
  src: string;
  width: number;
  height: number;
  position: Pose["position"];
  /** 表示・展開時のスプライトアニメーション（1秒あたり `STRIP_FPS` フレーム）。読み込み失敗時と再生完了後は `undefined` */
  strip?: Strip;
}

/** スプライトアニメーションの1秒あたりのフレーム数（`studio` の `strip` の既定値） */
export const STRIP_FPS = 60;

export interface Scene {
  /**
   * ダッシュボードのバー。アプリ実機では HMD 側へ傾いているが、正面からの平行投影では潰れて見えるため、
   * 傾きを省いてパネルと同様に正面へ向ける
   */
  bar: Plate;
  /** ドッキングしたパネルのナビゲーションバー。ホバー時の展開状態 */
  nav: Plate;
  /** パネルの可視領域（影の余白を除いて 3:2 にしたもの）のサイズ（mm）と姿勢 */
  panel: Pose & { width: number; height: number };
}

/** 画像の四辺にある影の余白。キャプチャーの2倍解像度で48px */
const SHADOW_PX = 48;
/** パネルとバー画像の影の余白（mm）。いずれも1mm を2px で描画する */
const SHADOW_MM = 24;
/** ナビゲーションバー下端とバー上端の間隔（mm。アプリの `overlay` の `SLOT_GAP`） */
const GAP_MM = 20;

/** `scene.json` の1要素。長さの単位はメートル */
interface Quad extends Pose {
  role: string;
  width: number;
  height: number;
}

const mm = (v: Pose["position"]) => v.map((x) => x * 1000) as Pose["position"];

/**
 * キャプチャーデータ（`scene.json`）をステージ用シーンへ変換する。パネルは下端を揃えたまま 3:2 比率へ縦を縮める。
 * ナビゲーションバーはキャプチャーの値のまま（パネル下端が動かないため間隔もアプリと同一）。バーは水平・奥行きを
 * キャプチャーの値のままにし、上端をナビゲーションバー下端から `GAP_MM` 下に配置する（アプリ実機では傾いたバー上端の
 * 手前に隙間を取るため、正面へ揃えると位置にオフセットが生じる）。`navPx` はナビゲーションバー画像の幅（2倍解像度のピクセル数）。
 * 1px あたりの物理長がパネルと異なるため、影の余白計算に使用する
 */
export function toScene(
  quads: Quad[],
  {
    bar: barSrc,
    nav: navSrc,
    navPx,
    strips = {},
  }: { bar: string; nav: string; navPx: number; strips?: { bar?: Strip; nav?: Strip } },
): Scene {
  const find = (role: string) => {
    const quad = quads.find((q) => q.role === role);
    if (!quad) throw new Error(`no ${role} in the scene`);
    return quad;
  };
  const bar = find("dashboard");
  const mirror = find("screen");
  const navQuad = find("nav-bar");
  const width = mirror.width * 1000 - SHADOW_MM * 2;
  const height = width / 1.5;
  const [x, y, z] = mm(mirror.position);
  const bottom = y - (mirror.height * 1000) / 2 + SHADOW_MM;
  const nav = {
    src: navSrc,
    width: navQuad.width * 1000,
    height: navQuad.height * 1000,
    position: mm(navQuad.position),
    strip: strips.nav,
  };
  const navBottom = nav.position[1] - nav.height / 2 + (SHADOW_PX / navPx) * nav.width;
  const barHeight = bar.height * 1000;
  const [barX, , barZ] = mm(bar.position);
  return {
    bar: {
      src: barSrc,
      width: bar.width * 1000,
      height: barHeight,
      position: [barX, navBottom - GAP_MM - (barHeight / 2 - SHADOW_MM), barZ],
      strip: strips.bar,
    },
    nav,
    panel: {
      width,
      height,
      position: [x, bottom + height / 2, z],
      orientation: mirror.orientation,
    },
  };
}

/** スプライト画像の読み込みとデコードを中断するためのコントローラー */
let loads = new AbortController();

/** スプライト画像を読み込み、ワーカーでデコードして1フレームずつ分割する */
async function loadStrip(src: string, still: Promise<Size>): Promise<Strip> {
  const { signal } = loads;
  const response = await fetch(src, { signal });
  if (!response.ok) throw new Error(`${src}: ${response.status}`);
  const [sheet, full] = await Promise.all([response.blob(), still]);
  signal.throwIfAborted();
  const worker = new Worker(new URL("./strip.worker.ts", import.meta.url), { type: "module" });
  const done = new AbortController();
  try {
    return await new Promise<Strip>((resolve, reject) => {
      const fail = () => reject(new Error(`${src}: cannot split`));
      worker.onerror = fail;
      signal.addEventListener("abort", fail, { signal: done.signal });
      worker.onmessage = ({ data }: MessageEvent<Strip | null>) => (data ? resolve(data) : fail());
      worker.postMessage({ sheet, full });
    });
  } finally {
    worker.terminate();
    // リスナー登録を残すと、読み込み済みフレームが `signal` から参照され続けて解放しても GC 回収されない
    done.abort();
  }
}

/** パネルの角の半径と、影のぼかし（mm）。アプリのパネルに合わせる */
export const PANEL_RADIUS_MM = 24;
export const PANEL_SHADOW_MM = 16;

/** 現在のロケールに対応するシーンを返す。読み込み完了までは `initial`（未指定時は `null`）。`initial` は現在ロケールのシーンであり再読み込みしない */
export function useScene(initial: Scene | null = null) {
  const locale = useLocale();
  const [scene, setScene] = useState(initial);
  /** 現在の `scene` のロケール。読み込み中は `null` */
  const shown = useRef(initial ? locale : null);
  useLayoutEffect(() => {
    if (shown.current === locale) return forgetScenes;
    let cancelled = false;
    shown.current = null;
    loadScene(locale).then(
      (next) => {
        if (cancelled) return;
        shown.current = locale;
        setScene(next);
      },
      () => {},
    );
    return () => {
      cancelled = true;
      forgetScenes();
    };
  }, [locale]);
  return scene;
}

const cache = new Map<string, Promise<Scene>>();

/** ロケールに対応するシーンを読み込む。バーとナビゲーションバーの画像はデコード完了まで事前読み込みする */
export function loadScene(locale: string) {
  const dir = `/scene/light-${mediaLocale(locale)}/mirroring`;
  let scene = cache.get(dir);
  if (!scene) {
    const load = (role: string, motion: string) => {
      const image = new Image();
      image.src = `${dir}/${role}.webp`;
      const still = image
        .decode()
        .then(() => ({ src: image.src, width: image.naturalWidth, height: image.naturalHeight }));
      // スプライト画像は省略可能（アニメーションなしで表示）。アニメーション軽減設定時は再生しないため読み込まない
      const strip = reducedMotion()
        ? undefined
        : loadStrip(`/scene/light-${mediaLocale(locale)}/motion/${motion}.webp`, still).catch(
            () => undefined,
          );
      return Promise.all([still, strip]);
    };
    scene = Promise.all([
      fetch(`${dir}/scene.json`).then((r) => r.json()),
      load("dashboard", "dashboard-trimmed"),
      load("nav-bar", "nav-bar"),
    ]).then(([quads, [bar, barStrip], [nav, navStrip]]) =>
      toScene(quads, {
        bar: bar.src,
        nav: nav.src,
        navPx: nav.width,
        strips: { bar: barStrip, nav: navStrip },
      }),
    );
    // 読み込み失敗時は次回呼び出しで再読み込みできるようキャッシュから削除する
    const loading = scene;
    loading.catch(() => cache.get(dir) === loading && cache.delete(dir));
    cache.set(dir, loading);
  }
  return scene;
}

/** シーンキャッシュをクリアする。利用ページ離脱時に呼ぶ（ハンドオフ済みシーンは受け取り側が参照を保持し続ける） */
export const forgetScenes = () => cache.clear();

/** 読み込み中のスプライト画像を中断し、シーンキャッシュをクリアする。受け取り側が存在しないときに呼ぶ */
export function abandonScenes() {
  forgetScenes();
  loads.abort();
  loads = new AbortController();
}

/** 再生完了したスプライト画像を解放する（デコード済みフレームは合計40MB ほどある）。次回表示時は再読み込みする */
export function releaseStrips(scene: Scene) {
  forgetScenes();
  delete scene.bar.strip;
  delete scene.nav.strip;
}
