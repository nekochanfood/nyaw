import { Children, cloneElement, isValidElement, type ReactElement, type ReactNode } from "react";

import { Digit } from "@/docs/Digit";

/**
 * 順序のある手順を、番号と縦の線で区切って見やすく並べるコンテナ。
 * 中に `<Step>` を並べて使う。番号は並び順から振る
 */
export function Steps({ children }: { children?: ReactNode }) {
  const steps = Children.toArray(children).filter(isValidElement) as ReactElement<{ n?: number }>[];
  return (
    <ol className="docs-steps not-prose my-(--docs-separator-space) flex flex-col gap-0">
      {steps.map((step, i) => cloneElement(step, { n: i + 1 }))}
    </ol>
  );
}

/** `<Steps>` の中の 1 手順。見出しは本文より一回り大きくして、見出しと本文を見分けられるようにする */
export function Step({
  title,
  n = 1,
  children,
}: {
  title?: ReactNode;
  /** 何番目の手順か（`<Steps>` が渡す） */
  n?: number;
  children?: ReactNode;
}) {
  return (
    <li className="docs-step relative ps-[calc(var(--docs-badge)+var(--docs-badge-gap))] pb-8 last:pb-0">
      <span className="docs-step-number" aria-hidden>
        <Digit n={n} size="0.9375rem" />
      </span>
      {title && (
        <div className="mb-0.5 text-base leading-6 font-bold text-neutral-text sm:text-[1.0625rem]">
          {title}
        </div>
      )}
      <div className="docs-step-body text-[0.875rem] leading-6">{children}</div>
    </li>
  );
}
