import type { CSSProperties } from "react";

import { PANEL_RADIUS_MM, PANEL_SHADOW_MM, useScene } from "@/features/scene";

/** 枠に占める割合の上限（幅と高さ） */
const FIT = 0.86;

/**
 * アプリのダッシュボードを正面から見た 1 枚の絵（機能ページの特徴のカルーセル）。デスクトップの画面をはめた場面の
 * キャプチャ（scene.ts の desktop）から、ミラーリングのパネル、ナビゲーションバー、バーを並べ、パネルに screen の画像を映す。
 * パネルは下端をそろえたまま screen の縦横比にする。three.js は使わず、平行投影の正面の並びを、場面の外枠に対する割合で
 * 置く。親いっぱいに広がり、その中央に収まる大きさで置く（親の大きさを container query で測る）
 */
export function DashboardShot({ screen, aspect }: { screen: string; aspect: number }) {
  const scene = useScene(null, "desktop");
  if (!scene) return null;
  const { panel, nav, bar } = scene;
  const height = panel.width / aspect;
  const bottom = panel.position[1] - panel.height / 2;
  const face = {
    width: panel.width,
    height,
    position: [panel.position[0], bottom + height / 2],
  };
  // 場面の外枠（mm）。パネルは影の分を足す
  const parts = [
    { ...face, width: face.width + PANEL_SHADOW_MM * 2, height: face.height + PANEL_SHADOW_MM * 2 },
    nav,
    bar,
  ];
  const left = Math.min(...parts.map((p) => p.position[0] - p.width / 2));
  const right = Math.max(...parts.map((p) => p.position[0] + p.width / 2));
  const top = Math.max(...parts.map((p) => p.position[1] + p.height / 2));
  const low = Math.min(...parts.map((p) => p.position[1] - p.height / 2));
  const [w, h] = [right - left, top - low];
  // 場面の中の 1 枚の箱を、外枠に対する割合で置く
  const place = (p: { width: number; height: number; position: number[] }): CSSProperties => ({
    position: "absolute",
    left: `${((p.position[0] - p.width / 2 - left) / w) * 100}%`,
    top: `${((top - (p.position[1] + p.height / 2)) / h) * 100}%`,
    width: `${(p.width / w) * 100}%`,
    height: `${(p.height / h) * 100}%`,
  });
  // mm を、場面の幅に対する長さにする（場面を container にして cqw で測る）
  const cqw = (mm: number) => `${(mm / w) * 100}cqw`;

  return (
    <div
      className="pointer-events-none absolute inset-0 flex items-center justify-center"
      style={{ containerType: "size" }}
    >
      <div
        className="relative"
        style={{
          width: `min(${FIT * 100}cqw, ${FIT * 100 * (w / h)}cqh)`,
          aspectRatio: `${w} / ${h}`,
          containerType: "inline-size",
        }}
      >
        <img
          src={screen}
          alt=""
          draggable={false}
          className="object-cover"
          style={{
            ...place(face),
            borderRadius: cqw(PANEL_RADIUS_MM),
            boxShadow: `0 0 ${cqw(PANEL_SHADOW_MM)} rgb(0 0 0 / 0.25)`,
          }}
        />
        {[nav, bar].map((plate) => (
          <img
            key={plate.src}
            src={plate.src}
            alt=""
            draggable={false}
            className="max-w-none"
            style={place(plate)}
          />
        ))}
      </div>
    </div>
  );
}
