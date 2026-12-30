import { mediaLocale } from "@/about/mediaLocale";
import { useLocale } from "@/i18n/index";

/**
 * アプリを実行して撮影した手首の時計の文字盤画像（`apps/web/studio/about.toml` の `wrist`、`public/wrist/light-<言語>/`）
 * の枚数。デザイン・時刻・パーソナルカラーは1枚ずつ異なる
 */
const COUNT = 20;
/** 文字盤インデックスごとのデザイン（`about.toml` の撮影順）。同一デザインは色と時刻を変えて2枚ずつ存在する */
export const DESIGNS = [
  "terminal",
  "radar",
  "zoom",
  "antique",
  "edge",
  "chronometer",
  "sky",
  "tape",
  "orbit",
  "2024",
  "zoom",
  "terminal",
  "chronometer",
  "tape",
  "antique",
  "radar",
  "edge",
  "orbit",
  "sky",
  "2024",
];
/** 文字盤の直径に対する隣接間隔および枠上下の余白比率 */
const GAP = 1 / 6;
/** 配置する行数（枠の高さに収める）と列数（最横長 2:1 の枠より広く配置し、はみ出しは枠でクリッピングする） */
export const ROWS = 3;
export const COLS = 9;

/** セル座標を返す（中央セルを0、隣接間隔を1とする）。行ごとに半セルずらし、行間を六角格子状に詰める */
export function place(i: number) {
  const row = Math.floor(i / COLS);
  // 半セルずらすのは中央行から1行おきの行（中央の文字盤が枠の中央に来るようにする）
  const fromMiddle = row - (ROWS - 1) / 2;
  return {
    row,
    x: (i % COLS) - (COLS - 1) / 2 + (Math.abs(fromMiddle) % 2) / 2,
    y: (fromMiddle * Math.sqrt(3)) / 2,
  };
}

/** 固定シードの擬似乱数生成器（mulberry32）。サーバーとブラウザーで同一配置にする */
function random(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * セルごとの文字盤インデックス。隣接セル（左および上行の2つ）と同一デザインが並ばないようにする（色や時刻が異なっても
 * 同じ時計に見えるため）。上行の2つは行オフセットにより変化するため、左右を含めた3セルを回避対象とする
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
 * 手首の時計の文字盤をドット状に敷き詰めたビジュアル（About ページの特徴カルーセル）。行ごとに半セルずらして行間を詰め、
 * どの隣接セルとも等間隔の六角格子配置にする。文字盤は行ごとに45°と-45°へ交互に回転させる。サイズは3行が枠高に収まるよう
 * 算出し（枠を `container` にして `cqh` で指定）、中央の行・列を枠の上下左右中央に配置する。ロケールはサイト設定に合わせる
 */
export function WristDots() {
  const locale = useLocale();
  // 直径を1とした総高さ: 行間（`ROWS - 1` 回）、最終行の直径、上下の余白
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
            src={`/wrist/light-${mediaLocale(locale)}/${n}.webp`}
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
