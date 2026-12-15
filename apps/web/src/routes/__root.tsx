/// <reference types="vite/client" />
import { createRootRoute, HeadContent, Outlet, Scripts, useParams } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import iconDark from "@assets/logos/Logo_Mini_Dark.svg?url";
import iconLight from "@assets/logos/Logo_Mini_Light.svg?url";
import { bubbleTurnScript } from "@/bubbles/intro";
import { defaultLocale, isLocale } from "@/i18n/config";
import { adobeFontsScripts } from "@/fonts";
import appCss from "@/styles.css?url";
import { envScript } from "@/docs/docEnv";
import { motionScript } from "@/motion/stage";
import { themeScript } from "@/theme";
import { useRipple } from "@/ui/ripple";
import { CornerNotch } from "@/layout/CornerNotch";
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
    scripts: adobeFontsScripts(import.meta.env.VITE_ADOBE_FONTS_KIT_ID),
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
  useRipple();
  // 操作を受け付けられるようになった印。E2E テストはこれを待ってから操作する
  useEffect(() => {
    document.documentElement.dataset.hydrated = "";
  }, []);
  return (
    // data-theme は描画の前に themeScript が付けるので、サーバーの HTML と食い違う
    <html lang={isLocale(locale) ? locale : defaultLocale} suppressHydrationWarning>
      <head>
        {/* oxlint-disable-next-line react/no-danger -- 保存したテーマなどを描画の前に反映する。中身は固定の文字列 */}
        <script
          dangerouslySetInnerHTML={{
            __html: [themeScript, envScript, motionScript, bubbleTurnScript].join(";"),
          }}
        />
        <HeadContent />
      </head>
      <body>
        {/* Base UI のポップアップを前面に出すため、ページの重なり順を分ける */}
        <LoadingScreen />
        <LoadingProvider>
          <div className="isolate">
            {children}
            {/*
              画面の四辺を帯で覆い、内側の角を丸める。スクロールしても動かない。左上の角はメニューのボタンの形にえぐり、ボタン（ヘッダー）が載るので、
              ページと同じ重なりの中に置き、ヘッダーをこの上に出す（styles.css の --layer-*）
            */}
            <div
              aria-hidden
              data-frame-band
              className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter) z-(--layer-frame) rounded-(--frame-radius) shadow-[0_0_0_100vmax_var(--outer)]"
            >
              <CornerNotch />
              <CornerNotch corner="bottom-right" />
            </div>
          </div>
        </LoadingProvider>
        <Scripts />
      </body>
    </html>
  );
}
