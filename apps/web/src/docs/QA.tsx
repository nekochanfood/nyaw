import type { ReactNode } from "react";

/** Q&A の印（Q は質問、A は答え）。見た目は styles.css の .docs-qa-badge */
export function QABadge({ kind }: { kind: "Q" | "A" }) {
  return (
    <span className="docs-qa-badge" data-kind={kind} aria-hidden>
      {kind}
    </span>
  );
}

/** Q&A の質問の一覧。中の箇条書き（Markdown のリスト）の点の代わりに、質問の印（Q）を並べる */
export function Questions({ children }: { children: ReactNode }) {
  return <div className="docs-questions">{children}</div>;
}

/** Q&A の 1 問の答え。答えの印（A）を横に置く。答えより詳しい説明は、この外の下に書く */
export function Answer({ children }: { children: ReactNode }) {
  return (
    <div className="docs-answer my-5">
      <QABadge kind="A" />
      <div className="prose-no-margin min-w-0 flex-1">{children}</div>
    </div>
  );
}
