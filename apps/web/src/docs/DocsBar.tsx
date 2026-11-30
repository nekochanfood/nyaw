import { Popover } from "@base-ui/react/popover";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import type { Node } from "fumadocs-core/page-tree";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { OutlineList } from "@/docs/DocsToc";
import { PageSheet } from "@/docs/PageSheet";
import type { Heading } from "@/docs/outline";
import type { Reading } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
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

/** 名前を押し出す緩急（ease-out の quint） */
const PUSH_EASING = "cubic-bezier(0.22, 1, 0.36, 1)";

/**
 * 読んでいる見出しの名前。変わると、新しい名前が前の名前を押し出す。後の見出しへは下から、前の見出しへは
 * 上から入る
 */
function PushLabel({ id, order, text }: { id: string; order: number; text: ReactNode }) {
  const [label, setLabel] = useState({ id, order, text, previous: null as ReactNode, side: 1 });
  // 名前は要素のこともあり、描画のたびに作り直されうるので、変わったかは id と順番で見る
  if (label.id !== id || label.order !== order) {
    const side = order < label.order ? -1 : 1;
    setLabel({ id, order, text, previous: label.text, side });
  }
  const box = useRef<HTMLSpanElement>(null);

  useLayoutEffect(() => {
    const el = box.current!;
    const [next, previous] = el.children as HTMLCollectionOf<HTMLElement>;
    if (!previous) return;
    const timing = { duration: reducedMotion() ? 0 : duration("slow"), easing: PUSH_EASING };
    const from = previous.offsetWidth;
    const to = next!.offsetWidth;
    // 動いている間は名前の幅を固定し、箱の幅に合わせて「…」が出たり消えたりしないようにする
    const slide = (item: HTMLElement, translate: string[], width: number, fill?: FillMode) =>
      item.animate({ translate, minWidth: [`${width}px`, `${width}px`] }, { ...timing, fill });
    const out = slide(previous, ["0 0", `0 ${-100 * label.side}%`], from, "forwards");
    const animations = [out, slide(next!, [`0 ${100 * label.side}%`, "0 0"], to)];
    // 左にそろえる幅では、箱の幅も送り、右に続く輪が飛ばないようにする。右にそろえる幅では輪は動かない
    // Tailwind の justify-self-start は flex-start になる
    if (getComputedStyle(next!).justifySelf.endsWith("start")) {
      animations.push(el.animate({ width: [`${from}px`, `${to}px`] }, timing));
    }
    out.onfinish = () => setLabel((label) => ({ ...label, previous: null }));
    return () => animations.forEach((animation) => animation.cancel());
  }, [label.id, label.order, label.side]);

  // 2 つの名前を同じ場所に重ね、ボタンの動かない側（狭い画面は右、ほかは左）にそろえる
  const itemClass =
    "max-w-full justify-self-end truncate py-1 [grid-area:1/1] md:justify-self-start";
  return (
    <span ref={box} className="-my-1 grid min-w-0 grid-cols-[minmax(0,1fr)] overflow-clip">
      <span className={itemClass}>{text}</span>
      {label.previous && (
        <span aria-hidden className={itemClass}>
          {label.previous}
        </span>
      )}
    </span>
  );
}

/** 読んでいる見出しを示すボタン。押すと、見出しの一覧を開く */
function Outline({ headings, reading }: { headings: Heading[]; reading: Reading }) {
  const t = useT("docs");
  const [open, setOpen] = useState(false);
  const popup = usePopupPresence<HTMLDivElement>(open, DROPDOWN_PRESENCE);
  const { current } = reading;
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
          {/* 読み上げには、何の一覧かも伝える */}
          {current >= 0 && <span className="sr-only">{t("toc")}: </span>}
          {/* 幅が変わる名前を左端に置き、輪と矢印は右にまとめる */}
          <PushLabel
            id={headings[current]?.id ?? ""}
            order={current}
            text={headings[current]?.title ?? t("toc")}
          />
          <ProgressRing value={(current + 1) / headings.length} />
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
