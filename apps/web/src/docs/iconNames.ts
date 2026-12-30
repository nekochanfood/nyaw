/**
 * ページの frontmatter と、カテゴリーの meta.json の `icon` に書ける名前（Phosphor Icons）。追加するときは、icons.tsx にも対応する
 * アイコンを足す。コレクションの定義が読むので、React コンポーネントはここに置かない
 */
export const DOC_ICON_NAMES = [
  "AppWindow",
  "ArrowsClockwise",
  "Bell",
  "BookOpen",
  "BracketsCurly",
  "Code",
  "Cube",
  "Cursor",
  "DownloadSimple",
  "GameController",
  "Gear",
  "GitPullRequest",
  "Hammer",
  "Keyboard",
  "Layout",
  "Lifebuoy",
  "ListChecks",
  "Lock",
  "Monitor",
  "MusicNotes",
  "Newspaper",
  "Package",
  "Palette",
  "Play",
  "PuzzlePiece",
  "Question",
  "Scales",
  "ShieldCheck",
  "Sparkle",
  "SquaresFour",
  "Timer",
  "Users",
  "VirtualReality",
  "Watch",
] as const;

export type DocIconName = (typeof DOC_ICON_NAMES)[number];
