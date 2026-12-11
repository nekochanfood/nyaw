import { CheckCircle } from "@phosphor-icons/react/dist/csr/CheckCircle";
import { Info } from "@phosphor-icons/react/dist/csr/Info";
import { Lightbulb } from "@phosphor-icons/react/dist/csr/Lightbulb";
import { Warning } from "@phosphor-icons/react/dist/csr/Warning";
import { XCircle } from "@phosphor-icons/react/dist/csr/XCircle";
import type { CSSProperties, ReactNode } from "react";

const INFO = { Icon: Info, color: "var(--progress)" };
const WARNING = { Icon: Warning, color: "var(--warning)" };

const TYPES = {
  info: INFO,
  warn: WARNING,
  warning: WARNING,
  error: { Icon: XCircle, color: "var(--danger)" },
  success: { Icon: CheckCircle, color: "var(--success)" },
  idea: { Icon: Lightbulb, color: "var(--idea)" },
};

/**
 * 本文の注意書き。fumadocs-ui の Callout と同じ書き方で、見た目をサイトに合わせる。
 * 種類の色を薄く敷いた面に、同じ色のアイコンを置く
 */
export function Callout({
  type = "info",
  title,
  children,
}: {
  type?: keyof typeof TYPES;
  title?: ReactNode;
  children?: ReactNode;
}) {
  // MDX の属性は型で検査されないので、知らない種類は info にする
  const { Icon, color } = TYPES[type] ?? INFO;
  return (
    <div
      data-callout={type}
      style={{ "--callout": color } as CSSProperties}
      className="flex gap-2.5 rounded-md bg-[color-mix(in_oklab,var(--callout)_10%,var(--frame))] p-3.5 text-[0.8125rem] leading-[1.68] text-neutral-text sm:gap-3 sm:p-4 sm:text-sm sm:leading-6"
    >
      <Icon
        aria-hidden
        weight="fill"
        className="mt-0.5 size-4 shrink-0 text-(--callout) sm:size-5"
      />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        {title && <div className="font-bold text-neutral-text">{title}</div>}
        <div className="prose-no-margin">{children}</div>
      </div>
    </div>
  );
}
