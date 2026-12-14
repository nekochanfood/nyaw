import { Menu } from "@base-ui/react/menu";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { createFileRoute, Link } from "@tanstack/react-router";
import { animate, stagger } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { Sky } from "@/download/Sky";
import { City, useCityIntro } from "@/download/City";
import "@/download/city.css";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { pageVisible } from "@/layout/IntroLogo";
import { RELEASES_URL } from "@/links";
import { pageTitle, seo } from "@/seo";
import { useTheme } from "@/theme";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuCaret, MenuPopup } from "@/ui/Popup";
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

const linkClass =
  "download-link inline-flex min-h-11 items-center justify-center gap-2 rounded-full px-4 text-sm font-bold";

function External({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noopener" className={linkClass}>
      {children}
      <ArrowSquareOut aria-hidden weight="bold" />
    </a>
  );
}

const primaryClass =
  "download-action relative flex min-h-[26cqw] w-full cursor-pointer flex-col items-start justify-between gap-[3cqw] overflow-hidden rounded-xl px-[5%] py-[7%] text-left focus-visible:outline-offset-4";

const platformClass = cx(linkClass, "download-platform");

function attachPress(button: HTMLElement | null) {
  if (!button) return;
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  let press: ReturnType<typeof animate> | undefined;
  const stop = () => press?.revert();
  const onClick = () => {
    if (motion.matches) return;
    press?.cancel();
    press = animate(button, {
      scale: [
        { to: 0.955, duration: 95, ease: "outCirc" },
        { to: 1, duration: 500, ease: "outCirc" },
      ],
    });
  };
  button.addEventListener("click", onClick);
  motion.addEventListener("change", stop);
  return () => {
    button.removeEventListener("click", onClick);
    motion.removeEventListener("change", stop);
    stop();
  };
}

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
    <span className="contents [&>svg]:size-[8.5cqw]">
      <OsLogo os={os} />
      <span className="flex min-w-0 flex-col gap-1 leading-tight">
        <span className="text-[5.3cqw] font-bold tracking-tight whitespace-nowrap">
          {t("download_for", { os: name })}
        </span>
        <span className="text-[max(.75rem,4cqw)] font-medium wrap-anywhere">{release.tag}</span>
      </span>
    </span>
  );
}

function LinuxDownload({
  packages,
  release,
  primary,
}: {
  packages: ReturnType<typeof linuxPackages>;
  release: Release;
  primary: boolean;
}) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  const theme = useTheme();
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <Menu.Trigger
        ref={primary ? attachPress : undefined}
        data-no-ripple
        className={primary ? primaryClass : platformClass}
        aria-label={primary ? t("download_for", { os: "Linux" }) + " " + release.tag : undefined}
      >
        {primary ? (
          <>
            <PackageLabel os="linux" release={release} />
            <MenuCaret open={open} className="absolute top-[7%] right-[5%] text-[9cqw]" />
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
        align="center"
        brandScheme={theme ?? undefined}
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

function ReleaseDetails({ release, os }: { release: Release; os: Os }) {
  const t = useT("download");
  const installer = windowsInstaller(release);
  const packages = linuxPackages(release);
  const linuxFirst = packages.length > 0 && (os === "linux" || !installer);
  const windows = installer && (
    <a
      ref={linuxFirst ? undefined : attachPress}
      href={installer.url}
      data-no-ripple
      aria-label={t("download_for", { os: "Windows" }) + (linuxFirst ? "" : " " + release.tag)}
      className={linuxFirst ? platformClass : primaryClass}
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
    <LinuxDownload packages={packages} release={release} primary={linuxFirst} />
  );
  if (!windows && !linux) {
    return (
      <div className="flex flex-col gap-2">
        <span className="font-medium">{release.tag}</span>
        <p>{t("no_packages")}</p>
      </div>
    );
  }
  return (
    <>
      {linuxFirst ? linux : windows}
      {(linuxFirst ? windows : linux) || (
        <p className="text-sm">{t("no_packages_for", { os: linuxFirst ? "Windows" : "Linux" })}</p>
      )}
    </>
  );
}

function DownloadTitle() {
  const t = useT("download");
  const title = t("title");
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
      duration: 500,
      delay: stagger(50),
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
      className={cx(sectionHeadingClass, "download-title grid items-end text-balance")}
    >
      <span aria-hidden className="font-droog col-start-1 row-start-1 tracking-normal">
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
  const release = releases?.stable;
  const ref = useCityIntro();
  return (
    <div className="download" ref={ref}>
      <Sky seed={skySeed} />
      <div className="download-main">
        <div data-arrive>
          <DownloadTitle />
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
          {release ? (
            <ReleaseDetails os={os} release={release} />
          ) : (
            <>
              <a
                ref={attachPress}
                href={RELEASES_URL}
                data-no-ripple
                className={cx(primaryClass, "flex-row! items-center! font-bold")}
              >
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
