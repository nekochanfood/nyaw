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

/** カメラから注視点までの距離（mm）。平行投影のため見え方は変わらず、ステージがカメラ前方に収まればよい */
const DISTANCE = 5000;
/** パネルとバーがステージの幅と高さに占める割合の上限。下部の見出しとボタンのスペースを確保するため高さは控えめにする */
const FIT = { x: 0.86, y: 0.72 };
/** パネルとバーの中心をステージ中心から上へオフセットする割合（ステージ高比）。下部の見出しとボタンから離す */
const RAISE = 0.05;
/** 3:2 パネルの幅に対するロゴ幅の比率。画面サイズによらず同じ見え方にする */
const LOGO_RATIO = 0.4;

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);

/*
  アプリのアニメーション（`animation` クレートの `Motion`）の再現。パネル表示（Enter）時は、不透明度をトークン `normal` の
  デュレーションの ease-out（cubic）で上げ、サイズを不透明度に合わせて0.75倍から1倍にする（`overlay` の `displayed_size`）
*/
const outCubic = (x: number) => 1 - (1 - x) ** 3;
const enterScale = (e: number) => 0.75 + 0.25 * e;
/*
  引き継いだパネルの縦方向アニメーション: カードからパネルへの変形開始時は高さをほぼ保ち（`DIP_MM` だけ沈む）、途中から
  ドッキング位置の `LIFT_MM` 上まで `RISE_MS` かけて滑らかに上昇する（ease-in-out）。頂点で `HANG_MS` 停止した後、ばねで
  引かれるように落下して吸着し、勢いでわずかにオーバーシュート（バーも押し下げる）してから揺れ戻って収束する
*/
const DIP_MM = 20;
const LIFT_MM = 120;
const RISE_MS = 650;
const HANG_MS = 150;
const rising = cubicBezier(0.76, 0, 0.24, 1);
const magnet = spring({ bounce: 0.4, duration: 280 });
/** 落下開始からドッキング位置へ初めて到達するまでの時間（ms）。ばねのイージングから算出する */
const REACH_MS = (() => {
  for (let ms = 0; ms < magnet.settlingDuration; ms += 5) {
    if (magnet.ease(ms / magnet.settlingDuration) >= 1) return ms;
  }
  return magnet.settlingDuration;
})();
const dropping = (ms: number) => magnet.ease(clamp01(ms / magnet.settlingDuration));

/** バーのボタンが通常色から押下色へ切り替わる時間（ms） */
const CHIP_MS = 150;

/** スプライトアニメーションの再生時間（ms）。スプライトがなければ0 */
const stripMs = (plate: Plate) => ((plate.strip?.frames.length ?? 1) - 1) * (1000 / STRIP_FPS);

