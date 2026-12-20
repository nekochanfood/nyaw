import { useLayoutEffect, useState } from "react";

import { useLocale } from "@/i18n/index";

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
  /** 出る・開くときの絵の移り変わり（1 秒に STRIP_FPS コマを縦に並べた 1 枚）。読めなければ無い */
  strip?: Strip;
}

export interface Strip {
  src: string;
  frames: number;
  /** コマの幅の、パネルの絵の幅に対する割合。左右の透明な余白を落とした絵は 1 より小さく、中央に置く */
  share: number;
}

/** 移り変わりの絵の、1 秒あたりのコマ数（studio の strip の既定） */
export const STRIP_FPS = 60;

/** 読み込んだ移り変わりの絵と、その画素数 */
interface Sheet {
  src: string;
  width: number;
  height: number;
  /** 余白を落とす前の幅（同じパネルの静止画の幅） */
  full: number;
}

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
  }: { bar: string; nav: string; navPx: number; strips?: { bar?: Sheet; nav?: Sheet } },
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
    strip: strip(strips.nav, navQuad),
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
      strip: strip(strips.bar, bar),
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

/** 縦に並べた移り変わりの絵のコマ数（1 コマは、余白を落とす前の幅でパネルと同じ縦横比） */
function strip(sheet: Sheet | undefined, quad: Quad): Strip | undefined {
  if (!sheet) return undefined;
  const frame = (sheet.full * quad.height) / quad.width;
  return {
    src: sheet.src,
    frames: Math.max(1, Math.round(sheet.height / frame)),
    share: sheet.width / sheet.full,
  };
}

/** パネルの角の半径と、影のぼかし（mm）。アプリのパネルに合わせる */
export const PANEL_RADIUS_MM = 24;
export const PANEL_SHADOW_MM = 16;

/** 言語に合う舞台。読み込むまでは initial（なければ null） */
export function useScene(initial: Scene | null = null) {
  const locale = useLocale();
  const [scene, setScene] = useState(initial);
  useLayoutEffect(() => {
    let cancelled = false;
    loadScene(locale).then(
      (next) => !cancelled && setScene(next),
      () => {},
    );
    return () => {
      cancelled = true;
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
    const [bar, nav] = ["dashboard", "nav-bar"].map((role) => {
      const image = new Image();
      image.src = `${dir}/${role}.webp`;
      return image;
    });
    // 移り変わりの絵は無くてもよい（動かさずに出す）
    const [barStrip, navStrip] = ["dashboard-trimmed", "nav-bar"].map((name) => {
      const image = new Image();
      image.src = `/scene/light-${locale}/motion/${name}.webp`;
      return image.decode().then(
        () => ({ src: image.src, width: image.naturalWidth, height: image.naturalHeight }),
        () => undefined,
      );
    });
    scene = Promise.all([
      fetch(`${dir}/scene.json`).then((r) => r.json()),
      bar.decode(),
      nav.decode(),
      barStrip,
      navStrip,
    ]).then(([quads, , , barSheet, navSheet]) =>
      toScene(quads, {
        bar: bar.src,
        nav: nav.src,
        navPx: nav.naturalWidth,
        strips: {
          bar: barSheet && { ...barSheet, full: bar.naturalWidth },
          nav: navSheet && { ...navSheet, full: nav.naturalWidth },
        },
      }),
    );
    // 失敗したら、次に呼ばれたときに読み直す
    scene.catch(() => cache.delete(dir));
    cache.set(dir, scene);
  }
  return scene;
}
