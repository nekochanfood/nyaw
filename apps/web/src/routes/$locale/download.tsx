import { Menu } from "@base-ui/react/menu";
import { ArrowUpRightIcon } from "@phosphor-icons/react/dist/csr/ArrowUpRight";
import { DownloadSimpleIcon } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { RELEASES_URL } from "@/links";
import { pageTitle, seo } from "@/seo";
import { ButtonAnchor } from "@/ui/Button";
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
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <Menu.Trigger className={buttonClass(style)}>
        <OsLabel os="linux" />
        <MenuCaret open={open} />
      </Menu.Trigger>
      <MenuPopup
        open={open}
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

/** 閲覧者の OS の配布物を主ボタンにし、もう一方の OS をその下に置く。一方の配布物しかなければ、それを主ボタンにする */
function Downloads({ release, os }: { release: Release; os: Os }) {
  const t = useT("download");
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
    <div className="mx-auto flex max-w-2xl grow flex-col items-center justify-center px-5 py-24 text-center">
      {/* 横向きのスマートフォンでは、配布ボタンが最初の画面に収まるようにアイコンを隠す */}
      <DownloadSimpleIcon
        aria-hidden
        weight="fill"
        className="size-28 text-accent md:size-36 [@media(height<30rem)]:hidden"
      />
      <h1 className="mt-6 text-3xl font-bold text-balance md:text-5xl">{t("title")}</h1>
      <div className="mt-8 flex max-w-full flex-col items-center gap-3">
        {release ? (
          <Downloads os={os} release={release} />
        ) : (
          <>
            <ButtonAnchor href={RELEASES_URL} {...PRIMARY}>
              {t("github_download")}
              <ArrowUpRightIcon aria-hidden weight="bold" className="size-5 shrink-0" />
            </ButtonAnchor>
            <p className="text-sm">{releases ? t("no_packages") : t("unavailable")}</p>
          </>
        )}
      </div>
      <p className="mt-4 flex flex-wrap items-center justify-center gap-x-4 text-sm text-neutral-text-low">
        <Link
          to="/$locale/docs/$"
          params={{ locale, _splat: "installation" }}
          className={linkClass}
        >
          {t("install_guide")}
        </Link>
        {release && (
          <a href={RELEASES_URL} className={linkClass}>
            {t("all_releases")}
          </a>
        )}
      </p>
    </div>
  );
}
