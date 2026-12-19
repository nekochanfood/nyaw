import { Popover } from "@base-ui/react/popover";
import { Hash } from "@phosphor-icons/react/dist/csr/Hash";
import type { Node } from "fumadocs-core/page-tree";
import { useId, useState } from "react";

import { OutlineList } from "@/docs/DocsToc";
import { PageSheet } from "@/docs/PageSheet";
import type { Heading } from "@/docs/outline";
import type { Reading } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { CornerNotch } from "@/layout/CornerNotch";
import { CORNER_POSITION } from "@/layout/CornerSlot";
import { DROPDOWN_PRESENCE, usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass, cx, panelClass, popupRadiusClass } from "@/ui/variants";

/** 読み進めた割合（0 から 1）を示す輪。中に見出しの印を置く */
function ProgressRing({ value }: { value: number }) {
  const length = 2 * Math.PI * 14;
  return (
    <span aria-hidden className="relative grid size-8 place-items-center">
      <svg viewBox="0 0 32 32" className="absolute inset-0 -rotate-90">
        <circle cx="16" cy="16" r="14" fill="none" strokeWidth="3" className="stroke-[#ffffff33]" />
        <circle
          cx="16"
          cy="16"
          r="14"
          fill="none"
          strokeWidth="3"
          strokeLinecap="round"
          strokeDasharray={length}
          strokeDashoffset={length * (1 - value)}
          // 長さ 0 の線も端の丸みが見えるので、読み始める前は隠す。visibility も遷移させて、空に戻るときは
          // 線が縮みきってから隠す
          className={cx(
            "stroke-accent transition-[stroke-dashoffset,visibility] duration-(--duration-normal) motion-reduce:transition-none",
            value > 0 ? "visible" : "invisible",
          )}
        />
      </svg>
      <Hash weight="bold" className="size-4" />
    </span>
  );
}

/** 読み進めた割合を示す丸いボタン。押すと、見出しの一覧を開く */
function Outline({ headings, reading }: { headings: Heading[]; reading: Reading }) {
  const t = useT("docs");
  const [open, setOpen] = useState(false);
  const popup = usePopupPresence<HTMLDivElement>(open, DROPDOWN_PRESENCE);
  const { current } = reading;
  const labelId = useId();
  const currentId = useId();
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        data-outline-trigger
        // 読み上げには、何の一覧かと、読んでいる見出しを伝える
        aria-labelledby={`${labelId} ${currentId}`}
        // 黒い外枠の上に置くので、輪の色は暗い面のものにする
        className={buttonClass({ variant: "fixed", size: "iconXl", className: "on-outer" })}
      >
        <ProgressRing value={(current + 1) / headings.length} />
        <span id={labelId} className="sr-only">
          {t("toc")}
        </span>
        <span id={currentId} className="sr-only">
          {headings[current]?.title}
        </span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          className="z-(--layer-popup)"
          side="bottom"
          // ボタンの右端にそろえる。画面からはみ出す分は内側へずらす
          align="end"
          // ボタンの周りの凹み（8px）の外に出す
          sideOffset={16}
          // 画面を囲む帯の内側に収める
          collisionPadding={12}
        >
          <Popover.Popup
            ref={popup}
            className={cx(
              panelClass,
              popupRadiusClass,
              "max-h-(--available-height) w-max max-w-[min(22rem,var(--available-width))] min-w-48 overflow-y-auto px-4 py-2 outline-none",
            )}
          >
            <Popover.Title className="sr-only">{t("toc")}</Popover.Title>
            <OutlineList
              headings={headings}
              reading={reading}
              onNavigate={() => setOpen(false)}
              mirrored
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/**
 * 本文の右に見出しの一覧が出ない幅で、本文のカードの右上の角をえぐった所（CornerNotch）に固定するボタン。角に見出しの一覧、
 * 狭い画面ではその左にページ一覧を置く。箱は高さを取らず、ボタンの外の操作を通す。ページのフェードは transform を
 * 使い、中の fixed は画面に固定されないので、sticky で留める。本文の上の空きは styles.css の --docs-pad-top で取る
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
  const outline = headings.length > 0;
  return (
    <div
      id="docs-bar"
      className="pointer-events-none sticky top-(--fd-docs-row-2) z-20 h-0 [grid-area:toc-popover] xl:hidden"
    >
      {/* 見出しがなければ、ページ一覧のボタンがない幅では何も置かない */}
      <div className={outline ? "" : "md:hidden"}>
        <CornerNotch corner="top-right" smallButtons={outline ? 2 : 1} />
        <div
          className={cx("pointer-events-auto absolute flex gap-2", CORNER_POSITION["top-right"])}
        >
          <div className="md:hidden">
            <PageSheet nodes={nodes} url={url} />
          </div>
          {outline && <Outline headings={headings} reading={reading} />}
        </div>
      </div>
    </div>
  );
}
