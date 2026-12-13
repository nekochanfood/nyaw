import { Collapsible } from "@base-ui/react/collapsible";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import Link from "fumadocs-core/link";
import type { Folder, Node } from "fumadocs-core/page-tree";
import { useCallback, useEffect, useState } from "react";

import {
  CategoryLine,
  CHILD_PADDING,
  LINE_X,
  lineTop,
  OUTER_PADDING,
  useStops,
} from "@/docs/categoryLine";
import {
  categoryDotState,
  DOT_RADIUS,
  type DotState,
  dotClass,
  lineLength,
  reachedDot,
} from "@/docs/dot";
import { LineIntro, LineMotionProvider, useLineMotion } from "@/docs/lineMotion";
import { contains, type Flow, NO_FLOW, restingFlow } from "@/docs/linePlan";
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
  /**
   * 親の線が、このカテゴリの点の中心からどこまで来ているか（px）。親の線がこのカテゴリを通り越して先の項目へ
   * 伸びるとき、中の項目の点は同じ列にあり線の下になるので、線が届いた点を塗る。届いていなければ負
   */
  reach?: number;
  /** 線の様子（Flow）を、親のカテゴリへ伝える */
  onFlow?: (flow: Flow) => void;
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

function Entry({ node, url, onNavigate, padding, depth, onHover, reach, onFlow }: EntryProps) {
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
        reach={reach}
        onFlow={onFlow}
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
function Item({ node, state, ...entry }: Omit<EntryProps, "onHover"> & { state: DotState }) {
  const [hovering, setHovering] = useState(false);
  return (
    <li className="relative">
      <Entry node={node} onHover={setHovering} {...entry} />
      {/* 点は項目の面の上に描く。押す操作は下の項目に通す */}
      <span
        aria-hidden
        data-dot={state}
        className="pointer-events-none absolute top-[13px]"
        style={{ left: LINE_X - DOT_RADIUS }}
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
 * つなぐ。線と点の形は右の見出しの一覧（DocsToc）とそろえる。開いているページを含むカテゴリは開く。
 * 中の項目は深さに応じて右へずらさないので、入れ子のカテゴリの点と線は、親の点と線と同じ列に並ぶ
 */
function Category({
  folder,
  url,
  onNavigate,
  padding,
  depth,
  onHover,
  reach = -1,
  onFlow,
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
  // 開いているページがこのカテゴリの中にあるとき、親の線はこのカテゴリの点で止まる。ここから先は、同じ列にある
  // その点から、このカテゴリの線をまっすぐ延ばし、1 本の線にする
  const top = lineTop(depth > 0);
  const { ref, stops } = useStops(open, top);
  // 閉じる動きの間は position を使わない。線と点は開いたときのままにして、線は CategoryLine の maxHeight で
  // パネルの下端に合わせて縮める
  const shown = open ? position : current;
  const reached = reachedDot(shown);
  const length = Math.max(0, lineLength(stops, shown));
  // 線の先。親の線がこのカテゴリを通り越しているときは、その先まで（中の項目の点は、その線の下にある）
  const tip = Math.max(length, reach);
  // 中の入れ子のカテゴリの線の様子（項目の番号で引く）
  const [flows, setFlows] = useState<ReadonlyMap<number, Flow>>(new Map());
  const setFlow = useCallback(
    (index: number, flow: Flow) =>
      setFlows((previous) => {
        const old = previous.get(index);
        if (old?.continues === flow.continues && old.hasNext === flow.hasNext) return previous;
        return new Map(previous).set(index, flow);
      }),
    [],
  );
  // 中のカテゴリが様子を伝えてくるまでは、止まっているときの様子にする（サーバーの描画で点の見た目を変えない）
  const flowAt = (index: number) => {
    const child = folder.children[index];
    return flows.get(index) ?? (child ? restingFlow(child, url) : NO_FLOW);
  };
  // 線がこのカテゴリの点から中の項目へ続いているか。続いていれば、親はこのカテゴリの点を通り過ぎた点として塗る
  const continues = open && reached >= 0;
  // 線の先の点の次の点がこのカテゴリの中にあれば、親はその次の項目を次の点にしない（同じ列に次の点が 2 つ並ぶ）
  const hasNext = continues && (reached < folder.children.length - 1 || flowAt(reached).hasNext);
  useEffect(() => {
    onFlow?.({ continues, hasNext });
  }, [onFlow, continues, hasNext]);
  const stateOf = (index: number) =>
    categoryDotState({
      index,
      reached,
      stop: stops[index],
      reach,
      continues: flowAt(index).continues,
      nextInside: flowAt(reached).hasNext,
    });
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
            {folder.children.map((child, i) => (
              <Item
                key={child.$id}
                node={child}
                url={url}
                onNavigate={onNavigate}
                padding={CHILD_PADDING}
                depth={depth + 1}
                state={stateOf(i)}
                reach={tip - (stops[i] ?? Infinity)}
                onFlow={child.type === "folder" ? (flow) => setFlow(i, flow) : undefined}
              />
            ))}
          </ul>
        </LineIntro>
      </Collapsible.Panel>
      <CategoryLine top={top} length={length} />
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
        ページの末尾でパネルが上へ押し上げられても、中身を角丸のパネルの形で切り抜いて見せる。パネルの上端の
        位置に固定した枠で、外側（すき間と上の角の外）を地の色で覆う。スクロールと同時に動き、JavaScript は
        要らない。グラデーションは重ねない。先頭ではパネルの角にぴったり重なるので、見た目は変わらない。角丸の
        中の押す操作は、下の項目に通す
      */}
      <div
        aria-hidden
        data-panel-cap
        className="pointer-events-none sticky top-(--fd-docs-row-1) z-20 self-start overflow-hidden px-(--docs-panel-gap) [grid-area:sidebar] max-md:hidden"
      >
        {/* すき間に隠れた項目は押せないようにする */}
        <div className="pointer-events-auto h-(--docs-panel-gap)" />
        <div className="h-[calc(var(--radius-md)+0.5rem)] rounded-t-[calc(var(--radius-md)+0.5rem)] shadow-[0_0_0_2rem_var(--frame)]" />
      </div>
    </>
  );
}
