import type { ReactNode } from "react";

/** 操作のボタンの並び。狭いときは中央寄せで上から、広いときは右寄せで下から積む */
export const actionStackClass =
  "flex max-w-full flex-col items-center gap-3 @4xl:flex-col-reverse @4xl:items-end";

/**
 * アイコン、見出し、概要と、操作（ダウンロードや寄付のボタン）を置くページ。
 * - 本文のカードの幅が狭いときは、すべてを中央寄せで縦に並べる。
 * - 広いとき（@4xl 以上）は、アイコン、見出し、概要を左下に、操作と補足を右下に置く。余白はランディングページと同じにする。
 *   操作は下から順に並べ、主ボタンを補足のすぐ上に置く。
 *
 * カードは高さから 3:2 を作るので、横向きのスマートフォンでは画面の幅よりずっと狭い。このため、画面ではなくカードの幅で切り替える
 */
export function ActionPage({
  icon,
  title,
  summary,
  actions,
  note,
}: {
  icon: ReactNode;
  /** 見た目の理由から全言語で英語に固定する（About ページの見出しと同じ） */
  title: string;
  summary?: string;
  /** 主ボタンを先頭にして渡す */
  actions: ReactNode;
  note?: ReactNode;
}) {
  return (
    <div className="@container flex grow flex-col">
      <div className="flex grow flex-col items-center justify-center px-5 py-24 text-center @4xl:flex-row @4xl:items-end @4xl:justify-between @4xl:gap-12 @4xl:px-(--corner-margin-x) @4xl:pb-(--corner-margin-y) @4xl:text-left">
        <div
          data-morph-push
          className="flex max-w-2xl min-w-0 flex-col items-center @4xl:items-start"
        >
          {icon}
          <h1 lang="en" className="mt-6 text-3xl font-bold text-balance md:text-5xl">
            {title}
          </h1>
          {summary && (
            <p className="mt-5 text-lg leading-relaxed md:text-xl">
              {/* 句読点の後ろで折り返す。1行に収まらない句だけは途中でも折り返し、行の長さをそろえる */}
              {summary.split(/(?<=[、。，])/).map((phrase, i) => (
                <span key={i} className="inline-block text-balance">
                  {phrase}
                </span>
              ))}
            </p>
          )}
        </div>
        <div className="mt-8 flex max-w-full flex-col items-center @4xl:shrink-0 @4xl:items-end">
          <div className={actionStackClass}>{actions}</div>
          {note && (
            <div data-morph-push className="mt-4 text-sm text-neutral-text-low">
              {note}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
