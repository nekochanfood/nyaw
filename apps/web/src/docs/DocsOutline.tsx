import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { OutlineList } from "@/docs/DocsToc";
import type { Heading } from "@/docs/outline";
import type { Reading } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { CornerMenu } from "@/layout/CornerMenu";
import { useCornerMenu } from "@/layout/corners";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { buttonClass, cx, textIconClass } from "@/ui/variants";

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
      <circle cx="9" cy="9" r="7" fill="none" strokeWidth="2.5" className="stroke-dim" />
      <circle
        cx="9"
        cy="9"
        r="7"
        fill="none"
        strokeWidth="2.5"
        strokeLinecap="round"
        strokeDasharray={length}
        strokeDashoffset={length * (1 - value)}
        // 長さ 0 の線も端の丸みが見えるので、読み始める前は隠す。visibility も遷移させて、空に戻るときは
        // 線が縮みきってから隠す
        className={cx(
          "stroke-progress transition-[stroke-dashoffset,visibility] duration-(--duration-normal) motion-reduce:transition-none",
          value > 0 ? "visible" : "invisible",
        )}
      />
    </svg>
  );
}

/** 名前を押し出す緩急（ease-out の quint） */
const PUSH_EASING = "cubic-bezier(0.22, 1, 0.36, 1)";
/** 名前の長さに合わせて、ボタンの幅を変える動き。凹みも一緒に伸び縮みするので、名前よりゆっくり、動き出しもなだらかにする */
const WIDTH_MS = 450;
const WIDTH_EASING = "cubic-bezier(0.45, 0, 0.15, 1)";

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
  // 今見えている幅。次の名前の幅へ、ここから変える。動きの途中や、画面の幅が変わったときも実寸に合わせる
  const width = useRef(0);
  useLayoutEffect(() => {
    const el = box.current!;
    const resize = new ResizeObserver(() => {
      width.current = el.offsetWidth;
    });
    resize.observe(el);
    return () => resize.disconnect();
  }, []);

  useLayoutEffect(() => {
    const el = box.current!;
    const [next, previous] = el.children as HTMLCollectionOf<HTMLElement>;
    const to = next!.offsetWidth;
    const from = width.current || to;
    if (!previous) return;
    const timing = { duration: reducedMotion() ? 0 : duration("slow"), easing: PUSH_EASING };
    const side = label.side * 100;
    // 幅が変わる間も、2 つの名前はそれぞれの幅のままにして、箱の端で切る。
    // offsetWidth は端数を丸めるので、名前が省略されないよう 1px 足す
    previous.style.width = `${from + 1}px`;
    const minWidth = `${to + 1}px`;
    const out = previous.animate(
      { translate: ["0 0", `0 ${-side}%`] },
      { ...timing, fill: "forwards" },
    );
    const resize = { duration: reducedMotion() ? 0 : WIDTH_MS, easing: WIDTH_EASING };
    const fit = el.animate({ width: [`${from}px`, `${to}px`] }, resize);
    const animations = [
      out,
      fit,
      next!.animate({ translate: [`0 ${side}%`, "0 0"] }, timing),
      next!.animate({ minWidth: [minWidth, minWidth] }, resize),
    ];
    out.onfinish = () => setLabel((label) => ({ ...label, previous: null }));
    return () => animations.forEach((animation) => animation.cancel());
  }, [label.id, label.order, label.side]);

  // 2 つの名前を同じ場所に重ね、右の輪の側にそろえる。幅は今の名前だけで決まる
  return (
    <span ref={box} className="relative -my-1 grid min-w-0 grid-cols-[minmax(0,1fr)] overflow-clip">
      <span className="max-w-full justify-self-end truncate py-1">{text}</span>
      {label.previous && (
        <span aria-hidden className="absolute top-0 right-0 truncate py-1 text-right">
          {label.previous}
        </span>
      )}
    </span>
  );
}

/**
 * 右に見出しの列が出ない幅で、右上の角（OutlineCorner）に置くボタン。読んでいる見出しの名前と、読み進めた割合の輪を示す。
 * 押すと、ボタンが広がって見出しの一覧になる
 */
export function DocsOutline({ headings, reading }: { headings: Heading[]; reading: Reading }) {
  const t = useT("docs");
  const [open, setOpen] = useCornerMenu();
  const { current } = reading;
  return (
    <CornerMenu
      corner="top-right"
      open={open}
      setOpen={setOpen}
      // 項目を押すとページを見出しへ送るので、スクロールを止めない
      modal={false}
      blur={false}
      trigger={{
        "data-outline-trigger": "",
        className: buttonClass({
          variant: "fixed",
          size: "none",
          className: "on-outer block h-[48px] max-w-full md:h-[56px]",
        }),
      }}
      face={
        <span className="flex w-full min-w-0 items-baseline justify-end gap-2 ps-5 pe-4 text-sm font-bold">
          {/* 読み上げには、何の一覧かも伝える */}
          {current >= 0 && <span className="sr-only">{t("toc")}: </span>}
          {/* 幅が変わる名前を左端に置き、輪は右に置く */}
          <PushLabel
            id={headings[current]?.id ?? ""}
            order={current}
            text={headings[current]?.title ?? t("toc")}
          />
          <ProgressRing value={(current + 1) / headings.length} />
        </span>
      }
      title={t("toc")}
      className="px-5 py-3"
    >
      <OutlineList
        headings={headings}
        reading={reading}
        onNavigate={() => setOpen(false)}
        mirrored
      />
    </CornerMenu>
  );
}
