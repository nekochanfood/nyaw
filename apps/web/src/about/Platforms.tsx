/*
  nyaw が動く OS のロゴ（About ページのビジョン）。文字の色の単色で描く（形は配布元のまま、色だけを替える）。描く範囲（viewBox）は
  形にぴったり合わせ、同じ高さで並べる。配布元:
  - Windows: Microsoft の Windows のロゴ（https://upload.wikimedia.org/wikipedia/commons/8/87/Windows_logo_-_2021.svg）
  - Linux: 公式のロゴはないので、Phosphor（MIT）の Tux（LinuxLogo の fill）
*/
const LOGOS = [
  {
    name: "Windows",
    viewBox: "0 0 4875 4875",
    d: "M0 0h2311v2310H0zm2564 0h2311v2310H2564zM0 2564h2311v2311H0zm2564 0h2311v2311H2564",
  },
  {
    name: "Linux",
    viewBox: "24 16 208 200",
    d: "M161.22,209.74a4,4,0,0,1-3.31,6.26H98.1a4,4,0,0,1-3.31-6.26,40,40,0,0,1,66.43,0Zm68.93,3.37a8.29,8.29,0,0,1-6.43,2.89H184.56a4,4,0,0,1-3.76-2.65,56,56,0,0,0-105.59,0A4,4,0,0,1,71.45,216H32.23a8.2,8.2,0,0,1-6.42-2.93A8,8,0,0,1,25.75,203c.06-.07,7.64-9.78,15.12-28.72C47.77,156.8,56,127.64,56,88a72,72,0,0,1,144,0c0,39.64,8.23,68.8,15.13,86.28,7.48,18.94,15.06,28.65,15.13,28.74A8,8,0,0,1,230.15,213.11ZM88,100a12,12,0,1,0,12-12A12,12,0,0,0,88,100Zm79.16,32.42a8,8,0,0,0-10.73-3.58L128,143.06,99.58,128.84a8,8,0,0,0-7.15,14.32l32,16a8,8,0,0,0,7.15,0l32-16A8,8,0,0,0,167.16,132.42ZM168,100a12,12,0,1,0-12,12A12,12,0,0,0,168,100Z",
  },
];

export function Platforms({ label }: { label: string }) {
  return (
    <ul aria-label={label} className="flex items-center gap-x-5 text-neutral-text-low">
      {LOGOS.map(({ name, viewBox, d }) => (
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
