import { cubicBezier, spring } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { OrthographicCamera, Quaternion, Scene as World, Vector3 } from "three";
import { CSS3DObject, CSS3DRenderer } from "three/addons/renderers/CSS3DRenderer.js";

import { BubbleField, useResetOnLeave } from "@/bubbles/Bubbles";
import { ease, type Handoff, MORPH_MS, resume } from "@/about/handoff";
import {
  PANEL_RADIUS_MM,
  PANEL_SHADOW_MM,
  releaseStrips,
  type Plate,
  type Scene,
  STRIP_FPS,
  useScene,
} from "@/about/scene";
import { introLogoClass } from "@/layout/IntroLogo";
import { Logo } from "@/layout/Logo";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { cx } from "@/ui/variants";

/** カメラから見る中心までの距離（mm）。平行投影なので見え方は変わらず、舞台がカメラの前に収まればよい */
const DISTANCE = 5000;
/** パネルとバーが舞台の幅と高さに占める割合の上限。下の見出しとボタンの分、高さは控えめにする */
const FIT = { x: 0.86, y: 0.72 };
/** パネルとバーの中心を、舞台の中心から上へずらす割合（舞台の高さに対して）。下の見出しとボタンから離す */
const RAISE = 0.05;
/** 3:2 のパネルの幅に対するロゴの幅。画面の大きさによらず同じ見え方にする */
const LOGO_RATIO = 0.4;

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);

/*
  アプリの動き（animation クレートの Motion）の写し。パネルが出る（Enter）ときは、不透明度をトークンの normal の長さの
  ease-out（cubic）で上げ、大きさを不透明度に合わせて 0.75 倍から 1 倍にする（overlay の displayed_size）
*/
const outCubic = (x: number) => 1 - (1 - x) ** 3;
const enterScale = (e: number) => 0.75 + 0.25 * e;
/*
  移ってきたパネルの縦の動き: カードからパネルになり始めは高さをほぼ保ち（DIP_MM だけ沈む）、途中から、はまる所の
  LIFT_MM 上まで RISE_MS かけて滑らかに上がる（ease-in-out）。頂に HANG_MS とどまり、ばねで引かれるように落ちて吸い付き、勢いで少し
  行き過ぎて（バーも押し下げて）から揺れ戻って収まる
*/
const DIP_MM = 20;
const LIFT_MM = 120;
const RISE_MS = 650;
const HANG_MS = 150;
const rising = cubicBezier(0.76, 0, 0.24, 1);
const magnet = spring({ bounce: 0.4, duration: 280 });
/** 落ち始めてから、はまる所に初めて届くまで（ms）。ばねの動きから読む */
const REACH_MS = (() => {
  for (let ms = 0; ms < magnet.settlingDuration; ms += 5) {
    if (magnet.ease(ms / magnet.settlingDuration) >= 1) return ms;
  }
  return magnet.settlingDuration;
})();
const dropping = (ms: number) => magnet.ease(clamp01(ms / magnet.settlingDuration));

/** バーのボタンが、画面の灰色から押した色へ変わる時間（ms） */
const CHIP_MS = 150;

/** 移り変わりの絵を流す長さ（ms）。無ければ 0 */
const stripMs = (plate: Plate) => ((plate.strip?.frames.length ?? 1) - 1) * (1000 / STRIP_FPS);

/**
 * 動きの段取り（始まりからの ms）。ランディングページから移ってきたとき: カードがその高さのままパネルになり、パネルが
 * はまる所の上まで上がる間にバーが出て（ボタンが順に滑り込む）、パネルが落ちて吸い付く。はまるとバーの画面のボタンが
 * 押した色になり、ナビゲーションバーが開く。直接開いたとき: バーが出て、画面のボタンを押し、画面が出て、ナビゲーション
 * バーが開く
 */
function timeline(scene: Scene, handoff: boolean, enter: number) {
  if (handoff) {
    const rise = MORPH_MS * 0.5;
    const docked = rise + RISE_MS + HANG_MS + REACH_MS;
    const nav = docked + 250;
    return {
      bar: rise - 150,
      chip: docked,
      panel: 0,
      rise,
      docked,
      nav,
      end: Math.max(nav + stripMs(scene.nav), rise + RISE_MS + HANG_MS + magnet.settlingDuration),
    };
  }
  const chip = stripMs(scene.bar) + 200;
  const panel = chip + CHIP_MS;
  const nav = panel + enter + 250;
  return { bar: 0, chip, panel, rise: 0, docked: 0, nav, end: nav + stripMs(scene.nav) };
}

