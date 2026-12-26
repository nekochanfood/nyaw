/** 表示・展開時のスプライトアニメーションデータ */
export interface Strip {
  /** デコード済みのフレーム配列。描画時のデコードが不要なためアニメーション中にフレーム落ちしない */
  frames: ImageBitmap[];
  /** フレーム幅のパネル画像幅に対する割合。左右の透明余白をトリミングした画像は1未満となり中央に配置する */
  share: number;
}

/** 画像のピクセルサイズ */
export interface Size {
  width: number;
  height: number;
}

/** 縦結合スプライト画像のフレーム数と幅の割合を算出する。1フレームの高さは同一パネルの静止画（`full`）と同じ */
export const stripLayout = (sheet: Size, full: Size) => ({
  count: Math.max(1, Math.round(sheet.height / full.height)),
  share: sheet.width / full.width,
});
