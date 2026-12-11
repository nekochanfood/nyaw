type SpecItem = { label: string; value: string };

/**
 * 上限などの判断に必要な値をコンパクトに一覧表示する。
 * 文章の中に数値を埋め込まず、ひと目で走査できる形にまとめる
 */
export function Spec({ items }: { items: readonly SpecItem[] }) {
  if (items.length === 0) return null;

  return (
    <dl className="docs-spec not-prose my-2.5 flex flex-wrap gap-x-4 gap-y-1.5 rounded-md bg-panel px-3 py-2 text-xs leading-5">
      {items.map(({ label, value }) => (
        <div key={label} className="inline-flex items-baseline gap-1.5">
          <dt className="text-neutral-text-low">{label}</dt>
          <dd className="font-semibold text-neutral-text tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