/** バーとナビゲーションバーの絵: 移り変わりの絵（1 コマずつ見せる）と、2 倍の画素の静止画を重ねる */
function makePlate() {
  const root = document.createElement("div");
  root.style.pointerEvents = "none";
  const sprite = document.createElement("canvas");
  const still = document.createElement("img");
  // 画像の幅を親の幅までにする基本のスタイル（Tailwind）を外す。狭い画面で舞台より広いバーが横に縮む
  still.style.maxWidth = "none";
  still.draggable = false;
  still.alt = "";
  for (const el of [sprite, still]) {
    Object.assign(el.style, { position: "absolute", inset: "0", width: "100%", height: "100%" });
  }
  root.append(sprite, still);
  return { object: new CSS3DObject(root), root, sprite, still };
}

/**
 * パネルの中身（ロゴと丸）を置く。width は 3:2 にしたパネルの幅、t はパネルになる進み、settled はパネルがはまって
 * から落ち着くまでの進み（どれも 0〜1）
 */
function furnish(
  panel: HTMLElement,
  handoff: Handoff | null,
  width: number,
  t: number,
  settled: number,
) {
  // ロゴはパネルの幅に合わせた大きさで置き、移ってきたときはランディングページの大きさから拡大縮小で寄せる
  // （毎フレーム大きさを変えると、再生中のロゴの SVG を描き直し続ける）
  const logoWidth = width * LOGO_RATIO;
  const from = (handoff?.logoWidth ?? logoWidth) / logoWidth;
  panel.style.setProperty("--logo-width", `${logoWidth}px`);
  const logo = panel.querySelector<HTMLElement>("[data-panel-logo]");
  if (logo) logo.style.scale = String(lerp(from, 1, t));
  else panel.style.setProperty("--logo-scale", String(lerp(from, 1, t)));
  // 丸は回り続けると静止画のパネルを描き直し続けるので、パネルがはまったら減速して止める。直接開いたときは CSS で止める
  if (!handoff) return;
  if (settled === 0) return;
  if (settled < 1) {
    const spin = panel.querySelector(".bubble-layer")?.getAnimations()[0];
    spin?.updatePlaybackRate(1 - settled);
  } else {
    panel.toggleAttribute("data-bubble-spin-paused", true);
  }
}

/**
 * About ページの舞台。three.js（CSS3DRenderer）でアプリのダッシュボードを組み、パネルにランディングページの本文のカードを
 * 映す。ナビゲーションバーとバーはアプリのキャプチャ（scene.ts）の絵。動き（timeline）は、ランディングページから移って
 * きたとき（handoff）と、直接開いたときで違う。動きを減らす設定では、動かさずに出す。親いっぱいに広がる
 */
export function DashboardStage({
  handoff,
  onSettled,
}: {
  handoff: Handoff | null;
  /** 動きが終わったときに呼ぶ */
  onSettled: () => void;
}) {
  const scene = useScene(handoff?.scene);
  return scene && <Stage scene={scene} handoff={handoff} onSettled={onSettled} />;
}

