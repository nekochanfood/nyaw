import { Collapsible } from "@base-ui/react/collapsible";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import Link from "fumadocs-core/link";
import type { Folder, Node } from "fumadocs-core/page-tree";
import { useState } from "react";

import {
  CategoryLine,
  childPadding,
  lineShape,
  lineX,
  OUTER_PADDING,
  useStops,
} from "@/docs/categoryLine";
import { type DotState, dotClass, dotState, lineLength, reachedDot } from "@/docs/dot";
import { LineIntro, LineMotionProvider, useLineMotion } from "@/docs/lineMotion";
import { contains } from "@/docs/linePlan";
import { useT } from "@/i18n/index";
import { cx, quietTextClass, textIconClass } from "@/ui/variants";

/**
 * 目次の項目の行。アイコンはサーバーが HTML にして渡すので、包む要素を指定して、大きさと位置（textIconClass と
 * 同じく文字のベースラインにそろえる）を当てる
 */
const ROW =
  "flex w-full cursor-pointer items-baseline gap-2 rounded-md py-2 pe-3 text-start text-sm leading-5 select-none transition-colors duration-(--duration-slow) ease-out hover:bg-control-on-background [&>span:has(>svg)]:-mt-1.5 [&>span:has(>svg)]:flex [&>span:has(>svg)]:translate-y-[calc(50%-0.37em)] [&_svg]:size-4 [&_svg]:shrink-0";

type EntryProps = {
  node: Node;
  url: string;
  onNavigate?: () => void;
  /** 行の左端の余白（px） */
  padding: number;
  /** カテゴリの深さ */
  depth: number;
  /** 項目の行（ページのリンク、カテゴリの開閉ボタン）にポインターが乗った、外れた。中の項目では呼ばない */
  onHover?: (hovering: boolean) => void;
};

/** ページとカテゴリの一覧。左の目次と、狭い画面のページ一覧で使う */
export function PageList({
  nodes,
  url,
  onNavigate,
}: {
  nodes: Node[];
  url: string;
  onNavigate?: () => void;
}) {
  return (
    <LineMotionProvider nodes={nodes} url={url}>
      <ul className="flex flex-col gap-0.5">
        {nodes.map((node) => (
          <li key={node.$id}>
            <Entry
              node={node}
              url={url}
              onNavigate={onNavigate}
              padding={OUTER_PADDING}
              depth={0}
            />
          </li>
        ))}
      </ul>
    </LineMotionProvider>
  );
}

function Entry({ node, url, onNavigate, padding, depth, onHover }: EntryProps) {
  const style = { paddingInlineStart: padding };
  if (node.type === "folder") {
    return (
      <Category
        folder={node}
        url={url}
        onNavigate={onNavigate}
        padding={padding}
        depth={depth}
        onHover={onHover}
      />
    );
  }
  if (node.type === "separator") {
    return (
      <p className="pt-4 pb-1 text-xs font-bold" style={style}>
        {node.name}
      </p>
    );
  }
  const current = node.url === url;
  return (
    <Link
      href={node.url}
      aria-current={current ? "page" : undefined}
      onClick={onNavigate}
      onMouseEnter={() => onHover?.(true)}
      onMouseLeave={() => onHover?.(false)}
      className={cx(
        ROW,
        current ? "bg-control-on-background font-bold text-neutral-text" : quietTextClass,
      )}
      style={style}
    >
      {node.icon}
      <span className="min-w-0 flex-1">{node.name}</span>
    </Link>
  );
}

/** カテゴリの中の 1 項目と、その点。点の乗せた見た目は、この項目の行だけで決める（中の項目に乗せても変えない） */
function Item({
  node,
  x,
  state,
  ...entry
}: Omit<EntryProps, "onHover"> & { x: number; state: DotState }) {
  const [hovering, setHovering] = useState(false);
  return (
    <li className="relative">
      <Entry node={node} onHover={setHovering} {...entry} />
      {/* 点は項目の面の上に描く。押す操作は下の項目に通す */}
      <span
        aria-hidden
        data-dot={state}
        className="pointer-events-none absolute top-[13px]"
        style={{ left: x - 5 }}
      >
        <span
          className={dotClass(
            state,
            // 乗せた項目の点は、次に開く項目の輪にする
            state === "ahead" && hovering ? "scale-100 bg-transparent" : "",
          )}
        />
      </span>
    </li>
  );
}

/**
 * 折りたためるカテゴリ。中の項目には点を並べ、カテゴリのアイコンから開いているページまでを Blue の線で
 * つなぐ。線と点の形は右の見出しの一覧（DocsToc）とそろえる。開いているページを含むカテゴリは開く
 */
