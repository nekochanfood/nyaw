import { animate, utils } from "animejs";
import { useEffect, useRef } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * ダッシュボードを開き、モニターボタンでデスクトップをミラーリングする動画コンポーネント（About ページの特徴カルーセル）。
 * アプリを実行して録画した動画（`apps/web/studio/about.toml` の `desktop`、`public/about/desktop-light.webm`）で、
 * 背景色はカードと同一。
 *
 * 通常時は静止画（動画の最終フレームと同じ画像）を表示する。カルーセルで選択されるたびに動画を先頭から再生し、
 * 再生開始後に静止画をフェードアウトさせ、再生完了時に静止画へ切り替える（同一画像のため切り替えは見えない）。
 * 再生途中でカルーセルが切り替わった場合は動画を停止し、静止画をフェードインで戻す。
 * アニメーション軽減設定時は静止画のまま表示する。親要素いっぱいに広がり、アスペクト比を保って中央に収まる
 */
export function DesktopFilm({ active }: { active: boolean }) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const stillRef = useRef<HTMLImageElement>(null);
  /** 再生途中で非アクティブになった際に静止画を戻すフェードアニメーション */
  const back = useRef<{ cancel: () => void } | null>(null);
  useEffect(() => {
    const video = videoRef.current;
    const still = stillRef.current;
    if (!video || !still || !active || reducedMotion()) return;
    back.current?.cancel();
    const show = () => utils.set(still, { opacity: 1 });
    let fade: ReturnType<typeof animate> | undefined;
    let cancelled = false;
    video.currentTime = 0;
    video.addEventListener("ended", show);
    // 静止画は動画が先頭フレームから再生開始されてからフェードアウトする。先に消すと、シークや読み込みが完了していない
    // 動画（前回再生の最終フレームや未描画領域）が一瞬見えてしまう。自動再生制限等で再生できない場合は静止画のまま維持する
    video
      .play()
      .then(() => {
        if (!cancelled)
          fade = animate(still, { opacity: 0, duration: duration("normal"), ease: "out(2)" });
      })
      .catch(() => {
        if (!cancelled) show();
      });
    return () => {
      cancelled = true;
      fade?.cancel();
      video.removeEventListener("ended", show);
      // 再生完了済みなら静止画が既に表示されている。途中で非アクティブになった場合は動画を停止して静止画をフェードインする
      if (video.ended) return;
      video.pause();
      back.current = animate(still, { opacity: 1, duration: duration("normal"), ease: "out(2)" });
    };
  }, [active]);
  const media = "pointer-events-none absolute inset-0 size-full rounded-[inherit] object-contain";
  return (
    <div aria-hidden className="absolute inset-0 rounded-[inherit]">
      <video
        ref={videoRef}
        src={`/about/desktop-light.webm`}
        muted
        playsInline
        preload="auto"
        disablePictureInPicture
        disableRemotePlayback
        className={media}
      />
      <img ref={stillRef} src={`/about/desktop-light.webp`} alt="" className={media} />
    </div>
  );
}
