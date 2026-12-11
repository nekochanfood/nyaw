import { OS_LOGOS } from "@/ui/osLogos";

export function Platforms({ label }: { label: string }) {
  return (
    <ul aria-label={label} className="flex items-center gap-x-5 text-neutral-text-low">
      {OS_LOGOS.map(({ name, viewBox, d }) => (
        <li key={name}>
          <svg
            role="img"
            aria-label={name}
            viewBox={viewBox}
            fill="currentColor"
            className="block h-6 w-auto md:h-8"
          >
            <title>{name}</title>
            <path d={d} />
          </svg>
        </li>
      ))}
    </ul>
  );
}
