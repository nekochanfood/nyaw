import { useLayoutEffect, useRef, useState } from "react";

import type { Size, Strip } from "@/about/strip";
import { useLocale } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";

/*
  About ページの舞台。アプリを動かして撮ったダッシュボードの場面（apps/web/studio/about.toml の hero。
  public/scene/light-<言語>/mirroring/）から、バーの絵と、バーとパネルの姿勢を読む。バーが出る動きと
  ナビゲーションバーが開く動きは、同じく撮った移り変わりの絵（hero-motion。motion/）から読む。パネルには、アプリの
  ミラーリングの画面の代わりにランディングページを映す。長さは mm（アプリはメートル。CSS3DRenderer では
  1 単位が 1px として描かれるので、パネルの画素と近い大きさの単位にして、ぼやけないようにする）
*/

/** 頭（原点）から見た姿勢。位置は mm */
export interface Pose {
  position: [number, number, number];
  orientation: [number, number, number, number];
}

/** 絵（影の余白を含む）と、その大きさ（mm）と位置。正面を向ける */
export interface Plate {
  src: string;
  width: number;
  height: number;
  position: Pose["position"];
  /** 出る・開くときの絵の移り変わり（1 秒に STRIP_FPS コマ）。読めないときと、流し終えた後は無い */
  strip?: Strip;
}

/** 移り変わりの絵の、1 秒あたりのコマ数（studio の strip の既定） */
export const STRIP_FPS = 60;

export interface Scene {
  /**
   * ダッシュボードのバー。アプリではバーは頭のほうへ傾くが、正面から平行投影で見ると潰れて見えるので、傾きは持たずに
   * パネルと同じく正面を向ける
   */
  bar: Plate;
  /** はめた画面のナビゲーションバー。指したときの、広がった形 */
  nav: Plate;
  /** パネルの見える面（影の余白を除き、3:2 にしたもの）の大きさ（mm）と姿勢 */
  panel: Pose & { width: number; height: number };
}

/** 絵の四辺にある影の余白。キャプチャの 2 倍の画素で 48px */
const SHADOW_PX = 48;
/** パネルとバーの絵の影の余白（mm）。どちらも 1mm を 2px で描く */
const SHADOW_MM = 24;
/** ナビゲーションバーの下端とバーの上端の隙間（mm。アプリの overlay の SLOT_GAP） */
const GAP_MM = 20;

/** scene.json の 1 枚。長さはメートル */
interface Quad extends Pose {
  role: string;
  width: number;
  height: number;
}

const mm = (v: Pose["position"]) => v.map((x) => x * 1000) as Pose["position"];

/**
 * キャプチャの並び（scene.json）を舞台にする。パネルは下端をそろえたまま 3:2 に縦を縮める。ナビゲーションバーは
 * キャプチャのまま（パネルの下端は動かないので、間もアプリのまま）。バーは横と奥行きをキャプチャのまま、上端を
 * ナビゲーションバーの下端から GAP_MM 下に置く（アプリでは傾いたバーの上端の手前に隙間を取るので、正面にそろえると
 * 位置がずれる）。navPx はナビゲーションバーの絵の幅（2 倍の画素）。1px の長さがパネルと違うので、影の余白をこれで測る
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

/** 移り変わりの絵の読み込みと展開を打ち切る */
let loads = new AbortController();

/** 移り変わりの絵を読み、ワーカーで展開して 1 コマずつに分ける */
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
    // 登録を残すと、読み終えたコマが signal から参照され続け、手放しても回収されない
    done.abort();
  }
}

/** パネルの角の半径と、影のぼかし（mm）。アプリのパネルに合わせる */
export const PANEL_RADIUS_MM = 24;
export const PANEL_SHADOW_MM = 16;

/** 言語に合う舞台。読み込むまでは initial（なければ null）。initial は今の言語の舞台で、読み直さない */
export function useScene(initial: Scene | null = null) {
  const locale = useLocale();
  const [scene, setScene] = useState(initial);
  /** scene の言語。読み込んでいる間は null */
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

/** 言語に合う舞台を読み込む。バーとナビゲーションバーの絵は、描けるところまで読んでおく */
export function loadScene(locale: string) {
  const dir = `/scene/light-${locale}/mirroring`;
  let scene = cache.get(dir);
  if (!scene) {
    const load = (role: string, motion: string) => {
      const image = new Image();
      image.src = `${dir}/${role}.webp`;
      const still = image
        .decode()
        .then(() => ({ src: image.src, width: image.naturalWidth, height: image.naturalHeight }));
      // 移り変わりの絵は無くてもよい（動かさずに出す）。動きを減らす設定では流さないので読まない
      const strip = reducedMotion()
        ? undefined
        : loadStrip(`/scene/light-${locale}/motion/${motion}.webp`, still).catch(() => undefined);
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
    // 失敗したら、次に呼ばれたときに読み直す
    const loading = scene;
    loading.catch(() => cache.get(dir) === loading && cache.delete(dir));
    cache.set(dir, loading);
  }
  return scene;
}

/** 読んだ舞台を覚えておくのをやめる。使うページを離れるときに呼ぶ（受け渡した舞台は、受け取った側が持ち続ける） */
export const forgetScenes = () => cache.clear();

/** 読みかけの移り変わりの絵を打ち切り、舞台を忘れる。受け取る側がいないときに呼ぶ */
export function abandonScenes() {
  forgetScenes();
  loads.abort();
  loads = new AbortController();
}

/** 流し終えた移り変わりの絵を手放す（展開したコマは合わせて 40MB ほどある）。次に開くときは読み直す */
export function releaseStrips(scene: Scene) {
  forgetScenes();
  delete scene.bar.strip;
  delete scene.nav.strip;
}
