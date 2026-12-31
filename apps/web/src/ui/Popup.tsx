import { Menu } from "@base-ui/react/menu";
import { Tooltip as BaseTooltip } from "@base-ui/react/tooltip";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { animate } from "animejs";
import { type ReactElement, type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import {
  DROPDOWN_PRESENCE,
  DROPUP_PRESENCE,
  type Presence,
  TOOLTIP_PRESENCE,
  usePopupPresence,
} from "@/ui/usePopupPresence";
import { cx, panelClass, POPUP_INSET } from "@/ui/variants";

export function MenuCaret({ open, className }: { open: boolean; className?: string }) {
  const caretRef = useRef<HTMLSpanElement>(null);
  const mounted = useRef(false);

  useLayoutEffect(() => {
    const el = caretRef.current;
    if (!el) return;
    if (!mounted.current || reducedMotion()) {
      mounted.current = true;
      el.style.transform = open ? "rotate(180deg)" : "";
      return;
    }
    const anim = animate(el, {
      rotate: open ? 180 : 0,
      duration: duration("normal"),
      ease: "out(3)",
    });
    return () => {
      anim.cancel();
    };
  }, [open]);

  return (
    <span ref={caretRef} className={cx("inline-flex shrink-0", className)}>
      <CaretDown aria-hidden weight="bold" />
    </span>
  );
}

type PopupProps = {
  /** Root に渡している open。出入りのアニメーションに使う */
  open: boolean;
  /** トリガーのどちら側に開くか（既定は下）。空きが足りなければ反対側に開く */
  side?: "top" | "bottom";
  /** トリガーに対する横方向の揃え（既定は右端） */
  align?: "start" | "center" | "end";
  presence?: Presence;
  className?: string;
  children: ReactNode;
};

/**
 * Menu.Root の中に置く。Portal から Popup までと、出入りのアニメーションをまとめたもの。
 * トリガーの下（`side` で上にも変えられる）に、指定した端（既定は右端）をそろえて開く
 */
export function MenuPopup({
  open,
  side = "bottom",
  align = "end",
  presence = side === "top" ? DROPUP_PRESENCE : DROPDOWN_PRESENCE,
  className,
  children,
}: PopupProps) {
  const ref = usePopupPresence<HTMLDivElement>(open, presence);
  return (
    <Menu.Portal>
      <Menu.Positioner
        className="z-(--layer-popup)"
        side={side}
        align={align}
        sideOffset={8}
        // 画面を囲む帯の内側に収める
        collisionPadding={12}
      >
        <Menu.Popup
          ref={ref}
          className={cx(panelClass, POPUP_INSET.menu, "outline-none", className)}
        >
          {children}
        </Menu.Popup>
      </Menu.Positioner>
    </Menu.Portal>
  );
}

/** アイコンだけのボタンに、aria-label と同じ文言のツールチップを付ける */
export function Tooltip({ label, children }: { label: string; children: ReactElement }) {
  const [open, setOpen] = useState(false);
  const ref = usePopupPresence<HTMLDivElement>(open, TOOLTIP_PRESENCE);
  return (
    <BaseTooltip.Root open={open} onOpenChange={setOpen}>
      <BaseTooltip.Trigger render={children} />
      <BaseTooltip.Portal>
        <BaseTooltip.Positioner className="z-(--layer-popup)" side="bottom" sideOffset={6}>
          <BaseTooltip.Popup
            ref={ref}
            className="rounded-lg bg-tooltip px-2.5 py-1 text-xs text-on-tooltip"
          >
            {label}
          </BaseTooltip.Popup>
        </BaseTooltip.Positioner>
      </BaseTooltip.Portal>
    </BaseTooltip.Root>
  );
}

export const TooltipProvider = BaseTooltip.Provider;
