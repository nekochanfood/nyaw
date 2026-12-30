/**
 * アプリのスタイル選択画面（apps/nyaw/crates/ui/src/prefs/style.rs）と同じ
 * イマーシブ／コンパクトの Lottie アニメーションを `lottie-web` 互換 JSON として生成する。
 */

export type DashboardStyleName = "immersive" | "compact";

export const STYLE_LOTTIE_WIDTH = 240;
export const STYLE_LOTTIE_HEIGHT = 176;
const FPS = 60;
const LOOP = 240;
const CLOSE = 108;
const OPEN = 138;

type Rgba = [number, number, number, number];
type Keyframe = {
  t: number;
  s: number[];
  o?: { x: number[]; y: number[] };
  i?: { x: number[]; y: number[] };
};

const LINEAR = { o: { x: [0], y: [0] }, i: { x: [1], y: [1] } };
const still = <T>(k: T) => ({ a: 0, k });

/** OKLCH（0..1, 0.., deg）を sRGB（0..1）へ変換する */
function oklch(l: number, c: number, h: number): Rgba {
  const rad = (h * Math.PI) / 180;
  const a = c * Math.cos(rad);
  const b = c * Math.sin(rad);

  const l_ = l + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = l - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = l - 0.0894841775 * a - 1.291485548 * b;

  const l3 = l_ * l_ * l_;
  const m3 = m_ * m_ * m_;
  const s3 = s_ * s_ * s_;

  const rLin = +4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
  const gLin = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
  const bLin = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3;

  const gamma = (x: number) => {
    const clamped = Math.min(1, Math.max(0, x));
    return clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055;
  };
  return [gamma(rLin), gamma(gLin), gamma(bLin), 1];
}

// apps/nyaw/crates/design/tokens.json のライトテーマ配色
const LIGHT_THEME = {
  accent: oklch(0.6493, 0.193, 251.78),
  background: oklch(0.9551, 0, 0),
  card: [1, 1, 1, 1] as Rgba,
  control: oklch(0.931, 0, 0),
  sidebar: oklch(0.9067, 0, 0),
  track: oklch(0.61, 0, 0),
  onAccent: [1, 1, 1, 1] as Rgba,
  white: [1, 1, 1, 1] as Rgba,
  black: [0, 0, 0, 1] as Rgba,
};

/** GPUI SpringConfig::new(440, 28, 1) のステップ応答（初期値0、目標100） */
function springResponse(time: number): number {
  const stiffness = 440;
  const damping = 28;
  const w0 = Math.sqrt(stiffness);
  const zeta = damping / (2 * w0);
  const decay = zeta * w0;
  const wd = w0 * Math.sqrt(1 - zeta * zeta);
  const exp = Math.exp(-decay * time);
  const sin = Math.sin(wd * time);
  const cos = Math.cos(wd * time);
  const p00 = exp * (cos + (decay * sin) / wd);
  return 100 * (1 - p00);
}

/** キーフレーム列に `lottie-web` 必須の線形補間制御点（o / i）を付与する */
function animatedKeys(list: [number, number[]][]) {
  const k: Keyframe[] = list.map(([t, s], index) =>
    index === list.length - 1 ? { t, s } : { t, s, ...LINEAR },
  );
  return { a: 1, k };
}

function shape(
  color: Rgba,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
  angle: number,
) {
  return {
    ty: "gr",
    it: [
      { ty: "rc", d: 1, p: still([0, 0]), s: still([w, h]), r: still(radius) },
      { ty: "fl", c: still([color[0], color[1], color[2], 1]), o: still(100 * color[3]), r: 1 },
      {
        ty: "tr",
        a: still([0, 0]),
        p: still([x, y]),
        s: still([100, 100]),
        r: still(angle),
        o: still(100),
      },
    ],
  };
}

function buildLayer(
  ind: number,
  style: DashboardStyleName,
  shapes: ReturnType<typeof shape>[],
  origin: [number, number],
  rank: number | null,
) {
  let scale: Record<string, unknown>;
  if (rank === null) {
    scale = still([100, 100, 100]);
  } else {
    const delay = rank * 0.03 * FPS;
    const points: [number, number[]][] = [[0, [100, 100, 100]]];
    for (const [start, opening] of [
      [CLOSE, false],
      [OPEN + delay, true],
    ] as const) {
      for (let i = 0; i <= 30; i += 1) {
        const t = i / FPS;
        let s: number;
        if (opening) {
          s = i === 30 ? 100 : springResponse(t);
        } else if (i === 0) {
          s = 100;
        } else if (style === "compact") {
          s = springResponse(Math.max(0, 0.45 - t) * 0.6);
        } else {
          s = Math.max(0, 100 - springResponse(t));
        }
        points.push([start + i, [s, s, 100]]);
        if (!opening && s === 0) break;
      }
    }
    scale = animatedKeys(points);
  }
  return {
    ddd: 0,
    ind,
    ty: 4,
    sr: 1,
    ao: 0,
    ip: 0,
    op: LOOP,
    st: 0,
    bm: 0,
    ks: {
      a: still([0, 0, 0]),
      p: still([origin[0], origin[1], 0]),
      s: scale,
      r: still(0),
      o: still(100) as Record<string, unknown>,
    },
    shapes,
  };
}

