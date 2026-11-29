import { TextAlignLeft } from "@phosphor-icons/react/dist/csr/TextAlignLeft";
import type { TOCItemType } from "fumadocs-core/toc";
import { useLayoutEffect, useRef, useState } from "react";

import { DOT_CENTRE, DOT_OVERLAP, DOT_RADIUS, dotX, INDENT, segmentPath } from "@/docs/tocProgress";
import { useReadingPosition } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { cx } from "@/ui/variants";

/** 一覧に出す見出しの階層 */
const DEPTHS = [2, 3, 4];

/**
 * 点の下の線。上から `progress`（0 から 1）の分だけ見せる。読んでいない区間には線を引かない。
 * 角の丸みが歪まないよう、実際の高さを測って px のまま描く
 */
function Segment({
  from,
  to,
  width,
  progress,
}: {
  from: number;
  to: number;
  width: number;
  progress: number;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [height, setHeight] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setHeight(el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return (
    <span
      ref={ref}
      aria-hidden
      data-segment
      className="pointer-events-none absolute left-0"
      style={{
        width,
        // 点の中心ではなく縁から縁までにして、中が空いた点を貫かないようにする
        top: DOT_CENTRE + DOT_RADIUS - DOT_OVERLAP,
        bottom: -(DOT_CENTRE - DOT_RADIUS + DOT_OVERLAP),
        clipPath: `inset(0 0 ${(1 - progress) * 100}% 0)`,
      }}
    >
      <svg
        width={width}
        height={height}
        className="block overflow-visible fill-none stroke-ctp-blue"
      >
        <path d={segmentPath(from, to, height)} strokeWidth={2} />
      </svg>
    </span>
  );
}

/**
 * 本文の右に置く見出しの一覧。見出しを縦の線でつないだ点として並べ、読み進めた位置まで点と線を
 * Blue で塗る。点の形は、読んだ見出しが塗り、次の見出しが輪、その先が小さな丸、読んでいる見出しは
 * 大きくして周りを薄く光らせる。狭い画面では出さず、本文の上の見出しの帯（fumadocs-ui）を使う
 */
export function DocsToc({ items }: { items: TOCItemType[] }) {
  const t = useT("docs");
  const headings = items
    .filter((item) => DEPTHS.includes(item.depth))
    .map((item) => ({ ...item, id: decodeURIComponent(item.url.slice(1)) }));
  const { position, jumpTo } = useReadingPosition(headings.map((heading) => heading.id));

  // 見出しがなくても、列の幅は空けておく
  if (headings.length === 0) {
    return <div id="nd-toc-placeholder" className="hidden xl:layout:[--fd-toc-width:268px]" />;
  }

  // いちばん浅い見出しの階層を 0 にそろえる
  const shallowest = Math.min(...headings.map((heading) => heading.depth));
  const levels = headings.map((heading) => heading.depth - shallowest);
  const lineWidth = dotX(Math.max(...levels)) + 2;
  const current = position < 0 ? -1 : Math.floor(position);

  return (
    <div
      id="nd-toc"
      className="sticky top-(--fd-docs-row-1) flex h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1))] w-(--fd-toc-width) flex-col [grid-area:toc] max-xl:hidden xl:layout:[--fd-toc-width:268px]"
    >
      <h3
        id="toc-title"
        className="mb-3 inline-flex items-center gap-1.5 text-sm text-neutral-text-low"
      >
        <TextAlignLeft aria-hidden className="size-4" />
        {t("toc")}
      </h3>
      {/* 大きくした点と光が切れないよう、左右に余白を持つ箱でスクロールする */}
      <nav aria-labelledby="toc-title" className="-mx-2 min-h-0 overflow-y-auto px-2 py-1">
        <ol>
          {headings.map((heading, i) => {
            const lit = position >= i;
            const next = i === current + 1;
            return (
              <li key={heading.url} data-lit={lit || undefined} className="relative">
                {i < headings.length - 1 && (
                  <Segment
                    from={dotX(levels[i]!)}
                    to={dotX(levels[i + 1]!)}
                    width={lineWidth}
                    progress={Math.min(1, Math.max(0, position - i))}
                  />
                )}
                {/* 点も押せるように、当たり判定を広げたリンクで包む。読み上げとキーボードは右のリンクを使う */}
                <a
                  href={heading.url}
                  onClick={() => jumpTo(i)}
                  aria-hidden
                  tabIndex={-1}
                  className="absolute flex size-6 -translate-x-1/2 -translate-y-1/2 items-center justify-center"
                  style={{ left: dotX(levels[i]!), top: DOT_CENTRE }}
                >
                  <span
                    className={cx(
                      "size-2.5 shrink-0 rounded-full border-2 transition-[background-color,border-color,scale,box-shadow] duration-(--duration-quick) motion-reduce:transition-none",
                      lit ? "border-ctp-blue bg-ctp-blue" : "border-ctp-surface2",
                      !lit && !next && "scale-60 bg-ctp-surface2",
                      i === current &&
                        "scale-140 shadow-[0_0_0_3px_color-mix(in_oklab,var(--ctp-blue)_25%,transparent)]",
                    )}
                  />
                </a>
                <a
                  href={heading.url}
                  onClick={() => jumpTo(i)}
                  aria-current={i === current ? "location" : undefined}
                  className={cx(
                    "block py-1.5 text-sm leading-5 wrap-anywhere",
                    i === current
                      ? "text-neutral-text"
                      : "text-neutral-text-low hover:text-neutral-text",
                  )}
                  style={{ paddingInlineStart: 24 + levels[i]! * INDENT }}
                >
                  {heading.title}
                </a>
              </li>
            );
          })}
        </ol>
      </nav>
    </div>
  );
}