function Category({
  folder,
  url,
  onNavigate,
  padding,
  depth,
  onHover,
}: Omit<EntryProps, "node"> & { folder: Folder }) {
  const active = contains(folder, url);
  const [open, setOpen] = useState(active || !!folder.defaultOpen);
  const current = folder.children.findIndex((child) => contains(child, url));
  const { position, reveal, childIntro } = useLineMotion(folder.$id ?? "", open, current);
  // ページを移って、開いているページがこのカテゴリに入ったら開く
  const [wasActive, setWasActive] = useState(active);
  if (active !== wasActive) {
    setWasActive(active);
    if (active) {
      if (!open) reveal();
      setOpen(true);
    }
  }
  const toggle = (next: boolean) => {
    setOpen(next);
    if (next) reveal();
  };
  // 開いているページがこのカテゴリの中にあるとき、親の線はこのカテゴリの点で止まる。ここから先は、その点から曲がって
  // このカテゴリの縦線へつなぎ、1 本の線にする。縮む間も形を変えず（position が線の始まりに戻るまで）、線が途中で
  // 別の線に見えないようにする
  const shape = lineShape(depth > 0 && (active || position > -1));
  const { ref, stops, hasLineRoom } = useStops(open, shape);
  // 閉じる動きの間は position を使わない。線と点は開いたときのままにして、線は CategoryLine の maxHeight で
  // パネルの下端に合わせて縮める
  const shown = open ? position : current;
  const reached = reachedDot(shown);
  const length = Math.max(0, lineLength(stops, shown));
  const x = lineX(depth);
  return (
    <Collapsible.Root ref={ref} open={open} onOpenChange={toggle} className="relative">
      <div>
        <Collapsible.Trigger
          className={cx(ROW, quietTextClass, "font-bold")}
          style={{ paddingInlineStart: padding }}
          onMouseEnter={() => onHover?.(true)}
          onMouseLeave={() => onHover?.(false)}
        >
          {folder.icon}
          <span className="min-w-0 flex-1">{folder.name}</span>
          <CaretDown
            aria-hidden
            weight="bold"
            className={cx(
              textIconClass,
              "!size-3.5 transition-transform duration-(--duration-normal) motion-reduce:transition-none",
              !open && "-rotate-90",
            )}
          />
        </Collapsible.Trigger>
      </div>
      <Collapsible.Panel className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-(--duration-normal) ease-out data-ending-style:h-0 data-starting-style:h-0 motion-reduce:transition-none">
        <LineIntro value={childIntro}>
          <ul className="flex flex-col gap-0.5 pt-0.5">
            {folder.children.map((child, i) => {
              // 線が始まりにあるとき（開いているページがないカテゴリ）は、次の項目もない
              const state = reached < 0 ? "ahead" : dotState(i, reached);
              return (
                <Item
                  key={child.$id}
                  node={child}
                  url={url}
                  onNavigate={onNavigate}
                  padding={childPadding(depth)}
                  depth={depth + 1}
                  x={x}
                  state={state}
                />
              );
            })}
          </ul>
        </LineIntro>
      </Collapsible.Panel>
      <CategoryLine
        x={x}
        shape={shape}
        length={length}
        bent={shape.head > 0 && (open || hasLineRoom) && length > 0}
      />
    </Collapsible.Root>
  );
}

/** 本文の左の目次。狭い画面では出さず、本文の上の帯（DocsBar）からページ一覧を開く */
export function DocsSidebar({ nodes, url }: { nodes: Node[]; url: string }) {
  const t = useT("docs");
  return (
    <>
      <div
        id="docs-sidebar"
        className="sticky top-(--fd-docs-row-1) z-20 flex justify-end self-start p-(--docs-panel-gap) [grid-area:sidebar] max-md:hidden md:layout:[--fd-sidebar-width:268px]"
      >
        {/*
        目次は、本文から独立した角丸のパネルにする。パネルは列の端から --docs-panel-gap だけ内側に置くので、
        項目の左端（アイコン）はヘッダーのロゴと同じく箱の端から --content-pad-x、1 行目の文字は上端から同じ距離に
        なるよう、パネルの内側の余白からその分を引く。下の余白は左右と同じにする。角は、項目（rounded-md）の半径に、項目までの余白（0.5rem）を
        足した同心の半径にする。高さは項目に合わせ、画面に収まらないときだけスクロールさせる。列は右の見出しの一覧
        （column.ts）と違い、高さを 0 にせず、本文の領域の下端で止まる。下を切り取らせると、ページの末尾でパネルの
        下が平らに切れて見える
      */}
        <nav
          aria-label={t("pages")}
          data-own-scroll
          className="max-h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1)-2*var(--docs-panel-gap))] w-full self-start overflow-y-auto overscroll-contain rounded-[calc(var(--radius-md)+0.5rem)] bg-card px-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))] pt-[calc(var(--content-pad-x)-0.5rem-var(--docs-panel-gap))] pb-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))]"
        >
          <PageList nodes={nodes} url={url} />
        </nav>
      </div>
      {/*
        ページの末尾でパネルが上へ押し上げられても、上端が平らに切れて見えないように、パネルの上端の位置に
        固定して、すき間を地の色で塗り、パネルと同じ丸みの上の角を描く。中身は面の色へ短く溶かす。先頭では
        パネルの角と上の余白にぴったり重なるので、見た目は変わらない。押す操作は、下の項目に通す
      */}
      <div
        aria-hidden
        data-panel-cap
        className="pointer-events-none sticky top-(--fd-docs-row-1) z-20 self-start overflow-hidden px-(--docs-panel-gap) [grid-area:sidebar] max-md:hidden"
      >
        {/* すき間に隠れた項目は押せないようにする */}
        <div className="pointer-events-auto h-(--docs-panel-gap)" />
        <div className="h-[calc(var(--radius-md)+0.5rem)] rounded-t-[calc(var(--radius-md)+0.5rem)] bg-linear-to-b from-card to-transparent to-60% shadow-[0_0_0_2rem_var(--frame)]" />
      </div>
    </>
  );
}
