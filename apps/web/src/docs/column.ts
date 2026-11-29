/*
  左右の固定した列（左の目次と右の見出しの一覧）の位置と高さ。固定した要素は、そのままでは本文の領域の
  下端に押されて上へ流れ、下のフッターが現れると付いてこない。高さの分の負の余白を下に付けると、固定の
  範囲の計算では高さが 0 になり、列は動かない。本文の領域からはみ出した部分は、本文のカード（SiteLayout の
  overflow-clip）が切り取る。スクロールに合わせた計算を JavaScript でしないので、列は揺れない
*/
export const columnClass =
  "sticky top-(--fd-docs-row-1) mb-[calc(var(--fd-docs-row-1)-var(--fd-docs-height))] flex h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1))]";
