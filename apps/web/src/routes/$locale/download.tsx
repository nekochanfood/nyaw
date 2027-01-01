import { Menu } from "@base-ui/react/menu";
import { DownloadSimpleIcon } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { ActionPage } from "@/layout/ActionPage";
import { RELEASES_URL } from "@/links";
import { pageTitle, seo } from "@/seo";
import { ButtonAnchor } from "@/ui/Button";
import { ExternalLink } from "@/ui/ExternalLink";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuCaret, MenuPopup } from "@/ui/Popup";
import { buttonClass, type ButtonStyle, cx, menuItemClass, quietTextClass } from "@/ui/variants";

export const Route = createFileRoute("/$locale/download")({
  head: ({ match }) => {
    const { locale, origin } = match.context;
    return seo({
      origin,
      locale,
      path: "/download",
      title: pageTitle(translate(locale, "meta", "download_title")),
      description: translate(locale, "meta", "download_description"),
    });
  },
  loader: () => getDownloads(),
  component: Download,
});

const PRIMARY = { variant: "solid", size: "xl", className: "max-w-full" } as const;
const SECONDARY = { variant: "card", size: "md", className: "max-w-full" } as const;
const linkClass = cx("py-2 underline underline-offset-4", quietTextClass);

function OsLabel({ os }: { os: Os }) {
  const t = useT("download");
  const { name, viewBox, d } = OS_LOGOS.find((logo) => logo.id === os)!;
  return (
    <>
      <svg aria-hidden viewBox={viewBox} fill="currentColor" className="size-5 shrink-0">
        <path d={d} />
      </svg>
      {t("download_for", { os: name })}
    </>
  );
}

function LinuxDownload({
  packages,
  style,
}: {
  packages: ReturnType<typeof linuxPackages>;
  style: ButtonStyle;
}) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  const [side, setSide] = useState<"top" | "bottom">("bottom");
  const trigger = useRef<HTMLButtonElement>(null);
  const toggle = (next: boolean) => {
    // ボタンをカードの下端から積むレイアウト（ActionPage）では、下に空きがないので上に開く
    const list = trigger.current?.parentElement;
    if (next && list) {
      setSide(getComputedStyle(list).flexDirection === "column-reverse" ? "top" : "bottom");
    }
    setOpen(next);
  };
  return (
    <Menu.Root open={open} onOpenChange={toggle} modal={false}>
      <Menu.Trigger ref={trigger} className={buttonClass(style)}>
        <OsLabel os="linux" />
        {/* 上に開くレイアウトでは、矢印も上下を反転する */}
        <MenuCaret open={open} className="@4xl:-scale-y-100" />
      </Menu.Trigger>
      <MenuPopup
        open={open}
        side={side}
        align="center"
        className="max-h-(--available-height) min-w-56 overflow-y-auto overscroll-contain"
      >
        {packages.map(({ name, asset, distro }) => (
          <Menu.LinkItem
            key={name}
            href={asset.url}
            closeOnClick
            className={cx(menuItemClass, "justify-between")}
          >
            {distro ?? (name === "AppImage" ? name : t("archive"))}
            {name !== "AppImage" && <span className="font-mono text-xs">{name}</span>}
          </Menu.LinkItem>
        ))}
      </MenuPopup>
    </Menu.Root>
  );
}

/** 開発サーバーだけで表示する OS の切り替え。Linux での配布ボタンの見た目を Windows でも確認できるようにする（逆も同じ） */
function DevOsSwitch({ os, onChange }: { os: Os; onChange: (os: Os) => void }) {
  return (
    <select
      aria-label="OS (dev)"
      value={os}
      onChange={(event) => onChange(event.target.value as Os)}
      // メニューのボタンの右に置く
      className="absolute top-2 left-[calc(var(--notch-depth)+1rem)] h-10 rounded-full bg-card px-4 text-sm"
    >
      {OS_LOGOS.map(({ id, name }) => (
        <option key={id} value={id}>
          {name}
        </option>
      ))}
    </select>
  );
}

/** 閲覧者の OS の配布物を主ボタンにし、もう一方の OS をその次に置く。一方の配布物しかなければ、それを主ボタンにする */
function Downloads({ release, os: visitorOs }: { release: Release; os: Os }) {
  const t = useT("download");
  const [os, setOs] = useState(visitorOs);
  const installer = windowsInstaller(release);
  const packages = linuxPackages(release);
  const linuxFirst = packages.length > 0 && (os === "linux" || !installer);
  const windows = installer && (
    <ButtonAnchor key="windows" href={installer.url} {...(linuxFirst ? SECONDARY : PRIMARY)}>
      <OsLabel os="windows" />
    </ButtonAnchor>
  );
  const linux = packages.length > 0 && (
    <LinuxDownload key="linux" packages={packages} style={linuxFirst ? PRIMARY : SECONDARY} />
  );
  if (!windows && !linux) return <p>{t("no_packages")}</p>;
  return (
    <>
      {import.meta.env.DEV && <DevOsSwitch os={os} onChange={setOs} />}
      {linuxFirst ? [linux, windows] : [windows, linux]}
      {!(windows && linux) && (
        <p className="text-sm">{t("no_packages_for", { os: windows ? "Linux" : "Windows" })}</p>
      )}
    </>
  );
}

function Download() {
  const { os, releases } = Route.useLoaderData();
  const t = useT("download");
  const locale = useLocale();
  const release = releases?.stable;
  return (
    <ActionPage
      icon={
        // 横向きのスマートフォンでは、配布ボタンが最初の画面に収まるようにアイコンを隠す。
        // アイコンの図形は枠の左端から 12.5% 内側にあるので、左に寄せるときはその分だけずらして見出しとそろえる
        <DownloadSimpleIcon
          aria-hidden
          weight="fill"
          className="size-28 text-accent md:size-36 @4xl:-translate-x-[12.5%] [@media(height<30rem)]:hidden"
        />
      }
      title="Dive into freedom."
      actions={
        release ? (
          <Downloads os={os} release={release} />
        ) : (
          <>
            <ExternalLink href={RELEASES_URL} data-ripple className={buttonClass(PRIMARY)}>
              {t("github_download")}
            </ExternalLink>
            <p className="text-sm">{releases ? t("no_packages") : t("unavailable")}</p>
          </>
        )
      }
      note={
        <p className="flex flex-wrap items-center justify-center gap-x-4">
          <Link
            to="/$locale/docs/$"
            params={{ locale, _splat: "installation" }}
            className={linkClass}
          >
            {t("install_guide")}
          </Link>
          {release && (
            <ExternalLink href={RELEASES_URL} className={linkClass} iconClass="ml-1">
              {t("all_releases")}
            </ExternalLink>
          )}
        </p>
      }
    />
  );
}
