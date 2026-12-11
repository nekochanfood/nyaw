import { animate, utils } from "animejs";
import { useEffect, useRef } from "react";

import { duration } from "@/motion/duration";
import { useTheme } from "@/theme";

/**
 * 映した画面から選んだ画像や文字をパネルの外へドラッグして VR ゲームへ送る動き（About ページの特徴のカルーセル）。
 * 中央の 4:5 領域に被写体を収めた 16:9 動画（apps/web/studio/forward/ の about。public/about/forward-<テーマ>.webm）を
 * object-cover で枠いっぱいに敷くため、4:5・1:1・16:9〜2:1 のどの比率でも左右端が切れても被写体が中央に収まる。
 *
 * ふだんは静止画（ポスター）を見せる。カルーセルで選ばれて画面内にある間だけ、静止画をフェードアウトさせて動画を始めから
 * ループ再生する。選ばれなくなるか画面外へ出たら再生を止め、静止画をフェードで戻す。動きを減らす設定では静止画のまま
 */
export function ForwardFilm({ active }: { active: boolean }) {
  const theme = useTheme();
  const rootRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const stillRef = useRef<HTMLImageElement>(null);
  /** 途中で離れたときに、静止画を戻すフェード */
  const back = useRef<{ cancel: () => void } | null>(null);

  useEffect(() => {
    const root = rootRef.current;
    const video = videoRef.current;
    const still = stillRef.current;
    if (!root || !video || !still) return;

    const motion =
      typeof matchMedia === "undefined" ? null : matchMedia("(prefers-reduced-motion: reduce)");
    let visible = typeof IntersectionObserver === "undefined";
    let disposed = false;
    let playing = false;
    let generation = 0;
    let fade: ReturnType<typeof animate> | null = null;

    const start = () => {
      if (playing || motion?.matches) return;
      const attempt = ++generation;
      playing = true;
      back.current?.cancel();
      fade?.cancel();
      video.currentTime = 0;
      // 再生できなければ（自動再生の制限など）、静止画のまま
      video
        .play()
        .then(() => {
          if (!playing || attempt !== generation || motion?.matches) return;
          fade = animate(still, { opacity: 0, duration: duration("normal"), ease: "out(2)" });
        })
        .catch(() => {
          if (!playing || attempt !== generation) return;
          playing = false;
          utils.set(still, { opacity: 1 });
        });
    };

    const stop = (immediate = false) => {
      if (!playing && !immediate) return;
      playing = false;
      fade?.cancel();
      video.pause();
      back.current?.cancel();
      if (immediate) {
        back.current = null;
        utils.set(still, { opacity: 1 });
      } else {
        back.current = animate(still, { opacity: 1, duration: duration("normal"), ease: "out(2)" });
      }
    };

    const syncPlayback = () => {
      if (disposed) return;
      if (motion?.matches) stop(true);
      else if (active && visible) start();
      else stop();
    };

    const observer =
      active && typeof IntersectionObserver !== "undefined"
        ? new IntersectionObserver(
            (entries) => {
              for (const entry of entries) {
                visible = entry.isIntersecting;
                syncPlayback();
              }
            },
            { threshold: 0.2 },
          )
        : null;
    observer?.observe(root);
    motion?.addEventListener("change", syncPlayback);
    syncPlayback();
    return () => {
      disposed = true;
      observer?.disconnect();
      motion?.removeEventListener("change", syncPlayback);
      stop(motion?.matches);
    };
  }, [active, theme]);

  if (!theme) return null;
  const media = "pointer-events-none absolute inset-0 size-full rounded-[inherit] object-cover";
  return (
    <div ref={rootRef} key={theme} aria-hidden className="absolute inset-0 rounded-[inherit]">
      <video
        ref={videoRef}
        src={`/about/forward-${theme}.webm`}
        poster={`/about/forward-${theme}.webp`}
        muted
        loop
        playsInline
        preload={active ? "auto" : "metadata"}
        disablePictureInPicture
        disableRemotePlayback
        className={media}
      />
      <img ref={stillRef} src={`/about/forward-${theme}.webp`} alt="" className={media} />
    </div>
  );
}
