/*
  見た目の variant をまとめる場所。同じクラスの組み合わせが 2 か所以上に出てきたら、ここに名前を付けて足す。
  呼び出し側の className は最後に足すだけで、ここの値を上書きしない。配置や幅など、variant が持たない性質だけを渡す。
*/

export const cx = (...classes: (string | false | null | undefined)[]) =>
  classes.filter(Boolean).join(" ");

/** ホバーの色はゆっくり変える。押したときは波紋（ripple.ts）が広がる */
const FADE = "transition-colors duration-(--duration-slow) ease-out";

/** 控えめな文字。ホバーで本文色になる */
export const quietTextClass = "text-neutral-text-low hover:text-neutral-text";

export const BUTTON_VARIANTS = {
  /** 本文色で塗った強調ボタン。文字は面の色で抜く */
  solid: `bg-neutral-text text-card hover:bg-neutral-text/85 ${FADE}`,
  /**
   * 本文の上に置く、通常の色のボタン。本文色を重ねて塗る。背景の丸（neutral-border の薄い色）より、ライトでは暗く、
   * ダークでは明るくなるので、丸の上でも紛れない
   */
  tonal: `bg-neutral-text/25 hover:bg-neutral-text/35 ${FADE}`,
  /** プライマリカラー（--accent）で塗った強調ボタン。文字は面の色で抜く */
  primary: `bg-accent text-card hover:bg-accent/85 ${FADE}`,
  /**
   * 帯（ヘッダー、フッター）の上に置くボタン。ホバーの間だけ面が出る。面は本文の色を薄く重ねたもので、
   * ライトでは帯より暗く、ダークでは帯より明るくなる
   */
  onFrame: `hover:bg-neutral-text/8 data-popup-open:bg-neutral-text/8 ${FADE}`,
  /**
   * 帯と同じ色の地に置く、通常の色のボタン。本文のカードの色で塗り、地から一段だけ浮かせる。ホバーで本文色を
   * 少し混ぜる
   */
  card: `bg-card hover:bg-[color-mix(in_oklab,var(--card),var(--neutral-text)_8%)] ${FADE}`,
  /** 黒い外枠の上に置く、テーマに左右されない黒に近いボタン（メニューのボタン。外枠の黒より少し明るくして、輪郭を見せる）。白いアイコンで、ホバーで少し明るくする */
  fixed: `bg-[#282828] text-[#eeeeee] hover:bg-[#303030] ${FADE}`,
  /** 文字だけのリンク。ホバーで本文色になる */
  text: `${quietTextClass} ${FADE}`,
} as const;

export const BUTTON_SIZES = {
  /** 大きさは呼び出し側が持つ */
  none: "",
  /** 20px のアイコン */
  icon: "size-10 inline-flex items-center justify-center",
  /** xl と同じ高さの正方形のアイコンボタン。アイコンは md 未満で 20px、md 以上で 24px */
  iconXl: "size-[48px] md:size-[56px] inline-flex items-center justify-center",
  /** 文字のボタン（md、xl）のラベルは太字にする */
  md: "h-10 px-4 text-sm font-bold inline-flex items-center gap-2",
  /** ランディングページの主役のボタン。md 未満は 1 段小さい（狭い画面で、2 つを横に並べるため） */
  xl: "h-12 px-6 text-base font-bold inline-flex items-center gap-2 md:h-14 md:px-8 md:text-lg",
} as const;

export type ButtonStyle = {
  variant?: keyof typeof BUTTON_VARIANTS;
  size?: keyof typeof BUTTON_SIZES;
  className?: string;
};

export function buttonClass({ variant = "onFrame", size = "icon", className }: ButtonStyle = {}) {
  return cx(
    "rounded-full select-none disabled:opacity-50 cursor-pointer",
    BUTTON_VARIANTS[variant],
    BUTTON_SIZES[size],
    className,
  );
}

export const TEXT_VARIANTS = {
  /** 区画の見出し */
  section: "text-3xl sm:text-4xl font-bold leading-tight tracking-tight text-balance",
  /** 控えめな説明文 */
  muted: "text-sm leading-relaxed text-neutral-text-low text-pretty",
} as const;

export function textClass(variant: keyof typeof TEXT_VARIANTS, className?: string) {
  return cx(TEXT_VARIANTS[variant], className);
}

/** 面の上に浮かせる縁と影。影はずらさず、四方へ柔らかく広げる */
export const floatingClass =
  "border border-neutral-border-subtle shadow-[0_0_32px_var(--popup-shadow)]";

/** 浮いたパネル。ドロップダウンのメニュー */
export const panelClass = `bg-card text-neutral-text ${floatingClass}`;

/** ポップアップの角丸。項目の半径（lg）に、メニューの余白を足した値 */
export const popupRadiusClass = "rounded-[calc(var(--radius-lg)+--spacing(1))]";

/**
 * 中に項目を並べるパネルの角丸と余白。外側の半径を「項目の半径（lg）＋余白」にして、内外の角を同心にする。
 * 中の項目は rounded-lg にする。
 */
export const POPUP_INSET = {
  menu: `p-1 ${popupRadiusClass}`,
} as const;

/** メニューの項目。ホバーでもキーボードでも data-highlighted で同じ面が出る */
export const menuItemClass =
  "flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm outline-none cursor-pointer transition-colors duration-(--duration-normal) data-highlighted:bg-control-on-background";

/**
 * 文字と並べるアイコン。親は items-baseline にする。枠の中央にそろえると、フォントによって文字の描かれる
 * 高さが違い、上下にずれて見える。中心を文字のベースラインの 0.37em 上（漢字と大文字の中央あたり）に置く。
 * 上の負の余白は、文字より背の高いアイコンがベースラインを押し下げて、中身が下に寄るのを防ぐ
 */
export const textIconClass = "-mt-1.5 self-baseline translate-y-[calc(50%-0.37em)]";

/**
 * 段落の飾りのアイコン（About ページ）。ビジョンのロゴ（about/Platforms.tsx）と同じ高さと色にする。Phosphor の
 * アイコンは 256 の枠に余白を持つので、viewBox を形の外枠に合わせ、幅はその縦横比（aspect-*）で決める
 */
export const decorIconClass = "block h-6 w-auto text-neutral-text-low md:h-8";
/** 概要ページの段落の見出しと文章。ダウンロードページも同じ見出しを使う */
export const sectionHeadingClass =
  "text-3xl leading-tight font-bold tracking-tight md:text-4xl xl:text-5xl";
export const sectionBodyClass =
  "text-base leading-8 text-pretty text-neutral-text-low md:text-lg md:leading-9";

/** 本文の左右の余白（styles.css の --content-pad-x）。幅は帯の内側（styles.css の frame-x）いっぱいに使う */
export const containerClass = "w-full px-(--content-pad-x)";
