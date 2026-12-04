import { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { OrthographicCamera, Quaternion, Scene as World, Vector3 } from "three";
import { CSS3DObject, CSS3DRenderer } from "three/addons/renderers/CSS3DRenderer.js";

import { BubbleField, useResetOnLeave } from "@/bubbles/Bubbles";
import { ease, type Handoff, MORPH_MS, resume } from "@/features/handoff";
import { loadScene, type Scene } from "@/features/scene";
import { useLocale } from "@/i18n/index";
import { introLogoClass } from "@/layout/IntroLogo";
import { Logo } from "@/layout/Logo";
import { reducedMotion } from "@/motion/reducedMotion";
import { useTheme } from "@/theme";
import { cx } from "@/ui/variants";

/** カメラから見る中心までの距離（mm）。平行投影なので見え方は変わらず、舞台がカメラの前に収まればよい */
const DISTANCE = 5000;
/** パネルとバーが舞台の幅と高さに占める割合の上限。下の見出しとボタンの分、高さは控えめにする */
const FIT = { x: 0.86, y: 0.72 };
/** パネルとバーの中心を、舞台の中心から上へずらす割合（舞台の高さに対して）。下の見出しとボタンから離す */
const RAISE = 0.05;
/** パネルの角の半径と、影のぼかし（mm）。アプリのパネルに合わせる */
const PANEL_RADIUS_MM = 24;
const PANEL_SHADOW_MM = 16;

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const clamp01 = (v: number) => Math.min(Math.max(v, 0), 1);

/**
 * 機能ページの舞台。three.js（CSS3DRenderer）でアプリのダッシュボードを組み、パネルにランディングページの本文のカードを
 * 映す。ナビゲーションバーとバーはアプリのキャプチャ（scene.ts）の絵。ランディングページから移ってきたとき（handoff）は、
 * パネルをカードと同じ位置と大きさから、3:2 にしながらダッシュボードの位置まで動かし、ナビゲーションバーとバーを出す。
 * 親いっぱいに広がる
 */
export function DashboardStage({ handoff }: { handoff: Handoff | null }) {
  const theme = useTheme();
  const locale = useLocale();
  const [scene, setScene] = useState<Scene | null>(handoff?.scene ?? null);
  useLayoutEffect(() => {
    if (!theme) return;
    let cancelled = false;
    loadScene(theme, locale).then(
      (next) => !cancelled && setScene(next),
      () => {},
    );
    return () => {
      cancelled = true;
    };
  }, [theme, locale]);
  return scene && <Stage scene={scene} handoff={handoff} />;
}

function Stage({ scene, handoff }: { scene: Scene; handoff: Handoff | null }) {
  const host = useRef<HTMLDivElement>(null);
  // three.js が動かすパネルの要素。中身（パネルの絵）は React がポータルで描く
  const [panel, setPanel] = useState<HTMLDivElement | null>(null);
  const latest = useRef(scene);
  const redraw = useRef(() => {});
  // テーマを替えたら、バーの絵を替えて描き直す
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
    panel.className = "overflow-hidden";
    panel.style.pointerEvents = "none";
    // バーとナビゲーションバーの絵
    const [bar, nav] = [0, 0].map(() => {
      const img = document.createElement("img");
      img.style.pointerEvents = "none";
      // 画像の幅を親の幅までにする基本のスタイル（Tailwind）を外す。狭い画面で舞台より広いバーが横に縮む
      img.style.maxWidth = "none";
      img.draggable = false;
      img.alt = "";
      return new CSS3DObject(img);
    });
    world.add(bar, nav);
    panelWorld.add(panelObject);

    const begin = performance.now();
    const animated = handoff !== null && !reducedMotion();

    const draw = (now: number) => {
      const { panel: to } = latest.current;
      const box = el.getBoundingClientRect();
      if (box.width === 0 || box.height === 0) return;
      for (const renderer of [plates, front]) renderer.setSize(box.width, box.height);
      // 1px あたりの長さ（mm）。平行投影なので、奥行きによらない
      const k0 = aim(camera, latest.current, box.width, box.height);

      // 3:2 にしたときの、パネルの要素の大きさ（px）。中のロゴの大きさは px で決まるので、もとのカードに収まる 3:2 にする
      const from = handoff?.card ?? box;
      const width = Math.min(from.width, from.height * 1.5);
      const end = { k: to.width / width, w: width, h: width / 1.5 };
      const t = animated ? ease(clamp01((now - begin) / MORPH_MS)) : 1;

      // 動き出しは、カメラに正対し、パネルと同じ奥行きで、カードとちょうど重なる面
      const dx = from.left + from.width / 2 - (box.left + box.width / 2);
      const dy = from.top + from.height / 2 - (box.top + box.height / 2);
      const start = new Vector3(dx * k0, -dy * k0, -DISTANCE)
        .applyQuaternion(camera.quaternion)
        .add(camera.position);

      panelObject.position.lerpVectors(start, new Vector3(...to.position), t);
      panelObject.quaternion.slerpQuaternions(
        camera.quaternion,
        new Quaternion(...to.orientation),
        t,
      );
      const k = lerp(k0, end.k, t);
      panelObject.scale.setScalar(k);
      Object.assign(panel.style, {
        width: `${lerp(from.width, end.w, t)}px`,
        height: `${lerp(from.height, end.h, t)}px`,
        // 帯の内側の角丸から、アプリのパネルの角丸へ
        borderRadius: `calc(var(--frame-radius) * ${1 - t} + ${(PANEL_RADIUS_MM / k) * t}px)`,
        boxShadow: `0 0 ${PANEL_SHADOW_MM / k}px rgb(0 0 0 / ${0.25 * t})`,
      });

      // ナビゲーションバーとバーは、パネルが近づいてから下から出る
      const u = clamp01((t - 0.4) / 0.6);
      for (const [object, plate] of [
        [bar, latest.current.bar],
        [nav, latest.current.nav],
      ] as const) {
        const img = object.element as HTMLImageElement;
        if (img.getAttribute("src") !== plate.src) img.src = plate.src;
        object.position.set(...plate.position).y -= 60 * (1 - u);
        Object.assign(img.style, {
          width: `${plate.width}px`,
          height: `${plate.height}px`,
          opacity: `${u}`,
        });
      }
      plates.render(world, camera);
      front.render(panelWorld, camera);
    };

    let frame = 0;
    const tick = (now: number) => {
      draw(now);
      if (now - begin < MORPH_MS) frame = requestAnimationFrame(tick);
    };
    draw(begin);
    redraw.current = () => draw(performance.now());
    // oxlint-disable-next-line react/set-state-in-effect -- three.js が作った要素へ中身を描く。描く前に入れるため、レイアウトのエフェクトで置く
    setPanel(panel);
    if (animated) frame = requestAnimationFrame(tick);
    const resize = new ResizeObserver(redraw.current);
    resize.observe(el);
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      for (const renderer of [plates, front]) renderer.domElement.remove();
      redraw.current = () => {};
    };
  }, [handoff]);

  return (
    // 横は舞台で切る（three.js の要素の箱は舞台より広い。機能ページの本文のカードは横を切らない）
    <div ref={host} aria-hidden className="pointer-events-none absolute inset-0 overflow-x-clip">
      {panel && createPortal(<LandingFace handoff={handoff} />, panel)}
    </div>
  );
}

/**
 * 平行投影のカメラを、パネルの正面（頭と同じ向き）に置き、パネルの上端からバーの下端までが舞台（width × height px）に
 * 大きく収まる範囲を写す。1px あたりの長さ（mm）を返す
 */
function aim(camera: OrthographicCamera, { panel, bar }: Scene, width: number, height: number) {
  const top = panel.position[1] + panel.height / 2;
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
  const theme = useTheme();
  const live = handoff?.logo ?? null;
  // テーマを切り替えたら、移したロゴの色は合わないので、静止画にする
  const showLive = live !== null && theme === live.theme;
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
      data-brand
      className="relative isolate grid h-full w-full place-items-center bg-card"
    >
      <BubbleField masked={handoff !== null} settled={handoff === null} />
      <div ref={box} className={introLogoClass}>
        <div className={cx("absolute inset-0", showLive && "invisible")}>
          <Logo className="h-full w-full" />
        </div>
      </div>
    </div>
  );
}
