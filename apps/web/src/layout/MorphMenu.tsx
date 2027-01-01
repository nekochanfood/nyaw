import { Menu } from "@base-ui/react/menu";
import { type ComponentProps, type ReactNode, useCallback, useRef, useState } from "react";

import { actionStackClass } from "@/layout/ActionPage";
import { CENTER, CORNER, EDGE, morphMotion } from "@/layout/morphMotion";
import { useMenuMotion } from "@/layout/useMenuMotion";
import { BUTTON_SIZES, buttonClass, type ButtonStyle, cx } from "@/ui/variants";

/** 面の色。開く前の姿がボタンと同じになるよう、ボタンの variant に合わせる */
const SURFACE = {
  solid: "bg-neutral-text text-card",
  card: "bg-card text-neutral-text",
} as const;

/** `MorphMenu` の中に並べるリンク。選択中は、面の色によらず文字色を薄く重ねて示す */
export function MorphMenuLink(props: Omit<ComponentProps<typeof Menu.LinkItem>, "className">) {
  return (
    <Menu.LinkItem
      {...props}
      data-menu-item
      closeOnClick
      // Base UI は、ボタンを長く押して項目の上で離すと、その項目を選ぶ。面はボタンに重なって開くため、動かさずに離しても選ばれてしまう
      onMouseUp={(event) => event.preventBaseUIHandler()}
      className="flex cursor-pointer items-center justify-between gap-6 rounded-xl px-3 py-2.5 font-semibold transition-colors outline-none data-highlighted:bg-current/10"
    />
  );
}

/** 主ボタンの枠。子の小さいボタンも中に置き、`MorphMenu` が広がるときに押し出されるようにする */
export function MorphGroup({ button, children }: { button: ReactNode; children?: ReactNode }) {
  return (
    <div data-morph-group className={actionStackClass}>
      {button}
      {children}
    </div>
  );
}

/**
 * 本文の中のボタンが伸びてポップオーバーになるメニュー（動きは morphMotion）。開いた面はボタンに重なる。`MorphGroup` の中に置き、
 * 中には `MorphMenuLink` を並べる。ボタンを右下に積むレイアウト（ActionPage の広いとき）では右下を、ほかではボタンの中央を軸に広がる
 */
export function MorphMenu({
  style,
  face,
  children,
}: {
  style: ButtonStyle & { variant: keyof typeof SURFACE; size: keyof typeof BUTTON_SIZES };
  /** ボタンの子要素。縮んだ面にも重ねて表示する */
  face: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const [anchor, setAnchor] = useState<number>(CENTER);
  const button = useRef<HTMLButtonElement>(null);
  const ref = useMenuMotion(
    open,
    useCallback((popup) => button.current && morphMotion(popup, button.current, anchor), [anchor]),
  );
  const toggle = (next: boolean) => {
    const group = button.current?.closest("[data-morph-group]");
    if (next && group) {
      setAnchor(getComputedStyle(group).flexDirection === "column-reverse" ? CORNER : CENTER);
    }
    setOpen(next);
  };
  return (
    <Menu.Root open={open} onOpenChange={toggle} modal={false}>
      <Menu.Trigger ref={button} className={buttonClass(style)}>
        {face}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner
          className="z-(--layer-popup)"
          side="top"
          align={anchor === CORNER ? "end" : "center"}
          // 軸の位置で、ボタンと面をそろえる
          sideOffset={({ anchor: button, positioner }) =>
            (anchor - 1) * positioner.height - anchor * button.height
          }
          // 画面に収まらなければ、軸からずらして収める。ずらす量は、既定ではボタンに重ならない位置合わせを前提に制限されるため、`sticky` で外す
          collisionAvoidance={{ side: "shift", align: "shift" }}
          sticky
          // 画面を囲む帯の内側に収める
          collisionPadding={EDGE}
        >
          {/* 開いた状態の大きさの枠。位置合わせに使い、変形の間も変えない */}
          <Menu.Popup ref={ref} className="relative max-h-(--available-height) outline-none">
            <div
              data-morph-panel
              data-own-scroll
              className={cx(
                "absolute top-0 left-0 overflow-hidden overscroll-contain transition-colors duration-(--duration-slow) ease-out [corner-shape:round]",
                SURFACE[style.variant],
              )}
            >
              <span
                aria-hidden
                data-morph-face
                className={cx(
                  "pointer-events-none absolute top-0 left-1/2 -translate-x-1/2 justify-center",
                  BUTTON_SIZES[style.size],
                )}
              >
                {face}
              </span>
              <div data-morph-content className="w-max max-w-(--available-width) p-2">
                {children}
              </div>
            </div>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