/** 指定したスタイルの Lottie JSON オブジェクトを返す */
export function buildStyleLottie(style: DashboardStyleName): Record<string, unknown> {
  const { accent, background, card, control, sidebar, track, onAccent, white, black } = LIGHT_THEME;
  const layers: ReturnType<typeof buildLayer>[] = [];
  let ind = 1;
  const pushLayer = (
    shapes: ReturnType<typeof shape>[],
    origin: [number, number],
    rank: number | null,
  ) => {
    const l = buildLayer(ind++, style, shapes, origin, rank);
    layers.push(l);
    return l;
  };

  if (style === "immersive") {
    const origin: [number, number] = [120, 154];
    const panel = [shape(accent, -74, -92, 3, 14, 1.5, 0)];
    for (const [i, width] of [26, 30, 22, 28].entries()) {
      panel.push(shape(control, -68 + width / 2, -112 + i * 20, width, 5, 2.5, 0));
    }
    for (const [y, on] of [
      [-116, true],
      [-82, false],
      [-48, true],
    ] as const) {
      const [tr, knob, x] = on ? [accent, onAccent, 62] : [track, card, 52];
      panel.push(shape(knob, x, y, 8, 8, 4, 0));
      panel.push(shape(tr, 57, y, 22, 12, 6, 0));
      panel.push(shape(card, 25, y, 96, 28, 6, 0));
    }
    panel.push(shape(sidebar, -55, -82, 50, 120, 11, 0));
    panel.push(shape(sidebar, -40, -82, 20, 120, 0, 0));
    panel.push(shape(background, 0, -82, 160, 120, 11, 0));

    const active = pushLayer([shape(accent, 20, 0, 16, 16, 8, 0)], origin, null);
    active.ks.o = animatedKeys([
      [0, [100]],
      [CLOSE, [100]],
      [CLOSE + 9, [0]],
      [OPEN, [0]],
      [OPEN + 9, [100]],
    ]);

    const bar: ReturnType<typeof shape>[] = [];
    for (const [i, x] of [-58, -30, -2, 20, 39, 58].entries()) {
      bar.push(shape(control, x, 0, i === 1 ? 34 : 16, 16, 8, 0));
    }
    bar.push(shape(background, 0, 0, 144, 28, 14, 0));
    pushLayer(bar, origin, null);
    pushLayer(panel, origin, 0);
  } else {
    const origin: [number, number] = [120, 88];
    const face = [shape(accent, 0, 0, 6, 6, 3, 0)];
    for (const [angle, len, width, color] of [
      [-55.5, 27, 4, white],
      [54, 39, 4, white],
      [216, 46, 2, accent],
    ] as const) {
      const rad = (angle * Math.PI) / 180;
      const s = Math.sin(rad);
      const c = Math.cos(rad);
      face.push(shape(color, (s * len) / 2, (-c * len) / 2, width, len, width / 2, angle));
    }
    for (let i = 0; i < 12; i += 1) {
      const angle = i * 30;
      const rad = (angle * Math.PI) / 180;
      face.push(shape(white, 48 * Math.sin(rad), -48 * Math.cos(rad), 2.5, 8, 1.25, angle));
    }
    face.push(shape(black, 0, 0, 108, 108, 54, 0));
    pushLayer(face, origin, null);

    const step = 2 * Math.asin(62 / 378);
    for (let i = 0; i < 6; i += 1) {
      const angle = i < 3 ? (1 - i) * step : Math.PI + (4 - i) * step;
      const s = Math.sin(angle);
      const c = Math.cos(angle);
      const color = i === 3 ? accent : control;
      pushLayer(
        [shape(color, 22 * s, 22 * c, 19.44, 19.44, 9.72, 0)],
        [origin[0] + 46 * s, origin[1] + 46 * c],
        i,
      );
    }
  }

  return {
    v: "5.12.2",
    ddd: 0,
    w: STYLE_LOTTIE_WIDTH,
    h: STYLE_LOTTIE_HEIGHT,
    fr: FPS,
    ip: 0,
    op: LOOP,
    assets: [],
    layers,
  };
}
