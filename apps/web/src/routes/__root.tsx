/// <reference types="vite/client" />
import {
  createRootRoute,
  HeadContent,
  Outlet,
  Scripts,
  useParams,
  useRouterState,
} from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import iconDark from "@assets/logos/Logo_Mini_Dark.svg?url";
import iconLight from "@assets/logos/Logo_Mini_Light.svg?url";
import { isDocsPath } from "@/docs/path";
import { defaultLocale, isLocale } from "@/i18n/config";
import appCss from "@/styles.css?url";
import { motionScript } from "@/motion/stage";
import { themeScript } from "@/theme";
import { useRipple } from "@/ui/ripple";
import { LoadingProvider, LoadingScreen } from "@/layout/Loading";
import { NotFound } from "@/layout/NotFound";
import { SiteLayout } from "@/layout/SiteLayout";

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" },
    ],
    links: [
      { rel: "stylesheet", href: appCss },
      {
        rel: "icon",
        href: iconLight,
        type: "image/svg+xml",
        media: "(prefers-color-scheme: light)",
      },
      { rel: "icon", href: iconDark, type: "image/svg+xml", media: "(prefers-color-scheme: dark)" },
    ],
  }),
  shellComponent: Shell,
  component: Outlet,
  notFoundComponent: () => (
    <SiteLayout>
      <NotFound />
    </SiteLayout>
  ),
});

function Shell({ children }: { children: ReactNode }) {
  const { locale } = useParams({ strict: false });
  // ドキュメントは目次と本文を横に並べるので、帯の内側を広げる（styles.css の --frame-max）。
  // ページの入れ替え（PageTransition）と同じ場所を見て、次のページを描画するときに切り替える
  const docs = useRouterState({
    select: (s) => isDocsPath((s.resolvedLocation ?? s.location).pathname),
  });
  useRipple();
  // 操作を受け付けられるようになった印。E2E テストはこれを待ってから操作する
  useEffect(() => {
    document.documentElement.dataset.hydrated = "";
  }, []);
  return (
    // data-theme は描画の前に themeScript が付けるので、サーバーの HTML と食い違う
    <html
      lang={isLocale(locale) ? locale : defaultLocale}
      data-layout={docs ? "docs" : undefined}
      suppressHydrationWarning
    >
      <head>
        {/* oxlint-disable-next-line react/no-danger -- 保存したテーマを描画の前に反映する。中身は固定の文字列 */}
        <script dangerouslySetInnerHTML={{ __html: themeScript + motionScript }} />
        <HeadContent />
      </head>
      <body>
        {/* Base UI のポップアップを前面に出すため、ページの重なり順を分ける */}
        <LoadingScreen />
        <LoadingProvider>
          <div className="isolate">
            {children}
            {/*
              画面の四辺を帯で覆い、内側の角を丸める。スクロールしても動かない。上辺の帯にはヘッダーが載るので、
              ページと同じ重なりの中に置き、ヘッダーをこの上に出す（styles.css の --layer-*）
            */}
            <div
              aria-hidden
              className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter) z-(--layer-frame) rounded-(--frame-radius) shadow-[0_0_0_100vmax_var(--frame)]"
            />
          </div>
        </LoadingProvider>
        <Scripts />
      </body>
    </html>
  );
}
