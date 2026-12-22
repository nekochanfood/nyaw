import { Collapsible } from "@base-ui/react/collapsible";
import { CaretRight } from "@phosphor-icons/react/dist/csr/CaretRight";
import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";

/**
 * 通常の操作では不要な補足・環境固有の制約を折りたたんで収める詳細パネル。
 * 必要な利用者だけが開いて確認でき、本文の見通しを保つ
 */
export function Details({
  title,
  defaultOpen = false,
  children,
}: {
  title: ReactNode;
  defaultOpen?: boolean;
  children?: ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  // Base UI は CSS の transition/animation が 0 のとき閉じた瞬間に hidden を付けるため、
  // anime.js で高さを閉じる間だけ Collapsible の表示を維持し、完了後に隠す
  const [closing, setClosing] = useState(false);
  const caretRef = useRef<HTMLSpanElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const mounted = useRef(false);

  const handleOpenChange = () => {
    if (!open) {
      setClosing(false);
      setOpen(true);
    } else {
      setClosing(!reducedMotion());
      setOpen(false);
    }
  };

  useLayoutEffect(() => {
    const caret = caretRef.current;
    const panel = panelRef.current;
    if (!caret || !panel) return;

    if (!mounted.current || reducedMotion()) {
      mounted.current = true;
      caret.style.transform = open ? "rotate(90deg)" : "";
      panel.style.height = "";
      return;
    }

    const ms = duration("normal");
    const caretAnim = animate(caret, {
      rotate: open ? 90 : 0,
      duration: ms,
      ease: "out(3)",
    });

    const fromHeight = open
      ? panel.style.height
        ? panel.getBoundingClientRect().height
        : 0
      : panel.getBoundingClientRect().height;
    const toHeight = open ? panel.scrollHeight : 0;
    panel.style.height = `${fromHeight}px`;
    const panelAnim = animate(panel, {
      height: toHeight,
      duration: ms,
      ease: "out(3)",
      onComplete: () => {
        // 閉じたときは高さ 0 を残す。hidden が付くのは次の描画の後になることがあり、先に外すと、中身が 1 フレーム
        // だけ開いた高さで見える。次に開くときは、この 0 から広げる
        if (open) panel.style.height = "";
        else setClosing(false);
      },
    });

    return () => {
      caretAnim.cancel();
      panelAnim.cancel();
    };
  }, [open]);

  return (
    <Collapsible.Root
      open={open || closing}
      onOpenChange={handleOpenChange}
      data-docs-details
      className="docs-details my-4 overflow-hidden rounded-md border border-neutral-border-subtle bg-panel"
    >
      <Collapsible.Trigger
        aria-expanded={open}
        className="flex min-h-11 w-full cursor-pointer items-center gap-2 px-3.5 py-2.5 text-start text-sm font-semibold text-neutral-text select-none transition-colors duration-(--duration-slow) ease-out hover:bg-control-on-background"
      >
        <span
          ref={caretRef}
          className="inline-flex shrink-0 text-neutral-text-low"
          style={defaultOpen ? { transform: "rotate(90deg)" } : undefined}
        >
          <CaretRight aria-hidden weight="bold" className="size-3.5" />
        </span>
        <span className="min-w-0 flex-1">{title}</span>
      </Collapsible.Trigger>
      <Collapsible.Panel ref={panelRef} keepMounted className="overflow-hidden">
        <div className="docs-details-body border-t border-neutral-border-subtle px-3.5 py-3 text-[0.8125rem] leading-[1.68] sm:px-4 sm:text-sm sm:leading-6">
          {children}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}
