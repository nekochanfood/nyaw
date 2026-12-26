/*
  右の固定した列（見出し一覧）の位置と高さ。固定した要素は、そのままでは本文領域の
  下端に押されて上へ流れ、下のフッターが現れると付いてこない。高さ分の負の余白を下に付けると、固定
  範囲の計算では高さが0になり、列は動かない。本文領域からはみ出した部分は、本文のコンテナ（SiteLayout の
  overflow-clip）がクリッピングする。スクロールに合わせた計算を JavaScript で行わないため、列は揺れない
*/
export const columnClass =
  "sticky top-(--fd-docs-row-1) mb-[calc(var(--fd-docs-row-1)-var(--fd-docs-height))] flex h-[calc(var(--fd-docs-height)-var(--fd-docs-row-1))]";
