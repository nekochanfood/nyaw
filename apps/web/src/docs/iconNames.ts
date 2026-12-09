/**
 * ページの frontmatter と、カテゴリの meta.json の `icon` に書ける名前（Phosphor Icons）。追加するときは、icons.tsx にも対応する
 * アイコンを足す。コレクションの定義が読むので、React の部品はここに置かない
 */
export const DOC_ICON_NAMES = [
  "ArrowsClockwise",
  "BookOpen",
  "Code",
  "DownloadSimple",
  "GitPullRequest",
  "Hammer",
  "Lifebuoy",
  "ListChecks",
  "Package",
  "Play",
  "PuzzlePiece",
  "Scales",
  "Users",
  "VirtualReality",
] as const;

export type DocIconName = (typeof DOC_ICON_NAMES)[number];
