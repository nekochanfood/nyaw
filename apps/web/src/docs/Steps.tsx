import type { ReactNode } from "react";

/**
 * 順序のある手順を、番号と縦の線で区切って見やすく並べるコンテナ。
 * 中に `<Step>` を並べて使う
 */
export function Steps({ children }: { children?: ReactNode }) {
  return <ol className="docs-steps not-prose my-4 flex flex-col gap-0">{children}</ol>;
}

/** `<Steps>` の中の 1 手順 */
export function Step({ title, children }: { title?: ReactNode; children?: ReactNode }) {
  return (
    <li className="docs-step relative pb-4 pl-8 last:pb-0">
      {title && <div className="mb-1 text-sm leading-6 font-bold text-neutral-text">{title}</div>}
      <div className="docs-step-body text-[0.875rem] leading-6 sm:text-[0.9375rem] sm:leading-6">
        {children}
      </div>
    </li>
  );
}
