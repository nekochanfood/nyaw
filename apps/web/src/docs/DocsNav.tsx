import { Collapsible } from "@base-ui/react/collapsible";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { Link } from "@tanstack/react-router";
import type { Folder, Node } from "fumadocs-core/page-tree";
import {
  createContext,
  type ReactNode,
  type Ref,
  useContext,
  useLayoutEffect,
  useState,
} from "react";

import {
  CategoryLine,
  CHILD_PADDING,
  LINE_TOP,
  LINE_X,
  OUTER_PADDING,
  useFlatStops,
} from "@/docs/categoryLine";
import { DOT_RADIUS, type DotState, dotClass, dotState, lineLength, reachedDot } from "@/docs/dot";
import { LineMotionProvider, useLineTip } from "@/docs/lineMotion";
import { contains, flatIds, tipIndex } from "@/docs/linePlan";
import { useT } from "@/i18n/index";
import { cx, quietTextClass, textIconClass } from "@/ui/variants";

/**
 * 目次の項目の行。アイコンはサーバーが HTML にして渡すので、包む要素を指定して、大きさと位置（textIconClass と
 * 同じく文字のベースラインにそろえる）を当てる
 */
const ROW =
  "flex w-full cursor-pointer items-baseline gap-2 rounded-md py-2 pe-3 text-start text-sm leading-5 select-none transition-colors duration-(--duration-slow) ease-out hover:bg-control-on-background [&>span:has(>svg)]:-mt-1.5 [&>span:has(>svg)]:flex [&>span:has(>svg)]:translate-y-[calc(50%-0.37em)] [&_svg]:size-4 [&_svg]:shrink-0";

/**
 * いちばん外のカテゴリの中の点の状態（項目の $id で引く）。入れ子のカテゴリは線を持たず、中の点もいちばん外の
 * カテゴリの 1 本の線で塗る
 */
const DotStateContext = createContext<(id: string) => DotState>(() => "ahead");

/** いちばん外のカテゴリの点の位置を測り直す。入れ子のカテゴリを開閉したときに呼ぶ */
const MeasureContext = createContext<() => void>(() => {});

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
          <li key={node.$id} data-menu-item>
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
    const props = { folder: node, url, onNavigate, padding, depth, onHover };
    return depth === 0 ? <LinedCategory {...props} /> : <Category {...props} />;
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
      to={node.url}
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

/**
 * カテゴリの中の 1 項目と、その点。点の乗せた見た目は、この項目の行だけで決める（中の項目に乗せても変えない）。
 * 線の位置を測るため、項目に $id を付ける（useFlatStops）
 */