function Stage({
  scene,
  handoff,
  onSettled,
}: {
  scene: Scene;
  handoff: Handoff | null;
  onSettled: () => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  // three.js が動かすパネルの要素。中身（パネルの絵）は React がポータルで描く
  const [panel, setPanel] = useState<HTMLDivElement | null>(null);
  const latest = useRef(scene);
  const redraw = useRef(() => {});
  // 言語を替えたら、バーの絵を替えて描き直す
  useLayoutEffect(() => {
    latest.current = scene;
    redraw.current();
  }, [scene]);

  useLayoutEffect(() => {
    const el = host.current!;
    const panel = document.createElement("div");
    // バーとナビゲーションバー、パネルの順に別々に描いて重ねる。場面ではバーとナビゲーションバーのほうが少し手前に
    // あり、同じ 3D の中で描くと、カードの大きさから動き出したパネルに重なったとき、パネルの前に出てしまう
    const [plates, front] = [0, 0].map(() => {
      const renderer = new CSS3DRenderer();
      // 移ってきた直後のパネルは、カードの大きさのまま舞台の外へはみ出す（はみ出した分は本文のカードが切る）
      Object.assign(renderer.domElement.style, {
        position: "absolute",
        inset: "0",
        overflow: "visible",
      });
      el.append(renderer.domElement);
      return renderer;
    });
    const camera = new OrthographicCamera(-1, 1, 1, -1, 1, DISTANCE * 2);
    const [world, panelWorld] = [new World(), new World()];
    const panelObject = new CSS3DObject(panel);
    // 角は通常の角丸。スーパーエリプスの切り抜きは、大きさが変わるフレームごとに GPU がマスクを描き直すので重い
    panel.className = "overflow-hidden [corner-shape:round]";
    panel.style.pointerEvents = "none";
    const [bar, nav] = [makePlate(), makePlate()];
    world.add(bar.object, nav.object);
    panelWorld.add(panelObject);

    const begin = performance.now();
    const animated = !reducedMotion();
    const enter = duration("normal");
    const up = new Vector3(0, 1, 0);

    let settled = false;
    let box: DOMRect;
    let k0 = 0;
    const measure = () => {
      box = el.getBoundingClientRect();
      if (!box.width || !box.height) return;
      for (const renderer of [plates, front]) renderer.setSize(box.width, box.height);
      k0 = aim(camera, latest.current, box.width, box.height);
    };
    const draw = (now: number) => {
      const scene = latest.current;
      const { panel: to } = scene;
      if (!box.width || !box.height) return;
      const tl = timeline(scene, handoff !== null, enter);
      const elapsed = animated ? now - begin : Infinity;
      const since = (at: number, ms: number) => clamp01((elapsed - at) / ms);

      // 3:2 にしたときの、パネルの要素の大きさ（px）。中のロゴの大きさは px で決まるので、もとのカードに収まる 3:2 にする
      const from = handoff?.card ?? box;
      const width = Math.min(from.width, from.height * 1.5);
      const end = { k: to.width / width, w: width, h: width / 1.5 };
      const final = new Vector3(...to.position);
      const t = handoff ? ease(clamp01(elapsed / MORPH_MS)) : 1;
      // 動き出しは、カメラに正対し、パネルと同じ奥行きで、カードとちょうど重なる面
      const dx = from.left + from.width / 2 - (box.left + box.width / 2);
      const dy = from.top + from.height / 2 - (box.top + box.height / 2);
      const start = new Vector3(dx * k0, -dy * k0, -DISTANCE)
        .applyQuaternion(camera.quaternion)
        .add(camera.position);
      // 移ってきたときは、横と奥行きはパネルになる間に動き、縦は上の段取り（DIP_MM の説明）で動く
      const moved = new Vector3().lerpVectors(start, final, t);
      const rise = rising(since(tl.rise, RISE_MS));
      const drop = dropping(elapsed - tl.rise - RISE_MS - HANG_MS);
      const peak = final.y + LIFT_MM;
      moved.y =
        elapsed < tl.rise + RISE_MS + HANG_MS
          ? lerp(start.y - DIP_MM * Math.sin(Math.PI * t), peak, rise)
          : lerp(peak, final.y, drop);
      // はまる所を行き過ぎた分だけ、バーも押し下げる（ナビゲーションバーはパネルに付いて動く）
      const push = handoff ? Math.min(moved.y - final.y, 0) : 0;
      // 直接開いたときは、画面のボタンを押すと出る
      const e = handoff ? 1 : outCubic(since(tl.panel, enter));
      panelObject.position.copy(handoff ? moved : final);
      panelObject.quaternion.slerpQuaternions(
        camera.quaternion,
        new Quaternion(...to.orientation),
        t,
      );
      const k = lerp(k0, end.k, t) * enterScale(e);
      panelObject.scale.setScalar(k);
      const h = lerp(from.height, end.h, t);
      Object.assign(panel.style, {
        width: `${lerp(from.width, end.w, t)}px`,
        height: `${h}px`,
        opacity: `${e}`,
        // 帯の内側の角丸から、アプリのパネルの角丸へ
        borderRadius: `calc(var(--frame-radius) * ${1 - t} + ${(PANEL_RADIUS_MM / k) * t}px)`,
        boxShadow: `0 0 ${PANEL_SHADOW_MM / k}px rgb(0 0 0 / ${0.25 * t})`,
      });
      furnish(panel, handoff, end.w, t, since(tl.docked, tl.end - tl.docked));

      // バー: 出ながら（ボタンが順に滑り込む）。移ってきたときは、パネルが上がる間に出る
      const b = outCubic(since(tl.bar, enter));
      bar.object.position.set(...scene.bar.position);
      bar.object.position.y += push;
      bar.object.scale.setScalar(enterScale(b));
      const chip = scene.bar.strip ? since(tl.chip, CHIP_MS) : 1;
      show(bar, scene.bar, k0, b, elapsed - tl.bar, chip < 1, chip);

      // ナビゲーションバー: 閉じた形でパネルの下端に付いて動き、はまってから開く
      const bottom = new Vector3(0, -(h * k) / 2, 0)
        .applyQuaternion(panelObject.quaternion)
        .add(panelObject.position);
      const offset = new Vector3(...scene.nav.position)
        .sub(final)
        .addScaledVector(up, to.height / 2);
      nav.object.position.copy(bottom).addScaledVector(offset, enterScale(e));
      nav.object.scale.setScalar(enterScale(e));
      const navIn = handoff ? since(MORPH_MS * 0.15, MORPH_MS * 0.3) : e;
      const opening = scene.nav.strip !== undefined && elapsed < tl.nav + stripMs(scene.nav);
      show(nav, scene.nav, k0, navIn, elapsed - tl.nav, opening, opening ? 0 : 1);

      plates.render(world, camera);
      front.render(panelWorld, camera);
    };

    let frame = 0;
    /** 流し終えた移り変わりの絵を、最後に描いたコマと canvas の画素も含めて手放す */
    const release = () => {
      releaseStrips(latest.current);
      // 動いている間に言語を替えると、受け渡された舞台は描かれなくなるが、ページが持ち続けている
      if (handoff) releaseStrips(handoff.scene);
      for (const { sprite } of [bar, nav]) {
        current.delete(sprite);
        sprite.width = sprite.height = 0;
      }
    };
    const settle = () => {
      settled = true;
      release();
      onSettled();
    };
    const tick = (now: number) => {
      draw(now);
      if (now - begin < timeline(latest.current, handoff !== null, enter).end + 100) {
        frame = requestAnimationFrame(tick);
      } else {
        settle();
      }
    };
    measure();
    draw(begin);
    redraw.current = () => {
      // 動きの後に言語を替えたときの絵は、流さないので描く前に手放し、静止画を出す
      if (settled) release();
      measure();
      draw(performance.now());
    };
    // oxlint-disable-next-line react/set-state-in-effect -- three.js が作った要素へ中身を描く。描く前に入れるため、レイアウトのエフェクトで置く
    setPanel(panel);
    if (animated) frame = requestAnimationFrame(tick);
    else settle();
    const resize = new ResizeObserver(redraw.current);
    resize.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      for (const renderer of [plates, front]) renderer.domElement.remove();
      redraw.current = () => {};
    };
  }, [handoff, onSettled]);

  return (
    // 横は舞台で切る（three.js の要素の箱は舞台より広い。About ページの本文のカードは横を切らない）
    <div ref={host} aria-hidden className="pointer-events-none absolute inset-0 overflow-x-clip">
      {panel && createPortal(<LandingFace handoff={handoff} />, panel)}
    </div>
  );
}

