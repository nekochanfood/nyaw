import type { ComponentProps, ReactNode, Ref } from "react";

import { CornerNotch, type NotchCorner } from "@/layout/CornerNotch";
import { cx } from "@/ui/variants";

/**
 * 角に置くボタンの位置。本文の窓の角から、凹みの円の中心（styles.css の --notch-center）にボタンの中心が来る距離だけ
 * 内側に置く。窓（本文のカード）の角を基準にする親の中に置く
 */
export const CORNER_POSITION: Record<NotchCorner, string> = {
  "top-left":
    "top-[calc(var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)-var(--notch-button)/2)]",
  "bottom-right":
    "right-[calc(var(--notch-center)-var(--notch-button)/2)] bottom-[calc(var(--notch-center)-var(--notch-button)/2)]",
};

/**
 * ホバーで伸びるボタンを包む箱の幅。ボタンの大きさに、伸びた分（--extend。cornerMotion が書く）を足す。大きさの変化の軸は、角の側の円の中心
 */
export const STRETCH_SLOT: Record<NotchCorner, { className: string; transformOrigin: string }> = {
  "top-left": {
    className: "w-[calc(var(--notch-button)+var(--extend,0px))]",
    transformOrigin: "calc(var(--notch-button) / 2) 50%",
  },
  "bottom-right": {
    className: "w-[calc(var(--notch-button)+var(--extend,0px))]",
    transformOrigin: "calc(100% - var(--notch-button) / 2) 50%",
  },
};

/**
 * 角の箱。左上は、画面に固定した本文の窓（外枠 __root と同じ箱）にする。右下は、本文のカードの直後に置いた高さ 0 の箱を、
 * 窓の下端に張り付かせる（sticky）。ページの末尾では、カードの下端で止まり、カードと一緒に上がる
 */
const BOX: Record<NotchCorner, string> = {
  "top-left": "fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter)",
  // 横だけ切る。角の外へ離れた登場前の姿（cornerMotion の SHIFT）が右へはみ出すと、狭い画面で横のスクロールができる幅になり、
  // 画面に固定した外枠の右が画面の外へ出て角丸が見えなくなる
  "bottom-right": "sticky bottom-(--frame-gutter) h-0 overflow-x-clip",
};

type Props = Omit<ComponentProps<"div">, "ref"> & {
  corner: NotchCorner;
  /** ボタンを包む要素。出入りの動き（cornerMotion）が動かす */
  slotRef?: Ref<HTMLDivElement>;
  children: ReactNode;
};

/**
 * 本文の窓の角に、ボタンを 1 つと、その形の凹み（CornerNotch）を置く。幅は本文のカードと同じ。箱の外は操作を通す。
 * 凹みはボタンの下に重ね、ボタンの位置と大きさに合わせて描き直される（cornerMotion）
 */
export function CornerSlot({ corner, slotRef, className, children, ...rest }: Props) {
  return (
    <div className={cx("frame-x pointer-events-none z-(--layer-header)", BOX[corner])}>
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
