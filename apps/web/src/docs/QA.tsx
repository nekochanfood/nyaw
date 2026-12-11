import { Lightbulb } from "@phosphor-icons/react/dist/csr/Lightbulb";
import type { ReactNode } from "react";

/** Q&A の印（Q は問い、A は答え）。形と色は styles.css の .docs-qa-badge */
export function QABadge({ kind }: { kind: "Q" | "A" }) {
  return <span className="docs-qa-badge" data-kind={kind} aria-hidden />;
}

/** Q&A の質問の一覧。中の箇条書き（Markdown のリスト）の点の代わりに、問いの印（Q）を並べる */
export function Questions({ children }: { children: ReactNode }) {
  return <div className="docs-questions">{children}</div>;
}

/** Q&A の 1 問の答え。答えの印（A）を横に置く。答えより詳しい説明は、この外の下に書く */
export function Answer({ children }: { children: ReactNode }) {
  return (
    <div className="docs-answer">
      <QABadge kind="A" />
      <div className="prose-no-margin min-w-0 flex-1">{children}</div>
    </div>
  );
}

/** 答えの下に並べる、確かめることや解決策の 1 つ。見出しの左に電球の印を置き、隣の項目と見分ける */
export function Check({ title, children }: { title: ReactNode; children?: ReactNode }) {
  return (
    <section className="docs-check">
      <h3 className="flex items-start gap-2 text-neutral-text">
        <Lightbulb weight="duotone" aria-hidden className="docs-check-icon" />
        <span>{title}</span>
      </h3>
      <div className="prose-no-margin">{children}</div>
    </section>
  );
}
