/** GitHub の API のリリースのうち、使う項目 */
export type GitHubRelease = {
  tag_name: string;
  html_url: string;
  published_at: string | null;
  draft: boolean;
  prerelease: boolean;
  body: string | null;
  assets: { name: string; browser_download_url: string }[];
};

export type Asset = { name: string; url: string };

export type Release = {
  tag: string;
  /** GitHub のリリースのページ。変更履歴はここに載る */
  url: string;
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
        url: r.html_url,
        assets: r.assets.map((a) => ({ name: a.name, url: a.browser_download_url })),
      }
    : null;

/**
 * 安定版（プレリリースを除く）とナイトリー（プレリリースを含む）の、それぞれ最新のリリース。
 * アプリの更新確認（crates/updater の `newest`）と同じ規則で選ぶ
 */
export function pickReleases(list: GitHubRelease[]) {
  const published = list.filter((r) => !r.draft && r.published_at);
  return {
    stable: toRelease(newest(published.filter((r) => !r.prerelease))),
    nightly: toRelease(newest(published)),
  };
}

export type Releases = ReturnType<typeof pickReleases>;

/**
 * GitHub への問い合わせに失敗したあと、次に問い合わせるまで待つ秒数。応答が指定する時刻（`Retry-After`、
 * 回数を使い切った場合は `x-ratelimit-reset`）に従い、指定がなければ 1 分とする。認証の失敗は、トークンを
 * 直すまで解消しないので 10 分とする。1 分以上、1 時間以下に収める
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

/** Windows のインストーラー。名前の末尾で見分ける（release.yml の publish が付ける名前） */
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
