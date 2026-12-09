import { Collapsible } from "@base-ui/react/collapsible";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import Link from "fumadocs-core/link";
import type { Folder, Node } from "fumadocs-core/page-tree";
import { useLayoutEffect, useRef, useState } from "react";

import { dotClass, dotState, lineLength, reachedDot } from "@/docs/dot";
import { useSteppedValue } from "@/docs/tween";
import { useT } from "@/i18n/index";
import { cx, quietTextClass, textIconClass } from "@/ui/variants";

/**
 * 目次の項目の行。アイコンはサーバーが HTML にして渡すので、包む要素を指定して、大きさと位置（textIconClass と
 * 同じく文字のベースラインにそろえる）を当てる
 */
const ROW =
  "flex w-full cursor-pointer items-baseline gap-2 rounded-md py-2 pe-3 text-start text-sm leading-5 select-none transition-colors duration-(--duration-slow) ease-out hover:bg-control-on-background [&>span:has(>svg)]:-mt-1.5 [&>span:has(>svg)]:flex [&>span:has(>svg)]:translate-y-[calc(50%-0.37em)] [&_svg]:size-4 [&_svg]:shrink-0";

/*
  カテゴリの中の項目の寸法（px）。線と点は項目のボタンの中に置き、点の中心はカテゴリのアイコンの中心の
  真下にする。行の高さは 36px で、点の中心は行の上端から 18px
*/
/** 行の左端の余白。いちばん外の項目 */
const PADDING = 12;
/** 線と点の中心の x 座標。`depth` は、中の項目を並べるカテゴリの深さ（いちばん外が 0） */
const lineX = (depth: number) => PADDING + 8 + depth * 24;
/** カテゴリの中の項目の、行の左端の余白。点の右に間を空けてアイコンを置く */
const childPadding = (depth: number) => lineX(depth) + 16;

const contains = (node: Node, url: string): boolean =>
  node.type === "page"
    ? node.url === url
    : node.type === "folder" &&
      (node.index?.url === url || node.children.some((child) => contains(child, url)));

type EntryProps = {
  node: Node;
  url: string;
  onNavigate?: () => void;
  /** 行の左端の余白（px） */
  padding: number;
  /** カテゴリの深さ */
  depth: number;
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
    <ul className="flex flex-col gap-0.5">
      {nodes.map((node) => (
        <li key={node.$id}>
          <Entry node={node} url={url} onNavigate={onNavigate} padding={PADDING} depth={0} />
        </li>
      ))}
    </ul>
  );
}

function Entry({ node, url, onNavigate, padding, depth }: EntryProps) {
  const style = { paddingInlineStart: padding };
  if (node.type === "folder") {
    return (
      <Category folder={node} url={url} onNavigate={onNavigate} padding={padding} depth={depth} />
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

/** 線の上端。カテゴリの行の上端からの位置（px）。アイコン（下の縁は 26px）から離して始める */
const LINE_TOP = 32;
/** 点の中心の、項目の上端からの位置（px） */
const DOT_MIDDLE = 18;
/** カテゴリの行の高さ（px）。ROW の上下の余白と 1 行分の文字の高さ */
const CATEGORY_ROW = 36;

/**
 * 線の始まりから、中の各項目の点の中心までの距離（px）。行は折り返すことがあるので、実際の配置から測る。
 * 閉じているカテゴリは項目を描かないので、空になる
 */
function useStops(open: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const [stops, setStops] = useState<number[]>([]);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const items = [...el.querySelectorAll<HTMLElement>(":scope > div > ul > li")];
      // offsetTop は、位置の基準の el から項目の上端まで
      const next = items.map((item) => item.offsetTop + DOT_MIDDLE - LINE_TOP);
      setStops((previous) => (previous.join() === next.join() ? previous : next));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [open]);
  return { ref, stops };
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
}: Omit<EntryProps, "node"> & { folder: Folder }) {
  const active = contains(folder, url);
  const [open, setOpen] = useState(active || !!folder.defaultOpen);
  // ページを移って、開いているページがこのカテゴリに入ったら開く
  const [wasActive, setWasActive] = useState(active);
  if (active !== wasActive) {
    setWasActive(active);
    if (active) setOpen(true);
  }
  const current = folder.children.findIndex((child) => contains(child, url));
  const x = lineX(depth);
  const { ref, stops } = useStops(open);
  // 開いているページが変わったら、点を 1 つずつ点灯、消灯させながら、線を伸び縮みさせる。閉じている間は
  // position を線の始まりまで戻し、次に開くときに線を伸ばし直す
  const position = useSteppedValue(open ? current : -1);
  // 閉じる動きの間は position を使わない。線と点は開いたときのままにして、線は下の maxHeight でパネルの
  // 下端に合わせて縮める
  const shown = open ? position : current;
  const reached = reachedDot(shown);
  return (
    <Collapsible.Root ref={ref} open={open} onOpenChange={setOpen} className="relative">
      <div>
        <Collapsible.Trigger
          className={cx(ROW, quietTextClass, "font-bold")}
          style={{ paddingInlineStart: padding }}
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
        <ul className="flex flex-col gap-0.5 pt-0.5">
          {folder.children.map((child, i) => {
            // 線が始まりにあるとき（開いているページがないカテゴリ）は、次の項目もない
            const state = reached < 0 ? "ahead" : dotState(i, reached);
            return (
              <li key={child.$id} className="group/item relative">
                <Entry
                  node={child}
                  url={url}
                  onNavigate={onNavigate}
                  padding={childPadding(depth)}
                  depth={depth + 1}
                />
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
                      state === "ahead"
                        ? "group-hover/item:scale-100 group-hover/item:bg-transparent"
                        : "",
                    )}
                  />
                </span>
              </li>
            );
          })}
        </ul>
      </Collapsible.Panel>
      {/* 線は 1 本で描く。区切ると、丸い端の間に隙間が見える。項目の後に置いて、項目の面より手前にする */}
      <span
        aria-hidden
        data-category-line
        className="pointer-events-none absolute w-0.5 rounded-full bg-progress [corner-shape:round]"
        style={{
          left: x - 1,
          top: LINE_TOP,
          height: Math.max(0, lineLength(stops, shown)),
          // パネルの高さを超えない。開閉の動きの途中も、パネルの下端と一緒に動く
          maxHeight: `calc(100% - ${CATEGORY_ROW}px)`,
        }}
      />
    </Collapsible.Root>
  );
}

/** 本文の左の目次。狭い画面では出さず、本文の上の帯（DocsBar）からページ一覧を開く */
export function DocsSidebar({ nodes, url }: { nodes: Node[]; url: string }) {
  const t = useT("docs");
  return (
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
        className="max-h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1)-2*var(--docs-panel-gap))] w-full self-start overflow-y-auto rounded-[calc(var(--radius-md)+0.5rem)] bg-card px-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))] pt-[calc(var(--content-pad-x)-0.5rem-var(--docs-panel-gap))] pb-[calc(var(--content-pad-x)-0.75rem-var(--docs-panel-gap))]"
      >
        <PageList nodes={nodes} url={url} />
      </nav>
    </div>
  );
}
