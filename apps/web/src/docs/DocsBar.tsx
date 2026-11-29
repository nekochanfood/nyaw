import { Popover } from "@base-ui/react/popover";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import type { Node } from "fumadocs-core/page-tree";
import { useState } from "react";

import { OutlineList } from "@/docs/DocsToc";
import { PageSheet } from "@/docs/PageSheet";
import type { Heading } from "@/docs/tocProgress";
import type { Reading } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { DROPDOWN_PRESENCE, usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass, cx, panelClass, textIconClass } from "@/ui/variants";

/** 読み進めた割合（0 から 1）を示す輪 */
function ProgressRing({ value }: { value: number }) {
  const length = 2 * Math.PI * 7;
  return (
    <svg
      aria-hidden
      width="18"
      height="18"
      viewBox="0 0 18 18"
      className={cx(textIconClass, "shrink-0 -rotate-90")}
    >
      <circle cx="9" cy="9" r="7" fill="none" strokeWidth="2.5" className="stroke-ctp-surface2" />
      <circle
        cx="9"
        cy="9"
        r="7"
        fill="none"
        strokeWidth="2.5"
        strokeLinecap="round"
        strokeDasharray={length}
        strokeDashoffset={length * (1 - value)}
        className="stroke-ctp-blue transition-[stroke-dashoffset] duration-(--duration-normal) motion-reduce:transition-none"
        // 長さ 0 の線も端の丸みが見えるので、読み始める前は隠す
        visibility={value > 0 ? "visible" : "hidden"}
      />
    </svg>
  );
}

/** 読んでいる見出しを示すボタン。押すと、見出しの一覧を開く */
function Outline({ headings, reading }: { headings: Heading[]; reading: Reading }) {
  const t = useT("docs");
  const [open, setOpen] = useState(false);
  const popup = usePopupPresence<HTMLDivElement>(open, DROPDOWN_PRESENCE);
  const current = reading.position < 0 ? -1 : Math.floor(reading.position);
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        data-outline-trigger
        className={buttonClass({
          variant: "onFrame",
          size: "md",
          className: "ms-auto min-w-0 px-3 md:ms-0",
        })}
      >
        <span className="flex min-w-0 items-baseline gap-2">
          <ProgressRing value={(current + 1) / headings.length} />
          {/* 読み上げには、何の一覧かも伝える */}
          {current >= 0 && <span className="sr-only">{t("toc")}: </span>}
          <span className="truncate">{headings[current]?.title ?? t("toc")}</span>
          <CaretDown aria-hidden weight="bold" className={cx(textIconClass, "size-3.5 shrink-0")} />
        </span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          className="z-(--layer-popup)"
          side="bottom"
          // ボタンの左端にそろえ、左の目次に重ねない。画面からはみ出す分は内側へずらす
          align="start"
          sideOffset={8}
          // 画面を囲む帯の内側に収める
          collisionPadding={12}
        >
          <Popover.Popup
            ref={popup}
            className={cx(
              panelClass,
              "max-h-(--available-height) w-[min(22rem,var(--available-width))] overflow-y-auto rounded-md px-3 py-2 outline-none",
            )}
          >
            <Popover.Title className="sr-only">{t("toc")}</Popover.Title>
            <OutlineList headings={headings} reading={reading} onNavigate={() => setOpen(false)} />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/**
 * 本文の右に見出しの一覧が出ない幅で、本文の上に固定する帯。狭い画面ではページ一覧のボタンも置く。
 * 面は不透明にする。高さは --fd-toc-popover-height で、fumadocs-ui の固定の位置の計算に使われる
 */
export function DocsBar({
  nodes,
  url,
  headings,
  reading,
}: {
  nodes: Node[];
  url: string;
  headings: Heading[];
  reading: Reading;
}) {
  return (
    <div
      id="docs-bar"
      className="sticky top-(--fd-docs-row-2) z-10 flex h-(--fd-toc-popover-height) items-center gap-2 border-b border-neutral-border-subtle bg-card px-[calc(var(--content-pad-x)-0.75rem)] [grid-area:toc-popover] xl:hidden max-xl:layout:[--fd-toc-popover-height:--spacing(14)]"
    >
      <div className="shrink-0 md:hidden">
        <PageSheet nodes={nodes} url={url} />
      </div>
      {headings.length > 0 && <Outline headings={headings} reading={reading} />}
    </div>
  );
}
