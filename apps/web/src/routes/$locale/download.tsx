import { Menu } from "@base-ui/react/menu";
import { ToggleGroup } from "@base-ui/react/toggle-group";
import { Toggle } from "@base-ui/react/toggle";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { LinuxLogo } from "@phosphor-icons/react/dist/csr/LinuxLogo";
import { WindowsLogo } from "@phosphor-icons/react/dist/csr/WindowsLogo";
import { createFileRoute, Link } from "@tanstack/react-router";
import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { linuxPackages, type Os, type Release, windowsInstaller } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { RELEASES_URL } from "@/links";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { pageTitle, seo } from "@/seo";
import { ButtonAnchor } from "@/ui/Button";
import { MenuPopup } from "@/ui/Popup";
import { ScrollFade } from "@/ui/ScrollFade";
import {
  buttonClass,
  containerClass,
  cx,
  menuItemClass,
  sectionBodyClass,
  sectionHeadingClass,
} from "@/ui/variants";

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

type Channel = "stable" | "nightly";

const linkClass = buttonClass({ variant: "text", size: "none", className: "text-base md:text-lg" });

/** 一つだけを選ぶ切り替え。選んでいるものを押しても外さない。選択を示す丸い地は、選んだ項目へ滑って移る。波紋は出さない */
function Switch<T extends string>({
  label,
  value,
  onChange,
  items,
}: {
  label: string;
  value: T;
  onChange: (value: T) => void;
  items: { value: T; label: ReactNode }[];
}) {
  const offset = items.findIndex((item) => item.value === value) * 100;
  const [initialOffset] = useState(offset);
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
      aria-label={label}
      value={[value]}
      onValueChange={([v]) => v && onChange(v as T)}
      className="relative inline-grid auto-cols-fr grid-flow-col rounded-full bg-control-on-background p-1"
    >
      {/* 項目の幅はすべて同じなので、自分の幅の整数倍だけずらせば選んだ項目に重なる */}
      <span
        ref={indicator}
        aria-hidden
        className="absolute inset-y-1 left-1 rounded-full bg-card"
        style={{
          width: `calc((100% - 0.5rem) / ${items.length})`,
          transform: `translateX(${initialOffset}%)`,
        }}
      />
      {items.map((item) => (
        <Toggle
          key={item.value}
          value={item.value}
          className="relative inline-flex h-10 cursor-pointer items-center justify-center gap-2 rounded-full px-5 text-base font-medium text-neutral-text-low transition-colors duration-(--duration-normal) hover:text-neutral-text data-pressed:text-neutral-text"
        >
          {item.label}
        </Toggle>
      ))}
    </ToggleGroup>
  );
}

function External({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} target="_blank" rel="noopener" className={linkClass}>
      {children}
      <ArrowSquareOut aria-hidden className="ml-1 inline align-[-0.125em]" />
    </a>
  );
}

const OS_NAMES = { windows: "Windows", linux: "Linux" } as const;

/** 「Linux」のボタンと、押すと開く形式の一覧。形式ごとにボタンを並べると、どれを押せばよいか迷う */
function LinuxMenu({ packages }: { packages: ReturnType<typeof linuxPackages> }) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <Menu.Trigger
        data-ripple
        aria-label={t("download_for", { os: OS_NAMES.linux })}
        className={buttonClass({ variant: "solid", size: "xl" })}
      >
        <LinuxLogo aria-hidden className="size-6" />
        Linux
        <CaretDown aria-hidden className="size-4" />
      </Menu.Trigger>
      <MenuPopup open={open} align="center">
        {packages.map(({ name, asset }) => (
          <Menu.LinkItem key={name} href={asset.url} closeOnClick className={menuItemClass}>
            {name}
          </Menu.LinkItem>
        ))}
      </MenuPopup>
    </Menu.Root>
  );
}

function ReleaseDetails({ release, os, channel }: { release: Release; os: Os; channel: Channel }) {
  const t = useT("download");
  const locale = useLocale();
  // サーバーとブラウザで日付がずれないように、UTC で書く
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "long", timeZone: "UTC" }).format(
    new Date(release.date),
  );
  const installer = windowsInstaller(release);
  const packages = linuxPackages(release);
  const buttons = {
    windows: installer && (
      <ButtonAnchor
        key="windows"
        href={installer.url}
        variant="solid"
        size="xl"
        aria-label={t("download_for", { os: OS_NAMES.windows })}
      >
        <WindowsLogo aria-hidden className="size-6" />
        Windows
        <DownloadSimple aria-hidden className="size-5" />
      </ButtonAnchor>
    ),
    linux: packages.length > 0 && <LinuxMenu key="linux" packages={packages} />,
  };
  // 閲覧者の OS のボタンを先に置く
  const order: Os[] = os === "linux" ? ["linux", "windows"] : ["windows", "linux"];
  const missing = order.filter((o) => !buttons[o]);
  return (
    <section className="flex flex-col items-center gap-6 self-stretch py-6 md:py-8">
      <div className="flex flex-wrap items-baseline justify-center gap-x-4 gap-y-1">
        <h2 className="font-mono text-2xl font-bold md:text-3xl">{release.tag}</h2>
        <p className={sectionBodyClass}>{t("released", { date })}</p>
        {/* 変更履歴は GitHub のリリースのページに載せ、このサイトには置かない */}
        <External href={release.url}>{t("changelog")}</External>
      </div>
      {channel === "nightly" && <p className={sectionBodyClass}>{t("nightly_note")}</p>}
      {missing.length < order.length && (
        <div className="flex flex-wrap justify-center gap-3">{order.map((o) => buttons[o])}</div>
      )}
      {missing.map((o) => (
        <p key={o} className={sectionBodyClass}>
          {t("no_package", { os: OS_NAMES[o] })}
        </p>
      ))}
    </section>
  );
}

/** ダウンロードのページ。安定版とナイトリーを切り替える。閲覧者の OS のボタンを先に置く */
function Download() {
  const data = Route.useLoaderData();
  const t = useT("download");
  const locale = useLocale();
  const [channel, setChannel] = useState<Channel>("stable");
  const release = data.releases?.[channel];
  return (
    <>
      <ScrollFade />
      <div
        className={cx(
          containerClass,
          "flex grow flex-col items-center justify-center gap-8 py-16 text-center",
        )}
      >
        <div className="flex flex-col items-center gap-3">
          <h1 className={sectionHeadingClass}>{translate(locale, "meta", "download_title")}</h1>
          <p className={sectionBodyClass}>{t("lead")}</p>
        </div>
        <div>
          <Switch
            label={t("channel")}
            value={channel}
            onChange={setChannel}
            items={[
              { value: "stable", label: t("stable") },
              { value: "nightly", label: t("nightly") },
            ]}
          />
        </div>
        {release ? (
          <ReleaseDetails release={release} os={data.os} channel={channel} />
        ) : (
          <p className={sectionBodyClass}>{t("unavailable")}</p>
        )}
        <div className="flex flex-wrap items-baseline justify-center gap-x-6 gap-y-2">
          <Link
            to="/$locale/docs/$"
            params={{ locale, _splat: "installation" }}
            className={linkClass}
          >
            {t("install_guide")}
          </Link>
          <External href={RELEASES_URL}>{t("all_releases")}</External>
        </div>
      </div>
    </>
  );
}
