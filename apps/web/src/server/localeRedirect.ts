import { isLocale, type Locale, negotiateLocale, switchLocale } from "@/i18n/config";

/** 名前を変えたページの、言語を除いた古いパスと新しいパス */
const MOVED: Record<string, string> = { "/features": "/about" };

/** 言語コードではなく国コードで書いたパス。対応する言語のパスへ転送する */
const ALIASES: Record<string, Locale> = { jp: "ja" };

/**
 * 言語のないページのパス（`/`、`/download`）を、訪問者の言語のパスへ 308 で転送する。
 * 国コードのパス（`/jp/docs`）は、対応する言語のパス（`/ja/docs`）へ転送する。
 * 名前を変えたページの古いパス（`/en/features`）は、新しいパスへ転送する。
 * ファイル（拡張子のあるパス）と Vite・TanStack Start の内部のパスは対象外。
 */
export function localeRedirect(request: Request): Response | undefined {
  const url = new URL(request.url);
  const first = url.pathname.split("/")[1];
  const rest = url.pathname.slice(`/${first}`.length);
  const oldPath = rest.replace(/\/$/, "");
  if (isLocale(first) && Object.hasOwn(MOVED, oldPath)) {
    return redirect(`/${first}${MOVED[oldPath]}${url.search}`);
  }
  if (isLocale(first) || /^[_@]/.test(first ?? "") || url.pathname.includes(".")) return;
  const alias = Object.hasOwn(ALIASES, first ?? "") ? ALIASES[first ?? ""] : undefined;
  if (alias) {
    return redirect(switchLocale(rest || "/", alias) + url.search);
  }
  const locale = negotiateLocale(
    request.headers.get("cookie"),
    request.headers.get("accept-language"),
  );
  // Vary がないと、キャッシュが別の言語の訪問者に同じ転送先を返す
  return redirect(switchLocale(url.pathname, locale) + url.search, {
    vary: "cookie, accept-language",
  });
}

function redirect(location: string, headers: Record<string, string> = {}) {
  return new Response(null, { status: 308, headers: { location, ...headers } });
}