/**
 * タイムラインのスケジュール（開始からの経過 ms）。ランディングページからの遷移時: カードがその高さのままパネルへ変形し、
 * パネルがドッキング位置の上まで上昇する間にバーが表示され（ボタンが順にスライドイン）、パネルが落下して吸着する。
 * ドッキングするとバーの画面ボタンが押下色になり、ナビゲーションバーが開く。直接アクセス時: バーが表示され、
 * 画面ボタンが押され、パネルが表示されてからナビゲーションバーが開く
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

/** バーとナビゲーションバーの画像要素: スプライトアニメーション（1フレームずつ描画）と2倍解像度の静止画を重ねる */
function makePlate() {
  const root = document.createElement("div");
  root.style.pointerEvents = "none";
  const sprite = document.createElement("canvas");
  const still = document.createElement("img");
  // 画像の幅を親幅に制限する Tailwind の基本スタイルを解除する（狭い画面でステージより広いバーが横に縮むのを防ぐ）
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
 * パネルのコンテンツ（ロゴと背景の円）を配置する。`width` は 3:2 にしたパネルの幅、`t` はパネルへの変形進捗、
 * `settled` はドッキング完了から収束までの進捗（いずれも0〜1）
 */
function furnish(
  panel: HTMLElement,
  handoff: Handoff | null,
  width: number,
  t: number,
  settled: number,
) {
  // ロゴはパネル幅に合わせたサイズで配置し、遷移時はランディングページのサイズからスケールで補間する
  // （毎フレームサイズを変更すると、再生中ロゴの SVG が再描画され続けるため）
  const logoWidth = width * LOGO_RATIO;
  const from = (handoff?.logoWidth ?? logoWidth) / logoWidth;
  panel.style.setProperty("--logo-width", `${logoWidth}px`);
  const logo = panel.querySelector<HTMLElement>("[data-panel-logo]");
  if (logo) logo.style.scale = String(lerp(from, 1, t));
  else panel.style.setProperty("--logo-scale", String(lerp(from, 1, t)));
  // 背景の円が回転し続けると静止状態のパネルを再描画し続けるため、ドッキング後に減速して停止する。直接アクセス時は CSS で停止する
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
 * About ページのステージ。three.js（`CSS3DRenderer`）でアプリのダッシュボードを構成し、パネルにランディングページの
 * 本文カードを表示する。ナビゲーションバーとバーはアプリのキャプチャー画像（`scene.ts`）を用いる。タイムラインは
 * ランディングページからの遷移時（`handoff`）と直接アクセス時で異なる。アニメーション軽減設定時は
 * アニメーションなしで表示する。親要素いっぱいに広がる
 */
export function DashboardStage({
  handoff,
  onSettled,
}: {
  handoff: Handoff | null;
  /** アニメーション完了時に呼ばれるコールバック */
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
  // three.js が制御するパネル要素。子要素（パネルのコンテンツ）は React のポータルで描画する
  const [panel, setPanel] = useState<HTMLDivElement | null>(null);
  const latest = useRef(scene);
  const redraw = useRef(() => {});
  // ロケール切り替え時にバーの画像を差し替えて再描画する
  useLayoutEffect(() => {
    latest.current = scene;
    redraw.current();
  }, [scene]);

  useLayoutEffect(() => {
    const el = host.current!;
    const panel = document.createElement("div");
    // バーとナビゲーションバー、パネルを別々のレンダラーで描画して重ねる。シーン上ではバーとナビゲーションバーのほうが
    // わずかに手前にあり、同じ3D 空間で描画するとカードサイズから変形開始したパネルの前に割り込んでしまうため
    const [plates, front] = [0, 0].map(() => {
      const renderer = new CSS3DRenderer();
      // 遷移直後のパネルはカードサイズのままステージ外へはみ出す（はみ出した部分は本文カード側でクリッピングする）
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
    // 角は通常の角丸とする。スーパーエリプスのクリッピングはサイズ変化するフレームごとに GPU マスクを再描画するため負荷が高い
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

      // 3:2 比率にしたときのパネル要素のサイズ（px）。内部ロゴのサイズは px で決まるため、元のカードに収まる 3:2 にする
      const from = handoff?.card ?? box;
      const width = Math.min(from.width, from.height * 1.5);
      const end = { k: to.width / width, w: width, h: width / 1.5 };
      const final = new Vector3(...to.position);
      const t = handoff ? ease(clamp01(elapsed / MORPH_MS)) : 1;
      // 開始位置はカメラに正対し、パネルと同じ奥行きでカードと完全に重なる平面とする
      const dx = from.left + from.width / 2 - (box.left + box.width / 2);
      const dy = from.top + from.height / 2 - (box.top + box.height / 2);
      const start = new Vector3(dx * k0, -dy * k0, -DISTANCE)
        .applyQuaternion(camera.quaternion)
        .add(camera.position);
      // 遷移時は水平・奥行き方向をパネル変形中に補間し、垂直方向は上部の `DIP_MM` で定義した軌道で動かす
      const moved = new Vector3().lerpVectors(start, final, t);
      const rise = rising(since(tl.rise, RISE_MS));
      const drop = dropping(elapsed - tl.rise - RISE_MS - HANG_MS);
      const peak = final.y + LIFT_MM;
      moved.y =
        elapsed < tl.rise + RISE_MS + HANG_MS
          ? lerp(start.y - DIP_MM * Math.sin(Math.PI * t), peak, rise)
          : lerp(peak, final.y, drop);
      // ドッキング位置をオーバーシュートした分だけバーも押し下げる（ナビゲーションバーはパネルに追従する）
      const push = handoff ? Math.min(moved.y - final.y, 0) : 0;
      // 直接アクセス時は画面ボタンの押下に合わせて表示する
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
        // フレーム内側の角丸からアプリパネルの角丸へ補間する
        borderRadius: `calc(var(--frame-radius) * ${1 - t} + ${(PANEL_RADIUS_MM / k) * t}px)`,
        boxShadow: `0 0 ${PANEL_SHADOW_MM / k}px rgb(0 0 0 / ${0.25 * t})`,
      });
      furnish(panel, handoff, end.w, t, since(tl.docked, tl.end - tl.docked));

      // バー: ボタンが順にスライドインしながら表示される。遷移時はパネルの上昇中に表示する
      const b = outCubic(since(tl.bar, enter));
      bar.object.position.set(...scene.bar.position);
      bar.object.position.y += push;
      bar.object.scale.setScalar(enterScale(b));
      const chip = scene.bar.strip ? since(tl.chip, CHIP_MS) : 1;
      show(bar, scene.bar, k0, b, elapsed - tl.bar, chip < 1, chip);

      // ナビゲーションバー: 閉じた状態でパネル下端に追従し、ドッキング後に展開する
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
    /** 再生し終えたスプライト画像を、最終フレームと canvas のピクセルデータも含めて解放する */
    const release = () => {
      releaseStrips(latest.current);
      // アニメーション中にロケールを切り替えると、引き継いだシーンは描画されなくなるがページ側が参照を保持し続ける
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
      // アニメーション完了後にロケールを切り替えた場合、スプライトは再生しないため描画前に解放して静止画を表示する
      if (settled) release();
      measure();
      draw(performance.now());
    };
    // oxlint-disable-next-line react/set-state-in-effect -- three.js が生成した要素へ子要素を描画するため、描画前のレイアウトエフェクトで設定する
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
    // 水平方向はステージでクリッピングする（three.js 要素のコンテナはステージより広く、About ページの本文カードは水平クリッピングを行わない）
    <div ref={host} aria-hidden className="pointer-events-none absolute inset-0 overflow-x-clip">
      {panel && createPortal(<LandingFace handoff={handoff} />, panel)}
    </div>
  );
}

/** スプライトに表示中の現在フレーム。同一フレームは再描画しない */
const current = new WeakMap<HTMLCanvasElement, ImageBitmap>();

/**
 * プレートを描画する。`opacity` で表示し、スプライトは `played` ms 経過時点のフレームを表示する（開始前は最初のフレーム）。
 * `showSprite` が `false` の場合はスプライトを非表示にする。`k0` は1px あたりの長さ（mm）。静止画は `stillOpacity` で重ねる
 * （スプライトがなければ常に静止画を表示する）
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
  // canvas を半分未満に縮小表示するとエッジが荒れるため、その場合はあらかじめ半分のピクセル数で描画する
  const shown = ((plate.width * share) / k0) * devicePixelRatio;
  const fit = shown < image.width / 2 ? 0.5 : 1;
  const [width, height] = [image.width * fit, image.height * fit];
  if (sprite.width !== width) sprite.width = width;
  if (sprite.height !== height) sprite.height = height;
  Object.assign(sprite.style, { left: `${((1 - share) / 2) * 100}%`, width: `${share * 100}%` });
  const context = sprite.getContext("2d");
  // 2D コンテキストを取得できなくてもアニメーションを継続し、最終的に静止画を表示する
  if (!context) return;
  context.imageSmoothingQuality = "medium";
  context.clearRect(0, 0, width, height);
  context.drawImage(image, 0, 0, width, height);
}

/**
 * 平行投影カメラをパネル正面（HMD と同じ向き）に配置し、パネル上端の `LIFT_MM` 上からバー下端までが
 * ステージ（`width` × `height` px）に最大限収まるよう投影範囲を設定する。1px あたりの長さ（mm）を返す
 */
function aim(camera: OrthographicCamera, { panel, bar }: Scene, width: number, height: number) {
  // ランディングページから遷移したパネルがドッキング前に上昇する高さ（`LIFT_MM`）までステージ内に収め、
  // どちらの経路から開いても同じ構図にする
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
 * パネル内に表示するランディングページの本文カード（ブランドテーマの背景、円、フルロゴ）。ランディングページからの遷移時は
 * アニメーションを止めずに継続する。ロゴは再生中の要素をそのまま移設し、円はイントロ状態（`intro.ts`）に従って途中経過を引き継ぐ。
 * 直接アクセス時はイントロ完了済みの円と静止画のロゴを表示する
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
    // 開発時の StrictMode では要素を取り除かずにクリーンアップだけを実行するため、実際に DOM から外れたことを確認する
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
