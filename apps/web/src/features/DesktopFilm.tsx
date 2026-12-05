import { animate, utils } from "animejs";
import { useEffect, useRef } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { useTheme } from "@/theme";

/**
 * ダッシュボードを開き、モニターのボタンでデスクトップを映す動き（機能ページの特徴のカルーセル）。アプリを動かして撮った
 * 動画（apps/web/studio/features.toml の desktop。public/features/desktop-<テーマ>.mp4）で、地の色はカードと同じ。
 *
 * ふだんは静止画（動画の最後のコマと同じ絵）を見せる。カルーセルで選ばれるたびに、静止画をフェードアウトさせて動画を
 * 始めから流し、流し終えたら静止画に差し替える（同じ絵なので、差し替えは見えない）。再生の途中でカルーセルが動いたら、
 * 動画を止めて静止画をフェードで戻す。
 * 動きを減らす設定では静止画のまま。親いっぱいに広がり、縦横比を保って中央に収まる
 */
export function DesktopFilm({ active }: { active: boolean }) {
  const theme = useTheme();
  const videoRef = useRef<HTMLVideoElement>(null);
  const stillRef = useRef<HTMLImageElement>(null);
  /** 再生の途中で離れたときに、静止画を戻すフェード */
  const back = useRef<{ cancel: () => void } | null>(null);
  useEffect(() => {
    const video = videoRef.current;
    const still = stillRef.current;
    if (!video || !still || !active || reducedMotion()) return;
    back.current?.cancel();
    const show = () => utils.set(still, { opacity: 1 });
    video.currentTime = 0;
    video.addEventListener("ended", show);
    const fade = animate(still, { opacity: 0, duration: duration("normal"), ease: "out(2)" });
    // 再生できなければ（自動再生の制限など）、静止画のまま
    video.play().catch(() => {
      fade.cancel();
      show();
    });
    return () => {
      fade.cancel();
      video.removeEventListener("ended", show);
      // 流し終えていれば静止画はもう出ている。途中で離れたら、動画を止めて静止画をフェードで戻す
      if (video.ended) return;
      video.pause();
      back.current = animate(still, { opacity: 1, duration: duration("normal"), ease: "out(2)" });
    };
  }, [active, theme]);
  if (!theme) return null;
  const media = "pointer-events-none absolute inset-0 size-full rounded-[inherit] object-contain";
  return (
    <div key={theme} aria-hidden className="absolute inset-0 rounded-[inherit]">
      <video
        ref={videoRef}
        src={`/features/desktop-${theme}.mp4`}
        muted
        playsInline
        preload="auto"
        disablePictureInPicture
        disableRemotePlayback
        className={media}
      />
      <img ref={stillRef} src={`/features/desktop-${theme}.webp`} alt="" className={media} />
    </div>
  );
}
