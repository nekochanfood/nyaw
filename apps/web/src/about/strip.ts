/** 出る・開くときの絵の移り変わり */
export interface Strip {
  /** 展開済みのコマ。描くときに展開が要らないので、動いている間にフレームが落ちない */
  frames: ImageBitmap[];
  /** コマの幅の、パネルの絵の幅に対する割合。左右の透明な余白を落とした絵は 1 より小さく、中央に置く */
  share: number;
}

/** 絵の画素数 */
export interface Size {
  width: number;
  height: number;
}

/** 縦に並べた移り変わりの絵のコマ数と、コマの幅の割合。1 コマの高さは、同じパネルの静止画（full）と同じ */
export const stripLayout = (sheet: Size, full: Size) => ({
  count: Math.max(1, Math.round(sheet.height / full.height)),
  share: sheet.width / full.width,
});
