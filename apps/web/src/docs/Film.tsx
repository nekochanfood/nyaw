import { Pause } from "@phosphor-icons/react/dist/csr/Pause";
import { Play } from "@phosphor-icons/react/dist/csr/Play";
import { useEffect, useRef, useState } from "react";

import { useT } from "@/i18n/index";
import { reducedMotion } from "@/motion/reducedMotion";
import { useTheme } from "@/theme";

/**
 * ドキュメント本文に載せる動画（`public/features/<名前>-<テーマ>.webm` と静止画の `<名前>-<テーマ>.webp`）。
 * カードで包まず角丸を継承してそのまま配置し、サイトのテーマに合うほうを無音で自動ループ再生する。
 * 右下にアイコンのみの丸い再生／一時停止ボタンを置く。動きを減らす設定では一時停止（静止画）から始め、ボタンで再生できる
 */
export function Film({
  name,
  alt,
  width,
  height,
}: {
  name: string;
  alt: string;
  width: number;
  height: number;
}) {
  const t = useT("docs");
  const theme = useTheme();
  const videoRef = useRef<HTMLVideoElement>(null);
  const pausedRef = useRef<boolean | null>(null);
  const [pausedByUser, setPausedByUser] = useState<boolean | null>(null);
  const [playing, setPlaying] = useState(false);

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    let active = true;

    const onPlay = () => setPlaying(true);
    const onPause = () => setPlaying(false);
    setPlaying(!video.paused);
    video.addEventListener("play", onPlay);
    video.addEventListener("pause", onPause);

    const shouldAutoPlay = pausedByUser === null ? !reducedMotion() : !pausedByUser;
    if (!shouldAutoPlay) {
      video.pause();
      return () => {
        active = false;
        video.removeEventListener("play", onPlay);
        video.removeEventListener("pause", onPause);
      };
    }

    if (typeof IntersectionObserver === "undefined") {
      video.play().catch(() => {});
      return () => {
        active = false;
        video.removeEventListener("play", onPlay);
        video.removeEventListener("pause", onPause);
        video.pause();
      };
    }

    const observer = new IntersectionObserver(
      (entries) => {
        if (!active || pausedRef.current === true) return;
        for (const entry of entries) {
          if (entry.isIntersecting) {
            video.play().catch(() => {});
          } else {
            video.pause();
          }
        }
      },
      { threshold: 0.2 },
    );
    observer.observe(video);
    return () => {
      active = false;
      observer.disconnect();
      video.removeEventListener("play", onPlay);
      video.removeEventListener("pause", onPause);
      video.pause();
    };
  }, [theme, pausedByUser]);

  const toggle = () => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      pausedRef.current = false;
      setPausedByUser(false);
      video.play().catch(() => {});
    } else {
      pausedRef.current = true;
      setPausedByUser(true);
      video.pause();
    }
  };

  const mediaClass = "m-0! block size-full object-cover";

  return (
    <figure className="my-6">
      <div
        className="relative mx-auto w-full overflow-hidden rounded-(--radius-xl)"
        style={{ maxWidth: width, aspectRatio: `${width} / ${height}` }}
      >
        {theme ? (
          <>
            <video
              key={theme}
              ref={videoRef}
              src={`/features/${name}-${theme}.webm`}
              poster={`/features/${name}-${theme}.webp`}
              aria-label={alt}
              width={width}
              height={height}
              muted
              loop
              playsInline
              preload="metadata"
              disablePictureInPicture
              disableRemotePlayback
              className={mediaClass}
            />
            <button
              type="button"
              onClick={toggle}
              aria-label={playing ? t("film_pause") : t("film_play")}
              className="absolute right-3 bottom-3 grid size-9 cursor-pointer place-items-center rounded-full border border-neutral-border-subtle bg-card text-neutral-text shadow-sm transition-colors hover:bg-control-on-background focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            >
              {playing ? (
                <Pause weight="fill" className="size-4" aria-hidden />
              ) : (
                <Play weight="fill" className="-translate-x-[0.5px] size-4" aria-hidden />
              )}
            </button>
          </>
        ) : (
          (["light", "dark"] as const).map((t) => (
            <img
              key={t}
              src={`/features/${name}-${t}.webp`}
              alt={alt}
              width={width}
              height={height}
              loading="lazy"
              decoding="async"
              className={`${mediaClass} ${t === "light" ? "dark:hidden" : "hidden dark:block"}`}
            />
          ))
        )}
      </div>
    </figure>
  );
}
