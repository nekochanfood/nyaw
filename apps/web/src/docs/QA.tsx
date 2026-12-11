import type { ReactNode } from "react";

/** Q&A の印（Q は問い、A は答え）。形と色は styles.css の .docs-qa-badge */
export function QABadge({ kind }: { kind: "Q" | "A" }) {
  return <span className="docs-qa-badge" data-kind={kind} role="img" aria-label={kind} />;
}

/** Q&A の質問の一覧。中の箇条書き（Markdown のリスト）の点の代わりに、問いの印（Q）を並べる */
export function Questions({ children }: { children: ReactNode }) {
  return <div className="docs-questions">{children}</div>;
}

/** Q&A の 1 問の答え。答えの印（A）を横に置く。答えより詳しい説明は、この外の下に書く */
export function Answer({ children }: { children: ReactNode }) {
  return (
    <div className="docs-answer mt-5 mb-10">
      <QABadge kind="A" />
      <div className="prose-no-margin min-w-0 flex-1">{children}</div>
    </div>
  );
}

/** 答えの下に並べる、確かめることや解決策の 1 つ。見出しと本文を面で囲み、ほかの項目と見分ける */
export function Check({ title, children }: { title: ReactNode; children?: ReactNode }) {
  return (
    <section className="docs-check my-4 rounded-lg bg-panel px-4 py-3.5 sm:px-5">
      <h3 className="mt-0 mb-1.5 text-base leading-6 font-bold text-neutral-text">{title}</h3>
      <div className="prose-no-margin">{children}</div>
    </section>
  );
}
