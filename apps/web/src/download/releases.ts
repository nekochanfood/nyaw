/** GitHub の API のリリースのうち、使う項目 */
export type GitHubRelease = {
  tag_name: string;
  html_url: string;
  published_at: string | null;
  draft: boolean;
  prerelease: boolean;
  body: string | null;
  assets: { name: string; browser_download_url: string; size: number }[];
};

export type Asset = { name: string; url: string; size: number };

export type Release = {
  tag: string;
  /** GitHub のリリースのページ。変更履歴はここに載る */
  url: string;
  date: string;
  assets: Asset[];
};

export type Os = "windows" | "linux";

/** リリースノートの末尾のビルド番号（release.yml が付ける）。新旧はバージョンの文字列ではなく、これで比べる */
const buildOf = (r: GitHubRelease) => Number(r.body?.match(/<!-- nyaw-build: (\d+) -->/)?.[1] ?? 0);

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
        date: r.published_at!,
        assets: r.assets.map((a) => ({ name: a.name, url: a.browser_download_url, size: a.size })),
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

/** 閲覧者の OS。Linux 以外（macOS やスマートフォンを含む）は Windows を出す */
export const detectOs = (userAgent: string): Os =>
  /Linux/.test(userAgent) && !/Android/.test(userAgent) ? "linux" : "windows";

/** Windows のインストーラー。名前の末尾で見分ける（release.yml の publish が付ける名前） */
export const windowsInstaller = (release: Release) =>
  release.assets.find((a) => a.name.endsWith("-setup.exe"));

/** Linux の配布物の形式と、その文言のキー（locales の download）。並びはメニューの順 */
const LINUX_PACKAGES = [
  { suffix: ".AppImage", key: "linux_appimage" },
  { suffix: ".deb", key: "linux_deb" },
  { suffix: ".rpm", key: "linux_rpm" },
  { suffix: ".pkg.tar.zst", key: "linux_pacman" },
  { suffix: ".tar.gz", key: "linux_tar" },
] as const;

/** Linux の配布物のうち、`release` にあるもの */
export const linuxPackages = (release: Release) =>
  LINUX_PACKAGES.flatMap(({ suffix, key }) => {
    const asset = release.assets.find((a) => a.name.endsWith(suffix));
    return asset ? [{ key, asset }] : [];
  });
