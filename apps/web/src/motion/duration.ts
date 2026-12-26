/** トークンの時間の名前（durations.json の duration-ms） */
export type Duration = "fast" | "quick" | "normal" | "slow";

/**
 * トークンの時間（ms）。tokens.css の `--duration-*` を読むので、CSS のトランジションと同じ値になる。
 * UI の状態の切り替え（ポップアップの出入り、パネルの切り替え）に使う。ページの演出（入場、スクロールに
 * 連動する動き）の時間は、それぞれの動きが持つ。
 */
export function duration(name: Duration) {
  // トークンは `:root` で1度だけ決まり変化しないため、取得できた値をキャッシュする。毎回読むと再描画待ちのスタイルを
  // 強制計算させ、アニメーション途中のフレームが遅れる。読み取れない（スタイルシート未適用）うちはキャッシュしない
  let ms = read.get(name);
  if (ms === undefined) {
    ms = toMs(getComputedStyle(document.documentElement).getPropertyValue(`--duration-${name}`));
    if (ms > 0) read.set(name, ms);
  }
  return ms;
}

const read = new Map<Duration, number>();

/**
 * CSS の時間値（`200ms`、`.2s`）を ms に変換する。解釈できない値は0とする。本番ビルドは CSS を圧縮して `200ms` を `.2s` に
 * 書き換えるため、数値だけでなく単位を見て換算する（開発サーバーは圧縮しないため、ローカルでは違いが現れない）
 */
export function toMs(value: string) {
  const n = parseFloat(value) || 0;
  return value.trim().endsWith("ms") ? n : n * 1000;
}
