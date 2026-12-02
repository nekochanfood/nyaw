import { createServerFn } from "@tanstack/react-start";
import { getRequestHeader } from "@tanstack/react-start/server";

import { detectOs, pickReleases, type Releases } from "@/download/releases";

const API_URL = "https://api.github.com/repos/nekochanfood/nyaw/releases?per_page=100";
/** 選んだリリースを Workers のキャッシュに保つ時間（秒）。GitHub の API は、認証なしでは 1 時間に 60 回まで */
const CACHE_SECONDS = 600;

/** 安定版とナイトリーのリリース。キャッシュにあれば GitHub に問い合わせない。取得できなければ null */
async function fetchReleases(): Promise<Releases | null> {
  // キャッシュの鍵は URL にする。中身は API の応答ではなく、選んだ結果（小さい）を置く
  const key = new Request(`${API_URL}&picked`);
  const cache = await caches.open("github");
  const hit = await cache.match(key);
  if (hit) return hit.json();
  const res = await fetch(API_URL, {
    headers: { Accept: "application/vnd.github+json", "User-Agent": "nyaw-web" },
  });
  // ponytail: 失敗（主に回数の上限）はキャッシュしない。上限に当たり続けるなら、トークンで認証する
  if (!res.ok) return null;
  const picked = pickReleases(await res.json());
  await cache.put(
    key,
    Response.json(picked, { headers: { "Cache-Control": `max-age=${CACHE_SECONDS}` } }),
  );
  return picked;
}

/** ダウンロードのページの中身。OS はリクエストの User-Agent で決める（ページ内で切り替えられる） */
export const getDownloads = createServerFn().handler(async () => ({
  releases: await fetchReleases().catch(() => null),
  os: detectOs(getRequestHeader("user-agent") ?? ""),
}));
