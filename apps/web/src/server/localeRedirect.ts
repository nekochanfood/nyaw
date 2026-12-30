import { isLocale, type Locale, negotiateLocale, switchLocale } from "@/i18n/config";

/** 名前を変えたページの、言語を除いた古いパスと新しいパス */
const MOVED: Record<string, string> = {
  "/support": "/donate",
  "/features": "/about",
  "/docs/plugins": "/docs/plugins/overview",
  "/docs/features/dashboard": "/docs/features/styles",
  "/docs/faq": "/docs/support",
  "/docs/troubleshooting": "/docs/support",
};

/** 言語コードではなく国コードで書いたパス。対応する言語のパスへ転送する */
const ALIASES: Record<string, Locale> = { jp: "ja" };

/**
 * 言語プレフィックスのないページのパス（`/`、`/download`）を、訪問者の言語パスへ308で転送する。
 * 国コードのパス（`/jp/docs`）は、対応する言語のパス（`/ja/docs`）へ転送する。
 * 名前を変えたページの古いパス（`/en/features`、`/features` など）は、新しいパスへ直接転送する。
 * ファイル（拡張子のあるパス）と Vite・TanStack Start の内部のパスは対象外。
 */
export function localeRedirect(request: Request): Response | undefined {
  const url = new URL(request.url);
  const first = url.pathname.split("/")[1];
  const rest = url.pathname.slice(`/${first}`.length);
  if (isLocale(first)) {
    const moved = movedPath(rest);
    return moved === undefined ? undefined : redirect(`/${first}${moved}${url.search}`);
  }
  if (/^[_@]/.test(first ?? "") || url.pathname.includes(".")) return;
  const alias = Object.hasOwn(ALIASES, first ?? "") ? ALIASES[first ?? ""] : undefined;
  const path = alias ? rest : url.pathname;
  const locale =
    alias ?? negotiateLocale(request.headers.get("cookie"), request.headers.get("accept-language"));
  // Vary がないと、キャッシュが別の言語の訪問者に同じ転送先を返す
  return redirect(
    switchLocale(movedPath(path) ?? path, locale) + url.search,
    alias ? {} : { vary: "cookie, accept-language" },
  );
}

function movedPath(path: string): string | undefined {
  let end = path.length;
  while (path[end - 1] === "/") end--;
  const oldPath = path.slice(0, end);
  return Object.hasOwn(MOVED, oldPath) ? MOVED[oldPath] : undefined;
}

function redirect(location: string, headers: Record<string, string> = {}) {
  return new Response(null, { status: 308, headers: { location, ...headers } });
}
