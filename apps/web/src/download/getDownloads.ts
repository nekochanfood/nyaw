import { createServerFn } from "@tanstack/react-start";
import { getRequestHeader } from "@tanstack/react-start/server";

import {
  backoffSeconds,
  detectOs,
  type GitHubRelease,
  pickReleases,
  type Releases,
} from "@/download/releases";

const API_URL = "https://api.github.com/repos/nekochanfood/nyaw/releases?per_page=100";
/** 選んだリリースを Workers のキャッシュに保つ時間（秒）。GitHub の API は、認証なしでは 1 時間に 60 回、認証ありでは 5000 回まで */
const CACHE_SECONDS = 600;

/**
 * 安定版とナイトリーのリリース。キャッシュにあれば GitHub に問い合わせない。取得できなければ null。
 * 失敗もキャッシュし、上限に達したあとや障害の間に、閲覧のたびに問い合わせないようにする
 */
async function fetchReleases(): Promise<Releases | null> {
  // キャッシュの鍵は URL にする。中身は API の応答ではなく、選んだ結果（小さい）を置く
  const key = new Request(`${API_URL}&picked`);
  const cache = await caches.open("github");
  const hit = await cache.match(key);
  if (hit) return hit.json();
  // Workers のシークレット。なければ認証なしで問い合わせる
  const token = process.env.GITHUB_TOKEN;
  const headers = {
    Accept: "application/vnd.github+json",
    "User-Agent": "nyaw-web",
    ...(token && { Authorization: `Bearer ${token}` }),
  };
  let res: Response | null = null;
  let picked: Releases | null = null;
  let invalidResponse = false;
  try {
    const list: GitHubRelease[] = [];
    const visited = new Set<string>();
    let url: string | undefined = API_URL;
    while (url) {
      if (new URL(url).origin !== new URL(API_URL).origin || visited.has(url)) {
        throw new Error("Invalid pagination link");
      }
      visited.add(url);
      res = null;
      res = await fetch(url, { headers });
      if (!res.ok) break;
      const page: GitHubRelease[] = await res.json();
      if (!Array.isArray(page)) throw new Error("Invalid release list");
      for (const release of page) list.push(release);
      url = res.headers.get("link")?.match(/<([^>]+)>;\s*rel="next"/)?.[1];
    }
    if (res?.ok) picked = pickReleases(list);
  } catch {
    invalidResponse = res?.ok === true;
  }
  const seconds = picked ? CACHE_SECONDS : backoffSeconds(res, Date.now());
  // 認証の失敗などは、運用者が気付けるようにログ（Workers の observability）へ残す
  if (!picked) {
    const failure = invalidResponse ? "invalid release response" : (res?.status ?? "network error");
    console.warn(`GitHub releases: ${failure}, retry in ${seconds}s`);
  }
  await cache.put(
    key,
    Response.json(picked, { headers: { "Cache-Control": `max-age=${seconds}` } }),
  );
  return picked;
}

/** ダウンロードのページの中身。OS はリクエストの User-Agent で決める（ページ内で切り替えられる） */
export const getDownloads = createServerFn().handler(async () => ({
  releases: await fetchReleases().catch(() => null),
  os: detectOs(getRequestHeader("user-agent") ?? ""),
}));
