import { useLocale } from "@/i18n/index";
import { useTheme } from "@/theme";

/**
 * アプリを動かして撮った wrist の文字盤（apps/web/studio/features.toml の wrist。public/wrist/<テーマ>-<言語>/）
 * の枚数。デザイン、時刻、パーソナルカラーは 1 枚ずつ違う
 */
const COUNT = 18;
/** 文字盤の番号ごとのデザイン（features.toml の撮る順）。同じデザインは色と時刻を変えて 2 枚ずつある */
export const DESIGNS = [
  "terminal",
  "gauge",
  "dots",
  "dress",
  "dress",
  "minimal",
  "gauge",
  "lcd",
  "flip",
  "terminal",
  "minimal",
  "railway",
  "ring",
  "dots",
  "railway",
  "lcd",
  "flip",
  "ring",
];
/** 文字盤の直径に対する、隣どうしの隙間と、枠の上下の余白の割合 */
const GAP = 1 / 6;
/** 並べる行の数（枠の高さに収める）と列の数（いちばん横長の 2:1 の枠より広く並べ、はみ出した分は枠で切る） */
export const ROWS = 3;
export const COLS = 9;

/** 升の位置（真ん中の升を 0 とし、隣どうしの間隔を 1 とする）。行ごとに半分ずらし、行の間を詰める */
export function place(i: number) {
  const row = Math.floor(i / COLS);
  // 半分ずらすのは、真ん中の行から 1 つおきの行（真ん中の文字盤が枠の中央に来る）
  const fromMiddle = row - (ROWS - 1) / 2;
  return {
    row,
    x: (i % COLS) - (COLS - 1) / 2 + (Math.abs(fromMiddle) % 2) / 2,
    y: (fromMiddle * Math.sqrt(3)) / 2,
  };
}

/** 決まった種から作る乱数（mulberry32）。サーバーとブラウザで同じ並びにする */
function random(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * 升ごとの文字盤の番号。隣（左と、上の行の 2 つ）と同じデザインが並ばないようにする（色と時刻が違っても同じ時計に見える）。
 * 上の行の 2 つは行のずれで変わるので、両側を含めた 3 つを避ける
 */
export const CELLS = (() => {
  const next = random(0x6e796177);
  const cells: number[] = [];
  for (let i = 0; i < ROWS * COLS; i++) {
    const near = [cells[i - 1], cells[i - COLS - 1], cells[i - COLS], cells[i - COLS + 1]].map(
      (n) => n !== undefined && DESIGNS[n],
    );
    let n = Math.floor(next() * COUNT);
    while (near.includes(DESIGNS[n])) n = (n + 1) % COUNT;
    cells.push(n);
  }
  return cells;
})();

/**
 * wrist の文字盤を水玉のように並べた絵（機能ページの特徴のカルーセル）。行ごとに半分ずらし、行の間を詰めて、どの隣とも同じ
 * 隙間にする（六角形の並び）。文字盤は行ごとに 45° と -45° に交互に傾ける。大きさは 3 行が枠の高さに収まるように決め
 * （枠を container にして cqh で測る）、真ん中の行と列を枠の上下左右の中央に置く。テーマと言語はサイトのものに合わせる
 */
export function WristDots() {
  const theme = useTheme();
  const locale = useLocale();
  if (!theme) return null;
  // 直径を 1 とした高さ: 行の間（ROWS - 1 回）、最後の行の直径、上下の余白
  const size = 100 / (((ROWS - 1) * (1 + GAP) * Math.sqrt(3)) / 2 + 1 + 2 * GAP);
  const pitch = size * (1 + GAP);
  const cqh = (v: number) => `${v}cqh`;
  return (
    <div
      className="pointer-events-none absolute inset-0 overflow-hidden rounded-[inherit]"
      style={{ containerType: "size" }}
    >
      {CELLS.map((n, i) => {
        const { row, x, y } = place(i);
        return (
          <img
            key={i}
            src={`/wrist/${theme}-${locale}/${n}.png`}
            alt=""
            draggable={false}
            className="absolute max-w-none"
            style={{
              width: cqh(size),
              height: cqh(size),
              left: `calc(50cqw + ${cqh(x * pitch - size / 2)})`,
              top: `calc(50cqh + ${cqh(y * pitch - size / 2)})`,
              rotate: row % 2 ? "-45deg" : "45deg",
            }}
          />
        );
      })}
    </div>
  );
}
