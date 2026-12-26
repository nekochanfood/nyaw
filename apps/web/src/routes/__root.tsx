/// <reference types="vite/client" />
import { createRootRoute, HeadContent, Outlet, Scripts, useParams } from "@tanstack/react-router";
import { type ReactNode, useEffect } from "react";

import iconLight from "@assets/logos/Logo_Mini_Light.svg?url";
import { bubbleTurnScript } from "@/bubbles/intro";
import { defaultLocale, isLocale } from "@/i18n/config";
import { adobeFontsScripts } from "@/fonts";
import appCss from "@/styles.css?url";
import { envScript } from "@/docs/docEnv";
import { motionScript } from "@/motion/stage";
import { useRipple } from "@/ui/ripple";
import { LoadingProvider, LoadingScreen } from "@/layout/Loading";
import { NotFound } from "@/layout/NotFound";
import { SiteLayout } from "@/layout/SiteLayout";

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" },
      { name: "theme-color", content: "#000000" },
    ],
    links: [
      { rel: "stylesheet", href: appCss },
      { rel: "icon", href: iconLight, type: "image/svg+xml" },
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
  // 操作を受け付けられるようになったマーカー。E2E テストはこれが付くまで待機してから操作する
  useEffect(() => {
    document.documentElement.dataset.hydrated = "";
  }, []);
  return (
    // クラスや data 属性は描画の前にスクリプトが付けるので、サーバーの HTML と食い違う
    <html lang={isLocale(locale) ? locale : defaultLocale} suppressHydrationWarning>
      <head>
        {/* oxlint-disable-next-line react/no-danger -- 環境などを描画前に反映する。内容は固定の文字列 */}
        <script
          dangerouslySetInnerHTML={{
            __html: [envScript, motionScript, bubbleTurnScript].join(";"),
          }}
        />
        <HeadContent />
      </head>
      <body>
        {/* Base UI のポップアップを前面に出すため、ページの重なり順を分ける */}
        <LoadingScreen />
        <LoadingProvider>
          {/* 横のはみ出しは画面幅でクリッピングする（角ボタンの登場前の位置が右へはみ出すと、狭い画面で横スクロールが発生し、固定外枠の右端が画面外へ出る）。クリッピングのみでスクロールコンテナは作らない */}
          <div className="isolate overflow-x-clip">
            {children}
            {/*
              画面の四辺を帯で覆い、内側の角を丸める。スクロールしても動かない。角のボタン（CornerSlot）は、ページと同じ重なりの中で、これより前に出す。
              この上に出す（styles.css の --layer-*）
            */}
            <div
              aria-hidden
              data-frame-band="top"
              className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) z-(--layer-frame) h-lvh rounded-t-(--frame-radius) [corner-shape:round] shadow-[0_0_0_100vmax_var(--outer)]"
            />
            {/* モバイルでアドレスバーが動く間も、画面の高さの再計算を待たずに下端に追従させる */}
            <div
              aria-hidden
              data-frame-band="bottom"
              className="frame-x pointer-events-none fixed inset-x-0 bottom-(--frame-gutter) z-(--layer-frame) h-(--frame-radius) rounded-b-(--frame-radius) [corner-shape:round] shadow-[0_0_0_100vmax_var(--outer)]"
            />
          </div>
        </LoadingProvider>
        <Scripts />
      </body>
    </html>
  );
}
