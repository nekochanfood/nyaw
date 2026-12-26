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

/** 読み進めた割合（0から1）を示すリング */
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
        // 長さ0の線も端の丸みが見えるので、読み始める前は隠す。visibility も遷移させて、空に戻るときは
        // 線が縮みきってから隠す
        className={cx(
          "stroke-progress transition-[stroke-dashoffset,visibility] duration-(--duration-normal) motion-reduce:transition-none",
          value > 0 ? "visible" : "invisible",
        )}
      />
    </svg>
  );
}

/** 名前を押し出すイージング（ease-out の quint） */
const PUSH_EASING = "cubic-bezier(0.22, 1, 0.36, 1)";
/** ボタンとノッチの幅を変えるイージング */
const WIDTH_EASING = "cubic-bezier(0.45, 0, 0.15, 1)";

/**
 * 読んでいる見出しの名前。変わると、新しい名前が前の名前を押し出す。後の見出しへは下から、前の見出しへは
 * 上から入る
 */
function PushLabel({ id, order, text }: { id: string; order: number; text: ReactNode }) {
  const [label, setLabel] = useState({ id, order, text, previous: null as ReactNode, side: 1 });
  // 名前は要素のこともあり、描画のたびに再生成されうるので、変わったかは id と順番で判定する
  if (label.id !== id || label.order !== order) {
    const side = order < label.order ? -1 : 1;
    setLabel({ id, order, text, previous: label.text, side });
  }
  const box = useRef<HTMLSpanElement>(null);
  // 途中の幅は次の動きの始点に、名前が収まる幅は押し出す名前に使う
  const width = useRef({ shown: 0, settled: 0 });
  const resizing = useRef(false);
  useLayoutEffect(() => {
    const el = box.current!;
    const resize = new ResizeObserver(([entry]) => {
      const shown = entry!.contentRect.width;
      width.current.shown = shown;
      if (!resizing.current) width.current.settled = shown;
    });
    resize.observe(el);
    return () => resize.disconnect();
  }, []);

  useLayoutEffect(() => {
    const el = box.current!;
    const [next, previous] = el.children as HTMLCollectionOf<HTMLElement>;
    if (!previous) return;
    // 幅のアニメーションを外した状態で、画面の上限を含めた次の名前の幅を測る
    const to = parseFloat(getComputedStyle(el).width);
    const { shown, settled } = width.current;
    width.current.settled = to;
    const reduce = reducedMotion();
    if (reduce || shown === 0) {
      setLabel((label) => ({ ...label, previous: null }));
      return;
    }
    const slide = duration("slow");
    const resize = Math.abs(shown - to) < 0.5 ? 0 : duration("quick");
    // 広げてから名前を入れ替え、縮めるときは前の名前を押し出してから幅を変える
    const growing = to > shown;
    const timing = {
      duration: slide,
      delay: growing ? resize : 0,
      easing: PUSH_EASING,
      fill: "both",
    } as const;
    const side = label.side * 100;
    previous.style.width = `${settled}px`;
    // 伸びる途中で次の見出しへ移ると、前の名前はコンテナの端で切られる。狭いコンテナに省略記号だけが残るのを防ぐ
    previous.style.textOverflow = settled > shown + 1 ? "clip" : "";
    resizing.current = true;
    const fit = el.animate(
      { width: [`${shown}px`, `${to}px`] },
      { duration: resize, delay: growing ? 0 : slide, easing: WIDTH_EASING, fill: "both" },
    );
    const out = previous.animate({ translate: ["0 0", `0 ${-side}%`] }, timing);
    const enter = next!.animate({ translate: [`0 ${side}%`, "0 0"] }, timing);
    const finish = growing ? enter : fit;
    // 前の名前を DOM から外すまで、押し出した位置を保つ
    finish.onfinish = () => setLabel((label) => ({ ...label, previous: null }));
    return () => {
      finish.onfinish = null;
      fit.cancel();
      out.cancel();
      enter.cancel();
      resizing.current = false;
    };
  }, [label.id, label.order, label.previous, label.side]);

  // 2つの名前を同じ場所に重ね、右のリング側に整列させる。幅は現在の名前だけで決まる
  return (
    <span
      ref={box}
      data-outline-label
      className="relative -my-1 grid min-w-0 grid-cols-[minmax(0,1fr)] overflow-clip"
    >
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
 * 右に見出しの列が出ない幅で、右上の角（OutlineCorner）に置くボタン。読んでいる見出しの名前と、読み進めた割合のリングを示す。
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
          {/* 幅が変わる名前を左端に置き、リングは右に置く */}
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
