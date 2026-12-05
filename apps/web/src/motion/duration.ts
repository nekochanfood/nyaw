/** トークンの時間の名前（durations.json の duration-ms） */
export type Duration = "fast" | "quick" | "normal" | "slow";

/**
 * トークンの時間（ms）。tokens.css の `--duration-*` を読むので、CSS のトランジションと同じ値になる。
 * UI の状態の切り替え（ポップアップの出入り、パネルの切り替え）に使う。ページの演出（入場、スクロールに
 * 連動する動き）の時間は、それぞれの動きが持つ。
 */
export function duration(name: Duration) {
  // トークンは :root に 1 度だけ決まり、変わらないので、読めた値を覚えておく。毎回読むと、描き直しを待つスタイルを
  // その場で計算させて、動きの途中のフレームが遅れる。読めない（スタイルシートがまだない）うちは覚えない
  let ms = read.get(name);
  if (ms === undefined) {
    ms = toMs(getComputedStyle(document.documentElement).getPropertyValue(`--duration-${name}`));
    if (ms > 0) read.set(name, ms);
  }
  return ms;
}

const read = new Map<Duration, number>();

/**
 * CSS の時間の値（`200ms`、`.2s`）を ms にする。読めない値は 0。本番のビルドは CSS を圧縮して `200ms` を `.2s` に
 * 書き換えるので、数値だけを読まずに単位を見て換算する（開発サーバーは圧縮しないので、手元では違いが現れない）
 */
export function toMs(value: string) {
  const n = parseFloat(value) || 0;
  return value.trim().endsWith("ms") ? n : n * 1000;
}
