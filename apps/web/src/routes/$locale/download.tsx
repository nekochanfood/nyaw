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
import { animate } from "animejs";
import { type ReactNode, type RefObject, useLayoutEffect, useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { City, Sky, useCityIntro } from "@/download/City";
import { ButtonBubbles } from "@/download/ButtonBubbles";
import "@/download/city.css";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { RELEASES_URL } from "@/links";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuPopup } from "@/ui/Popup";
import { cx, menuItemClass } from "@/ui/variants";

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

const channels = [
  { value: "stable", Icon: Sun },
  { value: "nightly", Icon: MoonStars },
] as const;
type Channel = (typeof channels)[number]["value"];

const linkClass =
  "inline-flex min-h-10 items-center gap-1.5 rounded-md text-xs font-medium underline-offset-4 hover:underline @xs:text-sm";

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
      duration: duration("slow"),
      ease: "inOutSine",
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
      className="relative inline-grid shrink-0 auto-cols-fr grid-flow-col rounded-full bg-control-on-background p-1"
    >
      {/* 項目の幅はすべて同じなので、自分の幅の整数倍だけずらせば選んだ項目に重なる */}
      <span
        ref={indicator}
        aria-hidden
        className="absolute inset-y-1 left-1 w-[calc(50%-0.25rem)] rounded-full border-2 border-(--download-color) bg-card"
      />
      {channels.map(({ value, Icon }) => (
        <Toggle
          key={value}
          value={value}
          className="relative inline-flex h-9 cursor-pointer items-center justify-center gap-1 rounded-full px-2 text-xs font-bold whitespace-nowrap transition-colors duration-(--duration-normal) hover:bg-neutral-text/5 motion-reduce:transition-none @xs:text-sm @sm:gap-1.5 @sm:px-3 @max-xs:[&>svg]:hidden"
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
  "relative isolate col-span-2 flex w-full items-center justify-between gap-3 overflow-hidden rounded-xl bg-(--download-color) text-card px-[7%] py-[5%] text-left cursor-pointer focus-visible:outline-offset-4";
const secondaryClass = cx(
  linkClass,
  "cursor-pointer rounded-full bg-control-on-background px-4 font-bold",
);

function ReleaseMeta({ release }: { release: Release }) {
  const locale = useLocale();
  // サーバーとブラウザで日付がずれないように、UTC で書く
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" }).format(
    new Date(release.date),
  );
  return (
    <span className="flex flex-wrap items-baseline gap-x-1.5 gap-y-1 text-xs tracking-tight @min-[26rem]:gap-x-3 @min-[26rem]:text-sm">
      <span className="font-mono wrap-anywhere">{release.tag}</span>
      <time
        className="border-l border-current/40 pl-1.5 leading-none @min-[26rem]:pl-3"
        dateTime={release.date}
      >
        {date}
      </time>
    </span>
  );
}

function PackageLabel({ os, release }: { os: Os; release: Release }) {
  const t = useT("download");
  const { name, viewBox, d } = OS_LOGOS.find((logo) => logo.id === os)!;
  return (
    <>
      <ButtonBubbles />
      <span data-package className="flex min-w-0 flex-col items-start">
        <svg
          aria-hidden
          viewBox={viewBox}
          fill="currentColor"
          className="mb-2 size-[clamp(1.5rem,7cqw,3rem)]"
        >
          <path d={d} />
        </svg>
        <span className="text-[clamp(2.15rem,11cqw,4.25rem)] leading-none font-bold tracking-[-.055em]">
          nyaw
        </span>
        <span className="mt-1 text-[clamp(1rem,4.2cqw,1.6rem)] leading-snug font-bold">
          {t("other_os", { os: name })}
        </span>
        <span className="mt-3">
          <ReleaseMeta release={release} />
        </span>
      </span>
      <DownloadSimple
        aria-hidden
        weight="bold"
        className="size-[clamp(2rem,10cqw,4rem)] shrink-0"
      />
    </>
  );
}

function WindowsDownload({
  installer,
  linuxFirst,
  label,
  children,
}: {
  installer: ReturnType<typeof windowsInstaller>;
  linuxFirst: boolean;
  label: string;
  children: ReactNode;
}) {
  const t = useT("download");
  return installer ? (
    <a
      href={installer.url}
      data-no-ripple
      aria-label={linuxFirst ? t("download_for", { os: "Windows" }) : label}
      className={linuxFirst ? secondaryClass : primaryClass}
    >
      {linuxFirst ? (
        <>
          {t("other_os", { os: "Windows" })}
          <DownloadSimple aria-hidden weight="bold" />
        </>
      ) : (
        children
      )}
    </a>
  ) : (
    <p className="text-xs">{t("no_package", { os: "Windows" })}</p>
  );
}

function LinuxMenuItems({
  packages,
  linuxFirst,
  firstPackage,
  showLinuxNightly,
}: {
  packages: ReturnType<typeof linuxPackages>;
  linuxFirst: boolean;
  firstPackage: RefObject<HTMLAnchorElement | null>;
  showLinuxNightly?: () => void;
}) {
  const t = useT("download");
  return packages.length ? (
    <Menu.Group>
      {!linuxFirst && (
        <Menu.GroupLabel className="block px-3 py-1 text-xs font-bold">Linux</Menu.GroupLabel>
      )}
      {packages.map(({ name, asset }, index) => (
        <Menu.LinkItem
          ref={index === 0 ? firstPackage : undefined}
          key={name}
          href={asset.url}
          closeOnClick
          className={menuItemClass}
        >
          {name}
        </Menu.LinkItem>
      ))}
    </Menu.Group>
  ) : (
    <Menu.Item closeOnClick={false} onClick={showLinuxNightly} className={menuItemClass}>
      {t("linux_nightly")}
    </Menu.Item>
  );
}

function ReleaseDetails({
  release,
  os,
  showLinuxNightly,
}: {
  release: Release;
  os: Os;
  showLinuxNightly?: () => void;
}) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  // ナイトリーに切り替わると、押した項目が消える。形式の先頭でキー操作を続けられるようにする。
  const firstPackage = useRef<HTMLAnchorElement>(null);
  useLayoutEffect(() => {
    firstPackage.current?.focus({ preventScroll: true });
  }, [release]);
  const installer = windowsInstaller(release);
  const packages = linuxPackages(release);
  const linuxFirst = packages.length > 0 && (os === "linux" || !installer);
  const primary = linuxFirst ? "linux" : "windows";
  const label = t("download_for", { os: linuxFirst ? "Linux" : "Windows" }) + " " + release.tag;
  const changelog = <External href={release.url}>{t("changelog")}</External>;
  if (!installer && !linuxFirst)
    return (
      <div className="flex flex-col items-end gap-2">
        <ReleaseMeta release={release} />
        <p>{t("no_packages")}</p>
        {changelog}
      </div>
    );
  const content = <PackageLabel os={primary} release={release} />;
  const windows = (
    <WindowsDownload key="windows" installer={installer} linuxFirst={linuxFirst} label={label}>
      {content}
    </WindowsDownload>
  );
  // ナイトリーへ移ると Linux のボタンが主役になる。開いたメニューの戻り先を同じ要素に保つ。
  const linux =
    packages.length || showLinuxNightly ? (
      <Menu.Trigger
        key="linux"
        data-no-ripple
        aria-label={linuxFirst ? label : undefined}
        className={linuxFirst ? primaryClass : secondaryClass}
      >
        {linuxFirst ? (
          content
        ) : (
          <>
            {t("other_platforms")}
            <CaretDown aria-hidden weight="bold" />
          </>
        )}
      </Menu.Trigger>
    ) : (
      <p className="text-xs">{t("no_package", { os: "Linux" })}</p>
    );
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <div className="grid w-full grid-cols-[1fr_auto] items-center justify-items-start gap-x-2 gap-y-3">
        {linuxFirst ? linux : windows}
        {changelog}
        {linuxFirst ? windows : linux}
      </div>
      <MenuPopup
        open={open}
        className="max-h-(--available-height) min-w-44 scroll-py-1 overflow-y-auto overscroll-contain [--popup-shadow:transparent] [--neutral-border-subtle:var(--neutral-border)]"
      >
        <LinuxMenuItems
          packages={packages}
          linuxFirst={linuxFirst}
          firstPackage={firstPackage}
          showLinuxNightly={showLinuxNightly}
        />
      </MenuPopup>
    </Menu.Root>
  );
}

function Download() {
  const { os, releases } = Route.useLoaderData();
  const t = useT("download");
  const locale = useLocale();
  const [channel, setChannel] = useState<Channel>("stable");
  const release = releases?.[channel];
  const nightly = channel === "nightly";
  const hasLinuxNightly =
    !nightly && releases?.nightly && linuxPackages(releases.nightly).length > 0;
  const ref = useCityIntro();
  return (
    <div className="download" ref={ref} data-nightly={nightly ? "" : undefined}>
      <Sky nightly={nightly} />
      <div className="download-main">
        <div data-arrive>
          <h1 className="font-bold tracking-[-.065em]">{t("title")}</h1>
          <p className="mt-3 text-[clamp(1rem,2cqw,2rem)] font-bold tracking-tight">
            {t("heading")}
          </p>
          <div className="mt-2 flex flex-wrap gap-x-5 @3xl:mt-5">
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
            <ReleaseDetails
              release={release}
              os={os}
              showLinuxNightly={hasLinuxNightly ? () => setChannel("nightly") : undefined}
            />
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
