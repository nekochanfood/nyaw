import { useT } from "@/i18n/index";

type SpecItem = { label: string; value: string };

/**
 * 設定項目などの判断に必要な値（範囲、刻み）をコンパクトに一覧表示する。
 * 文章の中に数値を埋め込まず、ひと目で走査できる形にまとめる
 */
export function Spec({
  range,
  step,
  items,
}: {
  range?: string;
  step?: string;
  items?: readonly SpecItem[];
}) {
  const t = useT("docs");
  const rows: SpecItem[] = [
    ...(range ? [{ label: t("spec_range"), value: range }] : []),
    ...(step ? [{ label: t("spec_step"), value: step }] : []),
    ...(items ?? []),
  ];
  if (rows.length === 0) return null;

  return (
    <dl className="docs-spec not-prose my-2.5 flex flex-wrap gap-x-4 gap-y-1.5 rounded-md bg-panel px-3 py-2 text-xs leading-5">
      {rows.map(({ label, value }) => (
        <div key={label} className="inline-flex items-baseline gap-1.5">
          <dt className="text-neutral-text-low">{label}</dt>
          <dd className="font-semibold text-neutral-text tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