/** 移り変わりの絵に今出ているコマ。同じコマは描き直さない */
const current = new WeakMap<HTMLCanvasElement, ImageBitmap>();

/**
 * 絵を描く。`opacity` で出し、移り変わりの絵は `played` ms 進んだコマを見せる（始まる前は最初のコマ）。`sprite` が偽なら
 * 移り変わりの絵を隠す。`k0` は 1px あたりの長さ（mm）。静止画は `still` の不透明度で重ねる（移り変わりの絵が無ければ、いつも静止画）
 */
function show(
  { root, sprite, still }: ReturnType<typeof makePlate>,
  plate: Plate,
  k0: number,
  opacity: number,
  played: number,
  showSprite: boolean,
  stillOpacity: number,
) {
  Object.assign(root.style, {
    width: `${plate.width}px`,
    height: `${plate.height}px`,
    opacity: `${opacity}`,
  });
  if (still.getAttribute("src") !== plate.src) still.src = plate.src;
  const { strip } = plate;
  still.style.opacity = `${strip ? stillOpacity : 1}`;
  sprite.style.visibility = strip && showSprite ? "visible" : "hidden";
  if (!strip || !showSprite) return;
  const { frames, share } = strip;
  const i = Math.min(Math.max(Math.floor((played / 1000) * STRIP_FPS), 0), frames.length - 1);
  const image = frames[i];
  if (current.get(sprite) === image) return;
  current.set(sprite, image);
  // canvas は半分より小さく縮めて見せると縁が荒れるので、そのときは先に半分の画素数で描く
  const shown = ((plate.width * share) / k0) * devicePixelRatio;
  const fit = shown < image.width / 2 ? 0.5 : 1;
  const [width, height] = [image.width * fit, image.height * fit];
  if (sprite.width !== width) sprite.width = width;
  if (sprite.height !== height) sprite.height = height;
  Object.assign(sprite.style, { left: `${((1 - share) / 2) * 100}%`, width: `${share * 100}%` });
  const context = sprite.getContext("2d");
  // 描けなくても動きは続け、最後に静止画と説明を出す
  if (!context) return;
  context.imageSmoothingQuality = "medium";
  context.clearRect(0, 0, width, height);
  context.drawImage(image, 0, 0, width, height);
}

