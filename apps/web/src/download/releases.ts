/** GitHub の API のリリースのうち、使う項目 */
export type GitHubRelease = {
  tag_name: string;
  published_at: string | null;
  draft: boolean;
  prerelease: boolean;
  body: string | null;
  assets: { name: string; browser_download_url: string }[];
};

export type Asset = { name: string; url: string };

export type Release = {
  tag: string;
  assets: Asset[];
};

export type Os = "windows" | "linux";

/** リリースノートの末尾のビルド番号（release.yml が付ける）。新旧はバージョンの文字列ではなく、これで比べる */
function buildOf(r: GitHubRelease) {
  const marker = "<!-- nyaw-build:";
  const last = r.body?.lastIndexOf(marker) ?? -1;
  return last < 0
    ? 0
    : Number(r.body?.slice(last).match(/^<!-- nyaw-build:\s*(\d+)\s*-->/)?.[1] ?? 0);
}

/** ビルド番号が最大のもの。同じなら、先のもの（API の並びは新しい順） */
const newest = (rs: GitHubRelease[]) =>
  rs.reduce<GitHubRelease | undefined>(
    (a, r) => (!a || buildOf(r) > buildOf(a) ? r : a),
    undefined,
  );

const toRelease = (r: GitHubRelease | undefined): Release | null =>
  r
    ? {
        tag: r.tag_name,
        assets: r.assets.map((a) => ({ name: a.name, url: a.browser_download_url })),
      }
    : null;

/**
 * プレリリースを除いた最新の安定版。
 * アプリの更新確認（crates/updater の `newest`）と同じ規則で選ぶ
 */
export function pickReleases(list: GitHubRelease[]) {
  const stable = list.filter((r) => !r.draft && r.published_at && !r.prerelease);
  return { stable: toRelease(newest(stable)) };
}

export type Releases = ReturnType<typeof pickReleases>;

/**
 * GitHub への問い合わせに失敗したあと、次回の問い合わせまで待機する秒数。応答が指定する時刻（`Retry-After`、
 * レート上限に達した場合は `x-ratelimit-reset`）に従い、指定がなければ1分とする。認証エラーはトークンを
 * 修正するまで解消しないため10分とする。1分以上、1時間以下に収める。
 */
export function backoffSeconds(res: Pick<Response, "status" | "headers"> | null, now: number) {
  const header = (name: string) => Number(res?.headers.get(name) ?? NaN);
  let seconds = header("retry-after");
  if (Number.isNaN(seconds) && header("x-ratelimit-remaining") === 0) {
    seconds = header("x-ratelimit-reset") - now / 1000;
  }
  if (Number.isNaN(seconds)) seconds = res?.status === 401 ? 600 : 60;
  return Math.min(Math.max(Math.ceil(seconds), 60), 3600);
}

/** 閲覧者の OS。Linux 以外（macOS やスマートフォンを含む）は Windows を出す */
export const detectOs = (userAgent: string): Os =>
  /Linux/.test(userAgent) && !/Android/.test(userAgent) ? "linux" : "windows";

/** Windows のインストーラー。ファイル名の末尾で判別する（`release.yml` の `publish` が付与する名前） */
export const windowsInstaller = (release: Release) =>
  release.assets.find((a) => a.name.endsWith("-setup.exe"));

/** Linux の配布物の形式。並びはメニューの順 */
const LINUX_PACKAGES: { suffix: string; name: string; distro?: string }[] = [
  { suffix: ".AppImage", name: "AppImage" },
  { suffix: ".deb", name: ".deb", distro: "Debian / Ubuntu" },
  { suffix: ".rpm", name: ".rpm", distro: "Fedora" },
  { suffix: ".pkg.tar.zst", name: ".pkg.tar.zst", distro: "Arch Linux" },
  { suffix: ".tar.gz", name: ".tar.gz" },
] as const;

/** Linux の配布物のうち、`release` にあるもの */
export const linuxPackages = (release: Release) =>
  LINUX_PACKAGES.flatMap(({ suffix, name, distro }) => {
    const asset = release.assets.find((a) => a.name.endsWith(suffix));
    return asset ? [{ name, asset, distro }] : [];
  });
