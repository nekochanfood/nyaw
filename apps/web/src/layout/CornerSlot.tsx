import { type ComponentProps, type ReactNode, type Ref, useLayoutEffect, useRef } from "react";

import {
  CornerNotch,
  NOTCH_FILLET,
  NOTCH_GAP,
  type NotchCorner,
  notchPath,
} from "@/layout/CornerNotch";
import { cx } from "@/ui/variants";

/**
 * 角に置くボタンの位置。本文の窓の角から、凹みの円の中心（styles.css の --notch-center）にボタンの中心が来る距離だけ
 * 内側に置く。窓（本文のカード）の角を基準にする親の中に置く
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
 * ホバーで伸びるボタンを包む箱の幅。ボタンの大きさに、伸びた分（--extend。cornerMotion が書く）を足す。大きさの変化の軸は、角の側の円の中心
 */
export const STRETCH_SLOT = {
  className: "w-[calc(var(--notch-button)+var(--extend,0px))]",
  transformOrigin: "calc(100% - var(--notch-button) / 2) 50%",
};

/** 動くボタンを 1 つ置く角。右上は、ドキュメントの本文の中に置く（DocsBar） */
type SlotCorner = Exclude<NotchCorner, "top-right">;

/**
 * 角の箱。左上は、画面に固定した本文の窓（外枠 __root と同じ箱）にする。右下は、本文のカードの直後に置いた高さ 0 の箱を、
 * 窓の下端に張り付かせる（sticky）。ページの末尾では、カードの下端で止まり、カードと一緒に上がる
 */
const BOX: Record<SlotCorner, string> = {
  "top-left": "fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter)",
  // 角の外へ離れた登場前の姿（cornerMotion の SHIFT）は、この箱の外（外枠の上）へも出る。横のはみ出しは、ページ全体を囲む箱
  // （__root の isolate）が画面の幅で切る。ここで切ると、箱（本文の幅）の端でボタンが見切れる
  "bottom-right": "sticky bottom-(--frame-gutter) h-0",
};

type Props = Omit<ComponentProps<"div">, "ref"> & {
  corner: SlotCorner;
  /** ボタンを包む要素。出入りの動き（cornerMotion）が動かす */
  slotRef?: Ref<HTMLDivElement>;
  children: ReactNode;
};

/**
 * 本文の窓の角に、ボタンを 1 つと、その形の凹み（CornerNotch）を置く。幅は本文のカードと同じ。箱の外は操作を通す。
 * 凹みはボタンの下に重ね、ボタンの位置と大きさに合わせて描き直される（cornerMotion）
 */
export function CornerSlot({ corner, slotRef, className, children, ...rest }: Props) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    const button = el?.querySelector("button");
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
      const final = notchPath(r, r, NOTCH_FILLET);
      for (const notch of notches) {
        if (Number(notch.dataset.button) === diameter) continue;
        const path = notch.querySelector("path")!;
        path.dataset.final = final;
        if (notch.dataset.held === undefined) path.setAttribute("d", final);
        notch.dataset.button = String(diameter);
      }
    };
    update();
    const resize = new ResizeObserver(update);
    resize.observe(button, { box: "border-box" });
    return () => resize.disconnect();
  }, []);
  return (
    <div ref={box} className={cx("frame-x pointer-events-none z-(--layer-header)", BOX[corner])}>
      <CornerNotch corner={corner} />
      <div
        ref={slotRef}
        {...rest}
        className={cx("pointer-events-auto absolute", CORNER_POSITION[corner], className)}
      >
        {children}
      </div>
    </div>
  );
}
