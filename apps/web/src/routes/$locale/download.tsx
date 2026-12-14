import { Menu } from "@base-ui/react/menu";
import { ToggleGroup } from "@base-ui/react/toggle-group";
import { Toggle } from "@base-ui/react/toggle";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { MoonStars } from "@phosphor-icons/react/dist/csr/MoonStars";
import { Sun } from "@phosphor-icons/react/dist/csr/Sun";
import { createFileRoute, Link } from "@tanstack/react-router";
import { animate, spring, stagger } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { Sky } from "@/download/Sky";
import { City, useCityIntro } from "@/download/City";
import { ButtonBubbles } from "@/download/ButtonBubbles";
import "@/download/city.css";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { pageVisible } from "@/layout/IntroLogo";
import { RELEASES_URL } from "@/links";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuCaret, MenuPopup } from "@/ui/Popup";
import type { Presence } from "@/ui/usePopupPresence";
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
  "download-action relative isolate flex w-full cursor-pointer items-center justify-between gap-[3cqw] overflow-hidden rounded-xl px-[5%] py-[7%] text-left focus-visible:outline-offset-4";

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
      <span data-package className="flex min-w-0 items-center gap-[3cqw] [&>svg]:size-[8.5cqw]">
        <OsLogo os={os} />
        <span className="flex min-w-0 flex-col gap-1 leading-tight">
          <span className="text-[5.3cqw] font-bold tracking-tight whitespace-nowrap">
            {t("download_for", { os: name })}
          </span>
          <span className="text-[max(.75rem,4cqw)] font-medium wrap-anywhere">{release.tag}</span>
        </span>
      </span>
    </>
  );
}

const linuxMenuPresence: Presence = {
  axis: "y",
  offset: -22,
  enter: "normal",
  exit: "quick",
  enterEase: "outCirc",
  exitEase: "inCirc",
};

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
          <>
            <PackageLabel os="linux" release={release} />
            <MenuCaret open={open} className="text-[9cqw]" />
          </>
        ) : (
          <>
            <OsLogo os="linux" />
            Linux
            <MenuCaret open={open} />
          </>
        )}
      </Menu.Trigger>
      <MenuPopup
        open={open}
        presence={linuxMenuPresence}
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
        <>
          <PackageLabel os="windows" release={release} />
          <DownloadSimple aria-hidden weight="bold" className="size-[10cqw] shrink-0" />
        </>
      )}
    </a>
  );
  const linux = packages.length > 0 && (
    <LinuxDownload packages={packages} release={release} primary={linuxFirst} nightly={nightly} />
  );
  return (
    <>
      {!windows && !linux ? (
        <div className="flex flex-col gap-2">
          <span className="font-medium">{release.tag}</span>
          <p>{t("no_packages")}</p>
        </div>
      ) : linuxFirst ? (
        linux
      ) : (
        windows
      )}
      <div className="download-links flex w-full flex-wrap items-center justify-center gap-2">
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

function DownloadTitle({ nightly }: { nightly: boolean }) {
  const t = useT("download");
  const title = t(nightly ? "nightly_title" : "title");
  const ref = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    if (motion.matches) return;
    const slide = animate(el.querySelectorAll("[data-letter]"), {
      autoplay: false,
      y: ["100%", "0%"],
      opacity: [0, 1],
      duration: 1000,
      delay: stagger(24),
      ease: "outCirc",
    });
    let reverted = false;
    const revert = () => {
      if (reverted) return;
      reverted = true;
      slide.revert();
    };
    const onMotionChange = (event: MediaQueryListEvent) => {
      if (event.matches) revert();
    };
    motion.addEventListener("change", onMotionChange);
    void pageVisible(el).then(() => {
      if (motion.matches) revert();
      else if (el.isConnected && !reverted) slide.play();
    });
    return () => {
      motion.removeEventListener("change", onMotionChange);
      revert();
    };
  }, [title]);

  return (
    <h1
      ref={ref}
      aria-label={title}
      data-night-title={t("nightly_title")}
      className={cx(sectionHeadingClass, "download-title grid items-end text-balance")}
    >
      <span aria-hidden className="col-start-1 row-start-1">
        {title.split(/( )/).map((word, i) =>
          word === " " ? (
            word
          ) : (
            <span key={i} className="inline-block overflow-clip align-bottom whitespace-nowrap">
              {Array.from(word, (letter, j) => (
                <span className="inline-block" data-letter key={j}>
                  {letter}
                </span>
              ))}
            </span>
          ),
        )}
      </span>
    </h1>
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
          <DownloadTitle nightly={nightly} />
          <div className="download-guides mt-4 flex flex-wrap justify-center gap-2">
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
        <div
          data-arrive
          className="download-options @container flex w-full min-w-0 max-w-96 flex-col items-center gap-3"
        >
          {(releases?.stable || releases?.nightly) && (
            <ChannelSwitch value={channel} onChange={setChannel} />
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
