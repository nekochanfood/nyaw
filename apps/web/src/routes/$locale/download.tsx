import { Menu } from "@base-ui/react/menu";
import { ToggleGroup } from "@base-ui/react/toggle-group";
import { Toggle } from "@base-ui/react/toggle";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { MoonStars } from "@phosphor-icons/react/dist/csr/MoonStars";
import { Sun } from "@phosphor-icons/react/dist/csr/Sun";
import { createFileRoute, Link } from "@tanstack/react-router";
import { animate, spring } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { Sky } from "@/download/Sky";
import { City, useCityIntro } from "@/download/City";
import { ButtonBubbles } from "@/download/ButtonBubbles";
import "@/download/city.css";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { RELEASES_URL } from "@/links";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuPopup } from "@/ui/Popup";
import { cx, menuItemClass, sectionHeadingClass } from "@/ui/variants";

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
  loader: async () => ({ ...(await getDownloads()), skySeed: Math.floor(Math.random() * 1e9) + 1 }),
  component: Download,
});

const channels = [
  { value: "stable", Icon: Sun },
  { value: "nightly", Icon: MoonStars },
] as const;
type Channel = (typeof channels)[number]["value"];

const linkClass =
  "download-link inline-flex min-h-11 items-center justify-center gap-2 rounded-full px-4 text-sm font-bold";

/** 一つだけを選ぶ切り替え。選んでいるものを押しても外さない。選択を示す丸い地は、選んだ項目へ滑って移る。波紋は出さない */
function ChannelSwitch({
  value,
  onChange,
}: {
  value: Channel;
  onChange: (value: Channel) => void;
}) {
  const t = useT("download");
  const offset = value === "stable" ? 0 : 100;
  const previousOffset = useRef(offset);
  const indicator = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = indicator.current;
    if (!el || previousOffset.current === offset) return;
    previousOffset.current = offset;
    if (reducedMotion()) {
      el.style.transform = `translateX(${offset}%)`;
      return;
    }
    const animation = animate(el, {
      translateX: `${offset}%`,
      ease: spring({ stiffness: 1200, damping: 55 }),
    });
    return () => {
      animation.cancel();
    };
  }, [offset]);

  return (
    <ToggleGroup
      data-no-ripple
      aria-label={t("channel")}
      value={[value]}
      onValueChange={([v]) => v && onChange(v as Channel)}
      className="channel-switch relative inline-grid shrink-0 auto-cols-fr grid-flow-col rounded-full bg-control-on-background p-1"
    >
      {/* 項目の幅はすべて同じなので、自分の幅の整数倍だけずらせば選んだ項目に重なる */}
      <span
        ref={indicator}
        aria-hidden
        className="absolute inset-y-1 left-1 w-[calc(50%-0.25rem)] rounded-full bg-card"
      />
      {channels.map(({ value, Icon }) => (
        <Toggle
          key={value}
          value={value}
          className="relative inline-flex h-9 cursor-pointer items-center justify-center gap-1 rounded-full px-2 text-xs font-bold whitespace-nowrap hover:bg-neutral-text/5 @xs:text-sm @sm:gap-1.5 @sm:px-3 @max-xs:[&>svg]:hidden"
        >
          <Icon aria-hidden weight="fill" className="size-4" />
          {t(value)}
        </Toggle>
      ))}
    </ToggleGroup>
  );
}

function External({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noopener" className={linkClass}>
      {children}
      <ArrowSquareOut aria-hidden weight="bold" />
    </a>
  );
}

const primaryClass =
  "download-action relative isolate flex w-full cursor-pointer items-center justify-between gap-3 overflow-hidden rounded-xl px-[7%] py-[6%] text-left focus-visible:outline-offset-4";

function OsLogo({ os }: { os: Os }) {
  const { viewBox, d } = OS_LOGOS.find((logo) => logo.id === os)!;
  return (
    <svg aria-hidden viewBox={viewBox} fill="currentColor" className="size-5 shrink-0">
      <path d={d} />
    </svg>
  );
}

function PackageLabel({ os, release }: { os: Os; release: Release }) {
  const t = useT("download");
  const name = os === "linux" ? "Linux" : "Windows";
  return (
    <>
      <ButtonBubbles />
      <span data-package className="flex min-w-0 flex-col items-start">
        <OsLogo os={os} />
        <span className="text-[clamp(2rem,10cqw,4rem)] leading-none font-bold tracking-tight">
          nyaw
        </span>
        <span className="mt-1 text-[clamp(1.125rem,5cqw,1.875rem)] leading-tight font-bold">
          {t("platform", { os: name })}
        </span>
        <span className="mt-3 font-mono text-[clamp(.875rem,3.6cqw,1.25rem)] leading-tight wrap-anywhere">
          {release.tag}
        </span>
      </span>
      <DownloadSimple
        aria-hidden
        weight="bold"
        className="size-[clamp(2.5rem,12cqw,4.5rem)] shrink-0"
      />
    </>
  );
}