function Item({ node, ...entry }: Omit<EntryProps, "onHover">) {
  const [hovering, setHovering] = useState(false);
  const state = useContext(DotStateContext)(node.$id ?? "");
  return (
    <li className="relative" data-nav-item={node.$id ?? ""}>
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

type CategoryProps = Omit<EntryProps, "node"> & { folder: Folder };

/**
 * 折りたためるカテゴリの開閉の状態。開いているページを含むカテゴリは開き、ページを移ってそのページが中に
 * 入ったときも開く
 */
function useCategoryOpen(folder: Folder, url: string) {
  const active = contains(folder, url);
  const [open, setOpen] = useState(active || !!folder.defaultOpen);
  const [wasActive, setWasActive] = useState(active);
  if (active !== wasActive) {
    setWasActive(active);
    if (active) setOpen(true);
  }
  return [open, setOpen] as const;
}

/**
 * 折りたためるカテゴリ。中の項目には点を並べる。中の項目は深さに応じて右へずらさないので、入れ子のカテゴリの
 * 点は、いちばん外のカテゴリの点と同じ列に並ぶ。`children` は項目の後に置くもの（線）
 */
function Category({
  folder,
  url,
  onNavigate,
  padding,
  depth,
  onHover,
  open: controlled,
  rootRef,
  children,
}: CategoryProps & {
  open?: readonly [boolean, (open: boolean) => void];
  rootRef?: Ref<HTMLDivElement>;
  children?: ReactNode;
}) {
  const own = useCategoryOpen(folder, url);
  const [open, setOpen] = controlled ?? own;
  // 中の項目が増減したら、画面を描く前に線の点の並びを測り直す
  const measure = useContext(MeasureContext);
  useLayoutEffect(() => measure(), [open, measure]);
  return (
    <Collapsible.Root ref={rootRef} open={open} onOpenChange={setOpen} className="relative">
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
      <Collapsible.Panel
        data-nav-panel
        className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-(--duration-normal) ease-out data-ending-style:h-0 data-starting-style:h-0 motion-reduce:transition-none"
      >
        <ul className="flex flex-col gap-0.5 pt-0.5">
          {folder.children.map((child) => (
            <Item
              key={child.$id}
              node={child}
              url={url}
              onNavigate={onNavigate}
              padding={CHILD_PADDING}
              depth={depth + 1}
            />
          ))}
        </ul>
      </Collapsible.Panel>
      {children}
    </Collapsible.Root>
  );
}

/**
 * いちばん外のカテゴリ。カテゴリのアイコンから開いているページまでを Blue の線でつなぐ。線と点の形は右の
 * 見出しの一覧（DocsToc）とそろえる。線はこのカテゴリに 1 本だけ置き、入れ子のカテゴリの中の点まで、途中の
 * カテゴリの点で止まらずに 1 本で伸び縮みする（点の並びは、入れ子のカテゴリの中を含めて画面の上からの順）。
 * 閉じた入れ子のカテゴリの中のページを開いているときは、そのカテゴリの点まで引く
 */
function LinedCategory(props: CategoryProps) {
  const { folder, url } = props;
  const [open, setOpen] = useCategoryOpen(folder, url);
  // 最初の描画（サーバーの描画とハイドレーション）は、開閉の初めの状態から並びを決める。以後は画面から測る
  const { ref, ids, stops, measure } = useFlatStops(open, () =>
    open
      ? flatIds(
          folder.children,
          (node) => contains(node, url) || (node.type === "folder" && !!node.defaultOpen),
        )
      : [],
  );
  const tip = open ? tipIndex(folder.children, ids, url) : -1;
  const position = useLineTip(folder.$id ?? "", ids, tip, url);
  // 閉じる動きの間は、線と点を開いていたときのままにして、線は CategoryLine の maxHeight でパネルの下端に
  // 合わせて縮める
  const [kept, setKept] = useState(position);
  if (open && kept !== position) setKept(position);
  const shown = open ? position : kept;
  const reached = reachedDot(shown);
  const length = Math.max(0, lineLength(stops, shown));
  const stateOf = (id: string): DotState => {
    const index = ids.indexOf(id);
    return index < 0 || reached < 0 ? "ahead" : dotState(index, reached);
  };
  return (
    <MeasureContext.Provider value={measure}>
      <DotStateContext.Provider value={stateOf}>
        <Category {...props} open={[open, setOpen]} rootRef={ref}>
          <CategoryLine top={LINE_TOP} length={length} />
        </Category>
      </DotStateContext.Provider>
    </MeasureContext.Provider>
  );
}

/** 本文の左の目次。狭い画面では出さず、左上の角のボタン（PageSheet）からページ一覧を開く */
export function DocsSidebar({ nodes, url }: { nodes: Node[]; url: string }) {
  const t = useT("docs");
  return (
    <>
      <div
        id="docs-sidebar"
        className="sticky top-(--fd-docs-row-1) z-20 flex justify-end self-start p-(--docs-panel-gap) pt-[calc(var(--docs-panel-gap)+var(--notch-depth))] [grid-area:sidebar] max-md:hidden md:layout:[--fd-sidebar-width:268px]"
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
          className="max-h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1)-var(--notch-depth)-2*var(--docs-panel-gap))] w-full self-start overflow-y-auto overscroll-contain rounded-[calc(var(--radius-md)+0.5rem)] bg-card px-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))] pt-[calc(var(--content-pad-x)-0.5rem-var(--docs-panel-gap))] pb-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))]"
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
        {/* 角の凹みの分の空き。押し上げられたパネルの中身が、この空きに見えないように地で覆う */}
        <div className="pointer-events-auto mx-[calc(-1*var(--docs-panel-gap))] h-(--notch-depth) bg-frame" />
        {/* すき間に隠れた項目は押せないようにする */}
        <div className="pointer-events-auto h-(--docs-panel-gap)" />
        <div className="h-[calc(var(--radius-md)+0.5rem)] rounded-t-[calc(var(--radius-md)+0.5rem)] shadow-[0_0_0_2rem_var(--frame)]" />
      </div>
    </>
  );
}
