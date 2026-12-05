/**
 * 帯と同じ色の地のページ（機能、ダウンロード）で、スクロールした中身が帯の内側の上端で急に切れないよう、帯の色へ
 * 溶かす（styles.css の .scroll-fade）。帯は上辺だけになる（[data-frame-band]）ので、画面の幅いっぱいに掛ける
 */
export function ScrollFade() {
  return (
    <div
      aria-hidden
      className="pointer-events-none sticky top-(--frame-top) z-10 ml-[calc(50%-50vw)] h-0 w-screen"
    >
      <div className="scroll-fade h-16 md:h-24" />
    </div>
  );
}