/**
 * 平行投影のカメラを、パネルの正面（頭と同じ向き）に置き、パネルの上端の LIFT_MM 上からバーの下端までが舞台（width × height px）に
 * 大きく収まる範囲を写す。1px あたりの長さ（mm）を返す
 */
function aim(camera: OrthographicCamera, { panel, bar }: Scene, width: number, height: number) {
  // ランディングページから移ってきたパネルが、はまる前に上がる所（LIFT_MM）まで舞台に収める。どちらから開いても同じ
  // 構図にする
  const top = panel.position[1] + panel.height / 2 + LIFT_MM;
  const bottom = bar.position[1] - bar.height / 2;
  const aspect = width / height;
  const half = Math.max((top - bottom) / 2 / FIT.y, panel.width / 2 / FIT.x / aspect);
  Object.assign(camera, { top: half, bottom: -half, left: -half * aspect, right: half * aspect });
  camera.updateProjectionMatrix();
  const [x, , z] = panel.position;
  const y = (top + bottom) / 2 - half * 2 * RAISE;
  camera.position.set(x, y, z + DISTANCE);
  camera.lookAt(x, y, z);
  return (half * 2) / height;
}

/**
 * パネルに映すランディングページの本文のカード（ブランドのテーマの地、丸、フルロゴ）。ランディングページから移ってきたときは、
 * 動きを止めずに続ける。ロゴは再生中のものをそのまま移し、丸はイントロの状態（intro.ts）に従い、途中の動きを引き継ぐ。
 * 直接開いたときは、イントロを済ませた丸と静止画のロゴを出す
 */
function LandingFace({ handoff }: { handoff: Handoff | null }) {
  const face = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const live = handoff?.logo ?? null;
  const showLive = live !== null;
  useResetOnLeave(face);
  useLayoutEffect(() => {
    if (handoff) resume(face.current!, handoff);
  }, [handoff]);
  useLayoutEffect(() => {
    if (!live) return;
    box.current!.append(live.node);
    // 開発時の StrictMode は外さずに後始末だけを呼ぶので、実際に外れたことを確かめる
    return () => queueMicrotask(() => !live.node.isConnected && live.destroy());
  }, [live]);
  useLayoutEffect(() => {
    live?.node.classList.toggle("invisible", !showLive);
  }, [live, showLive]);
  return (
    <div
      ref={face}
      data-scale-bubbles={handoff?.flights.every((flight) => flight.length === 0) ? "" : undefined}
      data-brand
      className="relative isolate grid h-full w-full place-items-center bg-card"
    >
      <BubbleField masked={handoff !== null} settled={handoff === null} />
      <div
        data-panel-logo
        ref={box}
        className={introLogoClass}
        style={{ width: "var(--logo-width)", scale: "var(--logo-scale)" }}
      >
        <div className={cx("absolute inset-0", showLive && "invisible")}>
          <Logo className="h-full w-full" />
        </div>
      </div>
    </div>
  );
}
