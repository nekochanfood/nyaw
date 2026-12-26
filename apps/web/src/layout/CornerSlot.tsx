import { type ComponentProps, type ReactNode, type Ref, useLayoutEffect, useRef } from "react";

import { CornerNotch, NOTCH_GAP, type NotchCorner, refreshNotch } from "@/layout/CornerNotch";
import { cx } from "@/ui/variants";

/**
 * 角に配置するボタンの位置。本文カードの角から、ノッチの円の中心（styles.css の `--notch-center`）にボタンの中心が来る距離だけ
 * 内側に配置する。本文カードの角を基準にする親要素の中に配置する
 */
export const CORNER_POSITION: Record<NotchCorner, string> = {
  "top-left":
    "top-[calc(var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)-var(--notch-button)/2)]",
  "top-right":
    "top-[calc(var(--notch-center)-var(--notch-button)/2)] right-[calc(var(--notch-center)-var(--notch-button)/2)]",
  "bottom-right":
    "right-[calc(var(--notch-center)-var(--notch-button)/2)] bottom-[calc(var(--notch-center)-var(--notch-button)/2)]",
};

/**
 * ホバーで伸びるボタンを包むラッパーの幅。ボタンのサイズに、伸びた分（`--extend`。`cornerMotion` が設定）を足す。サイズ変化の軸は角側の円の中心
 */
export const STRETCH_SLOT = {
  className: "w-[calc(var(--notch-button)+var(--extend,0px))]",
  transformOrigin: "calc(100% - var(--notch-button) / 2) 50%",
};

/**
 * 角のコンテナ。左上と右上は、ビューポートに固定した本文カード領域（外枠 `__root` と同じ領域）にする。右下は、本文カードの直後に配置した高さ0のコンテナを
 * ビューポートの下端に追従させる（`sticky`）。ページの末尾では、カードの下端で止まり、カードと一緒に上がる
 */
const BOX: Record<NotchCorner, string> = {
  "top-left": "fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter)",
  "top-right": "fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter)",
  // 角の外へ離れた登場前の位置（cornerMotion の SHIFT）はこのコンテナの外（外枠の上）へも出る。横のはみ出しは、ページ全体を囲むコンテナ
  // （__root の isolate）がビューポート幅でクリップする。ここでクリップすると、コンテナ（本文の幅）の端でボタンが見切れる
  "bottom-right": "sticky bottom-(--frame-gutter) h-0",
};

type Props = Omit<ComponentProps<"div">, "ref"> & {
  corner: NotchCorner;
  /** ボタンを包む要素。出入りの動き（cornerMotion）が動かす */
  slotRef?: Ref<HTMLDivElement>;
  /** 角のボタンの隣に並べるもの（RowButton） */
  row?: ReactNode;
  children: ReactNode;
};

/**
 * 本文カードの角に、ボタンを1つとその形状のノッチ（CornerNotch）を配置する。幅は本文カードと同じ。コンテナ外はポインター操作を透過する。
 * ノッチはボタンの下に重ね、ボタンの位置とサイズに合わせて再描画される（cornerMotion）
 */
export function CornerSlot({ corner, slotRef, className, row, children, ...rest }: Props) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    const button = el?.querySelector<HTMLElement>("[data-corner-slot] button");
    if (!el || !button) return;
    const notches = el.querySelectorAll<SVGSVGElement>("[data-notch]");
    let previous = 0;
    const update = () => {
      // 高さはラベルが伸びても変わらず、transform を含まない
      const diameter = parseFloat(getComputedStyle(button).height);
      if (!(diameter > 0) || diameter === previous) return;
      previous = diameter;
      const r = diameter / 2 + NOTCH_GAP;
      el.style.setProperty("--notch-button", `${diameter}px`);
      el.style.setProperty("--notch-center", `${r}px`);
      for (const notch of notches) {
        if (Number(notch.dataset.button) === diameter) continue;
        notch.dataset.button = String(diameter);
        refreshNotch(notch);
      }
    };
    update();
    const resize = new ResizeObserver(update);
    resize.observe(button, { box: "border-box" });
    return () => resize.disconnect();
  }, []);
  return (
    <div
      ref={box}
      data-corner={corner}
      className={cx("frame-x pointer-events-none z-(--layer-header)", BOX[corner])}
    >
      <CornerNotch corner={corner} />
      <div
        ref={slotRef}
        data-corner-slot
        {...rest}
        className={cx("pointer-events-auto absolute", CORNER_POSITION[corner], className)}
      >
        {children}
      </div>
      {row}
    </div>
  );
}
