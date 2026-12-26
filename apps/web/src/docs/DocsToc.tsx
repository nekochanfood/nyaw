import { TextAlignLeft } from "@phosphor-icons/react/dist/csr/TextAlignLeft";
import { useLayoutEffect, useRef, useState } from "react";

import { columnClass } from "@/docs/column";
import { dotClass, dotState } from "@/docs/dot";
import {
  DOT_CENTRE,
  DOT_OVERLAP,
  DOT_RADIUS,
  dotX,
  type Heading,
  INDENT,
  segmentPath,
} from "@/docs/outline";
import type { Reading } from "@/docs/useReadingPosition";
import { useT } from "@/i18n/index";
import { cx, quietTextClass, textIconClass } from "@/ui/variants";

/**
 * ドットの下の線。上から `progress`（0から1）の分だけ引き、先端は丸くする。読んでいない区間には線を
 * 引かない。角の丸みが歪まないよう、実際の高さを計測して px のまま描画する
 */
function Segment({
  from,
  to,
  width,
  progress,
  mirrored,
}: {
  from: number;
  to: number;
  width: number;
  progress: number;
  mirrored: boolean;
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
      // 右に置くときは、左に置く形をそのまま左右に反転する
      className={cx("pointer-events-none absolute", mirrored ? "right-0 -scale-x-100" : "left-0")}
      style={{
        width,
        // 点の中心ではなく縁から縁までにして、中が空いた点を貫かないようにする
        top: DOT_CENTRE + DOT_RADIUS - DOT_OVERLAP,
        bottom: -(DOT_CENTRE - DOT_RADIUS + DOT_OVERLAP),
      }}
    >
      <svg
        width={width}
        height={height}
        className="block overflow-visible fill-none stroke-progress"
      >
        {/* クリッピングすると先端が平らになるので、長さを1とした破線の指定で、引く分だけを描画する */}
        {progress > 0 && (
          <path
            data-line
            d={segmentPath(from, to, height)}
            pathLength={1}
            strokeWidth={2}
            strokeLinecap="round"
            strokeDasharray="1 1"
            strokeDashoffset={1 - progress}
          />
        )}
      </svg>
    </span>
  );
}

/**
 * 見出しをドットとして並べ、読み進めた位置までドットを Blue で塗って線でつなぐ。ドットの形状は、読んだ見出しが塗り、
 * 次の見出しがリング、その先が小さな円、読んでいる見出しは周囲を薄く光らせる。`mirrored` ではドットと線を右に
 * 置き、見出しを右揃えにする
 */
export function OutlineList({
  headings,
  reading: { position, current, jumpTo },
  onNavigate,
  mirrored = false,
}: {
  headings: Heading[];
  reading: Reading;
  onNavigate?: () => void;
  mirrored?: boolean;
}) {
  // いちばん浅い見出しの階層を0に正規化する
  const shallowest = Math.min(...headings.map((heading) => heading.depth));
  const levels = headings.map((heading) => heading.depth - shallowest);
  const lineWidth = dotX(Math.max(...levels)) + 2;
  const go = (index: number) => () => {
    jumpTo(index);
    onNavigate?.();
  };
  return (
    <ol>
      {headings.map((heading, i) => (
        <li
          key={heading.url}
          data-menu-item
          data-lit={position >= i || undefined}
          className="relative"
        >
          {i < headings.length - 1 && (
            <Segment
              from={dotX(levels[i]!)}
              to={dotX(levels[i + 1]!)}
              width={lineWidth}
              progress={Math.min(1, Math.max(0, position - i))}
              mirrored={mirrored}
            />
          )}
          {/* 点も押せるように、当たり判定を広げたリンクで包む。読み上げとキーボードは右のリンクを使う */}
          <a
            href={heading.url}
            onClick={go(i)}
            aria-hidden
            tabIndex={-1}
            className={cx(
              "absolute flex size-6 -translate-y-1/2 items-center justify-center",
              mirrored ? "translate-x-1/2" : "-translate-x-1/2",
            )}
            style={{ [mirrored ? "right" : "left"]: dotX(levels[i]!), top: DOT_CENTRE }}
          >
            <span className={dotClass(dotState(i, current))} />
          </a>
          <a
            href={heading.url}
            onClick={go(i)}
            aria-current={i === current ? "location" : undefined}
            className={cx(
              "block py-1.5 text-sm leading-5 wrap-anywhere transition-colors duration-(--duration-slow) ease-out",
              mirrored && "text-right",
              i === current ? "text-neutral-text" : quietTextClass,
            )}
            style={{ [mirrored ? "paddingRight" : "paddingLeft"]: 24 + levels[i]! * INDENT }}
          >
            {heading.title}
          </a>
        </li>
      ))}
    </ol>
  );
}

/** 本文の右に置く見出しの一覧。右に出す幅がないときは、右上の角のボタン（DocsOutline）が一覧を開く */
export function DocsToc({ headings, reading }: { headings: Heading[]; reading: Reading }) {
  const t = useT("docs");

  // 見出しがなくても、列の幅は空けておく
  if (headings.length === 0) {
    return <div id="nd-toc-placeholder" className="hidden xl:layout:[--fd-toc-width:268px]" />;
  }

  return (
    <div
      id="nd-toc"
      // 1行目は、題名と同じ高さ（--docs-pad-top）にする
      className={cx(
        columnClass,
        "w-(--fd-toc-width) flex-col pe-(--content-pad-x) pt-(--docs-pad-top) pb-(--content-pad-x) [grid-area:toc] max-xl:hidden xl:layout:[--fd-toc-width:268px]",
      )}
    >
      <h3
        id="toc-title"
        className="mb-3 inline-flex items-baseline gap-1.5 text-sm text-neutral-text-low"
      >
        <TextAlignLeft aria-hidden className={cx(textIconClass, "size-4")} />
        {t("toc")}
      </h3>
      {/* ドットの周りの光が切れないよう、左右に余白を持つコンテナでスクロールする */}
      <nav aria-labelledby="toc-title" className="-mx-2 min-h-0 overflow-y-auto px-2 py-1">
        <OutlineList headings={headings} reading={reading} />
      </nav>
    </div>
  );
}