function LinuxDownload({
  packages,
  release,
  primary,
  nightly,
}: {
  packages: ReturnType<typeof linuxPackages>;
  release: Release;
  primary: boolean;
  nightly: boolean;
}) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <Menu.Trigger
        data-no-ripple
        className={primary ? primaryClass : linkClass}
        aria-label={primary ? t("download_for", { os: "Linux" }) + " " + release.tag : undefined}
      >
        {primary ? (
          <PackageLabel os="linux" release={release} />
        ) : (
          <>
            <OsLogo os="linux" />
            Linux
            <CaretDown aria-hidden weight="bold" />
          </>
        )}
      </Menu.Trigger>
      <MenuPopup
        open={open}
        brandScheme={nightly ? "dark" : "light"}
        className="linux-menu max-h-(--available-height) min-w-56 scroll-py-2 overflow-y-auto overscroll-contain"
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

function ReleaseDetails({ release, os, nightly }: { release: Release; os: Os; nightly: boolean }) {
  const t = useT("download");
  const installer = windowsInstaller(release);
  const packages = linuxPackages(release);
  const linuxFirst = packages.length > 0 && (os === "linux" || !installer);
  const windows = installer && (
    <a
      href={installer.url}
      data-no-ripple
      aria-label={t("download_for", { os: "Windows" }) + (linuxFirst ? "" : " " + release.tag)}
      className={linuxFirst ? linkClass : primaryClass}
    >
      {linuxFirst ? (
        <>
          <OsLogo os="windows" />
          Windows
          <DownloadSimple aria-hidden weight="bold" />
        </>
      ) : (
        <PackageLabel os="windows" release={release} />
      )}
    </a>
  );
  const linux = packages.length > 0 && (
    <LinuxDownload packages={packages} release={release} primary={linuxFirst} nightly={nightly} />
  );
  return (
    <>
      {!windows && !linux ? (
        <div className="flex flex-col items-end gap-2">
          <span className="font-mono">{release.tag}</span>
          <p>{t("no_packages")}</p>
        </div>
      ) : linuxFirst ? (
        linux
      ) : (
        windows
      )}
      <div className="flex w-full flex-wrap items-center justify-between gap-2">
        <External href={release.url}>{t("changelog")}</External>
        {(linuxFirst ? windows : linux) ||
          ((windows || linux) && (
            <p className="text-sm">
              {t("no_packages_for", { os: linuxFirst ? "Windows" : "Linux" })}
            </p>
          ))}
      </div>
    </>
  );
}

function Download() {
  const { os, releases, skySeed } = Route.useLoaderData();
  const t = useT("download");
  const locale = useLocale();
  const [channel, setChannel] = useState<Channel>("stable");
  const release = releases?.[channel];
  const nightly = channel === "nightly";
  const ref = useCityIntro();
  return (
    <div className="download" ref={ref} data-nightly={nightly ? "" : undefined}>
      <Sky nightly={nightly} seed={skySeed} />
      <div className="download-main">
        <div data-arrive>
          <h1 className={sectionHeadingClass}>{t("title")}</h1>
          <div className="mt-6 flex flex-wrap gap-3">
            <Link
              to="/$locale/docs/$"
              params={{ locale, _splat: "installation" }}
              className={linkClass}
            >
              <BookOpen aria-hidden className="size-5" />
              {t("install_guide")}
            </Link>
            {release && <External href={RELEASES_URL}>{t("all_releases")}</External>}
          </div>
        </div>
        <div data-arrive className="@container flex min-w-0 flex-col items-end gap-3">
          {(releases?.stable || releases?.nightly) && (
            <div className="flex items-center gap-3">
              <output className="text-xs text-balance @md:text-sm">
                {nightly && t("nightly_note")}
              </output>
              <ChannelSwitch value={channel} onChange={setChannel} />
            </div>
          )}
          {release ? (
            <ReleaseDetails os={os} release={release} nightly={nightly} />
          ) : (
            <>
              <a href={RELEASES_URL} data-no-ripple className={cx(primaryClass, "font-bold")}>
                <ButtonBubbles />
                <GithubLogo aria-hidden weight="fill" className="size-7" />
                {t("github_download")}
                <ArrowSquareOut aria-hidden className="ml-auto size-5" />
              </a>
              <p className="text-sm">{releases ? t("no_packages") : t("unavailable")}</p>
            </>
          )}
        </div>
      </div>
      <City />
    </div>
  );
}
