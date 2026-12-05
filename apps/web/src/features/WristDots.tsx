import { useLocale } from "@/i18n/index";
import { useTheme } from "@/theme";

/**
 * アプリのテスト（apps/nyaw/crates/ui/tests/gpu/wrist_faces.rs）が書き出した wrist の文字盤（public/wrist/<テーマ>-<言語>/）
 * の枚数。デザイン、時刻、パーソナルカラーは 1 枚ずつ違う
 */
const COUNT = 18;
/** 文字盤の直径と、隣どうしの隙間（px）。どれも同じ大きさで、同じ隙間に並べる */
const SIZE = 120;
const GAP = 20;
/** 並べる行と列の数。枠より広く並べ、はみ出した分は枠で切る */
const ROWS = 9;
const COLS = 12;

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
 * 升ごとの文字盤の番号。隣（左と、上の行の 2 つ）と同じ番号が続かないようにする。上の行の 2 つは行のずれで変わるので、
 * 両側を含めた 3 つを避ける
 */
const CELLS = (() => {
  const next = random(0x6e796177);
  const cells: number[] = [];
  for (let i = 0; i < ROWS * COLS; i++) {
    const near = [cells[i - 1], cells[i - COLS - 1], cells[i - COLS], cells[i - COLS + 1]];
    let n = Math.floor(next() * COUNT);
    while (near.includes(n)) n = (n + 1) % COUNT;
    cells.push(n);
  }
  return cells;
})();

/**
 * wrist の文字盤を水玉のように並べた絵（機能ページの特徴のカルーセル）。行ごとに半分ずらし、行の間を詰めて、どの隣とも同じ
 * 隙間にする（六角形の並び）。文字盤は行ごとに 45° と -45° に交互に傾ける。テーマと言語はサイトのものに合わせる。親いっぱいに
 * 広がり、横は中央から、縦は枠の上端から並べる（見えている 1 行目が 45° になる）
 */
export function WristDots() {
  const theme = useTheme();
  const locale = useLocale();
  if (!theme) return null;
  const pitch = SIZE + GAP;
  const rowPitch = (pitch * Math.sqrt(3)) / 2;
  return (
    <div className="pointer-events-none absolute inset-0 overflow-hidden rounded-[inherit]">
      <div
        className="absolute left-1/2"
        style={{
          width: COLS * pitch + pitch / 2,
          height: (ROWS - 1) * rowPitch + SIZE,
          top: GAP,
          translate: "-50% 0",
        }}
      >
        {CELLS.map((n, i) => {
          const row = Math.floor(i / COLS);
          const col = i % COLS;
          return (
            <img
              key={i}
              src={`/wrist/${theme}-${locale}/${n}.png`}
              alt=""
              draggable={false}
              className="absolute max-w-none"
              style={{
                width: SIZE,
                height: SIZE,
                left: col * pitch + (row % 2) * (pitch / 2),
                top: row * rowPitch,
                rotate: row % 2 ? "-45deg" : "45deg",
              }}
            />
          );
        })}
      </div>
    </div>
  );
}
