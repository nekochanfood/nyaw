import { useEffect, useRef } from "react";

import { reducedMotion } from "@/motion/reducedMotion";
import { useTheme } from "@/theme";

/**
 * ダッシュボードを開き、モニターのボタンでデスクトップを映す動き（機能ページの特徴のカルーセル）。アプリを動かして撮った
 * 動画（apps/web/studio/features.toml の desktop。public/features/desktop-<テーマ>.mp4）で、地の色はカードと同じ。
 * 選ばれるたびに始めから 1 回だけ流し、最後の絵（poster と同じ）で止める。選ばれていない間と、動きを減らす設定では
 * 最後の絵を見せる。親いっぱいに広がり、縦横比を保って中央に収まる
 */
export function DesktopFilm({ active }: { active: boolean }) {
  const theme = useTheme();
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    if (active && !reducedMotion()) {
      video.currentTime = 0;
      video.play().catch(() => {});
      return;
    }
    video.pause();
    // 途中で離れたら、最後の絵に飛ばす（まだ長さが分からなければ poster のまま）
    if (Number.isFinite(video.duration)) video.currentTime = video.duration;
  }, [active, theme]);
  if (!theme) return null;
  return (
    <video
      ref={ref}
      key={theme}
      src={`/features/desktop-${theme}.mp4`}
      poster={`/features/desktop-${theme}.webp`}
      aria-hidden
      muted
      playsInline
      preload="auto"
      disablePictureInPicture
      disableRemotePlayback
      className="pointer-events-none absolute inset-0 size-full rounded-[inherit] object-contain"
    />
  );
}
