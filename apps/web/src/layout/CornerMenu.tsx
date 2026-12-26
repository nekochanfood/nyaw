import { Dialog } from "@base-ui/react/dialog";
import { type ComponentProps, type ReactNode, useCallback, useLayoutEffect, useRef } from "react";

import { CORNER_POSITION } from "@/layout/CornerSlot";
import { CLOSE_MS, type MenuCorner, menuMotion } from "@/layout/menuMotion";
import { usePopupPresence } from "@/ui/usePopupPresence";
import { cx } from "@/ui/variants";

/**
 * 角のボタンが広がって面になるメニュー（menuMotion）。面の色はボタンと同じで、開く前の姿はボタンそのもの（同じ位置とサイズ）。
 * 閉じるのは、外を押す、Esc、中のリンクを選ぶとき。`index` は角から数えたボタンの順番。`face` はボタン内のアイコン画像で、
 * 縮んだ面にも重ねて表示する。アニメーション対象のコンテンツには `data-menu-item` を付ける
 */
export function CornerMenu({
  corner,
  index = 0,
  open,
  setOpen,
  modal = true,
  blur = true,
  trigger,
  face,
  title,
  className,
  children,
}: {
  corner: MenuCorner;
  index?: number;
  open: boolean;
  setOpen: (open: boolean) => void;
  /** false では、開いている間もページのスクロールを止めない */
  modal?: boolean;
  /** コンテンツをぼかした状態から表示するか。項目が多い一覧では描画が重いため使わない */
  blur?: boolean;
  trigger: ComponentProps<typeof Dialog.Trigger> & Record<`data-${string}`, string>;
  face: ReactNode;
  title: string;
  className?: string;
  children: ReactNode;
}) {
  const button = useRef<HTMLButtonElement>(null);
  // 面は、閉じる動きが終わってから外す
  const presence = usePopupPresence<HTMLDivElement>(open, {
    axis: "y",
    offset: 0,
    enter: 0,
    exit: 0,
    exitDelay: CLOSE_MS,
  });
  const motion = useRef<ReturnType<typeof menuMotion> | null>(null);
  const openNow = useRef(open);
  useLayoutEffect(() => {
    openNow.current = open;
  });
  // 面は開くたびに挿入される。挿入されたら、ボタンの姿から広げ始める
  const ref = useCallback(
    (el: HTMLDivElement | null) => {
      presence(el);
      motion.current?.cancel();
      motion.current =
        el && button.current
          ? menuMotion(el, { corner, index, blur, trigger: button.current })
          : null;
      if (openNow.current) motion.current?.open();
    },
    [presence, corner, index, blur],
  );
  // 閉じると縮む。閉じている途中で開き直したときは、その姿から広がる
  useLayoutEffect(() => {
    if (open) motion.current?.open();
    else motion.current?.close();
  }, [open]);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen} modal={modal}>
      <Dialog.Trigger ref={button} {...trigger}>
        {face}
      </Dialog.Trigger>
      <Dialog.Portal>
        {/* 画面全体にかけるベール。メニューに視線を向けるため背後を暗くする（menuMotion が表示・非表示を制御する）。ポインター操作は透過する。
            メニューのコンテナは transform を持ち、内部の fixed はコンテナ基準になるためコンテナの外に配置する */}
        <div
          aria-hidden
          data-menu-veil
          className="pointer-events-none fixed inset-0 z-(--layer-menu) bg-[rgb(0_0_0/0.25)]"
        />
        <Dialog.Popup
          ref={ref}
          // タップやクリックで開いたときに、最初のリンクにフォーカスの枠を出さない。キーボードのときだけ中へ移す
          initialFocus={(type) => type === "keyboard"}
          className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter) z-(--layer-menu) outline-none"
        >
          <div
            data-menu-panel
            data-own-scroll
            className={cx(
              "pointer-events-auto absolute overflow-hidden overscroll-contain bg-[#282828] text-[#eeeeee] on-outer [corner-shape:round]",
              CORNER_POSITION[corner],
            )}
          >
            {/* 閉じた状態のボタンアイコン画像。面の中心に配置する。サイズは menuMotion がボタンに合わせる */}
            <span
              aria-hidden
              data-menu-icon
              className="pointer-events-none absolute top-1/2 left-1/2 flex -translate-x-1/2 -translate-y-1/2 items-center justify-center"
            >
              {face}
            </span>
            {/* 移動が終わって transform が外れても、ぼかしの途中でコンテンツのレイヤーが消えないようにする */}
            <div
              data-menu-content
              className={cx(
                "w-[min(20rem,calc(100vw-2*var(--frame-gutter)-1rem))]",
                blur && "will-change-transform",
                className,
              )}
            >
              <Dialog.Title className="sr-only">{title}</Dialog.Title>
              {children}
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
