import { Menu } from "@base-ui/react/menu";
import { ToggleGroup } from "@base-ui/react/toggle-group";
import { Toggle } from "@base-ui/react/toggle";
import { ArrowSquareOut } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { LinuxLogo } from "@phosphor-icons/react/dist/csr/LinuxLogo";
import { WindowsLogo } from "@phosphor-icons/react/dist/csr/WindowsLogo";
import { createFileRoute, Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";

import { getDownloads } from "@/download/getDownloads";
import { type Os, packagesFor, type Release } from "@/download/releases";
import { translate, useLocale, useT } from "@/i18n/index";
import { RELEASES_URL } from "@/links";
import { pageTitle, seo } from "@/seo";
import { ButtonAnchor } from "@/ui/Button";
import { MenuPopup } from "@/ui/Popup";
import { buttonClass, containerClass, cx, menuItemClass, textClass } from "@/ui/variants";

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

const linkClass = buttonClass({ variant: "text", size: "none", className: "text-sm" });

/** 一つだけを選ぶ切り替え。選んでいるものを押しても外さない */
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
  return (
    <ToggleGroup
      aria-label={label}
      value={[value]}
      onValueChange={([v]) => v && onChange(v as T)}
      className="inline-flex rounded-full bg-control-on-background p-1"
    >
      {items.map((item) => (
        <Toggle
          key={item.value}
          value={item.value}
          className="inline-flex h-8 cursor-pointer items-center gap-2 rounded-full px-4 text-sm font-medium text-neutral-text-low transition-colors duration-(--duration-normal) hover:text-neutral-text data-pressed:bg-card data-pressed:text-neutral-text"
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

function Row({ title, detail, children }: { title: string; detail: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4">
      <div className="min-w-0">
        <p className="font-medium">{title}</p>
        <p className={textClass("muted")}>{detail}</p>
      </div>
      {children}
    </div>
  );
}

/** 「ダウンロード…」のボタンと、押すと開く形式の一覧 */
function PackageMenu({
  packages,
  mb,
}: {
  packages: ReturnType<typeof packagesFor>;
  mb: (bytes: number) => string;
}) {
  const t = useT("download");
  const [open, setOpen] = useState(false);
  return (
    <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
      <Menu.Trigger
        data-ripple
        className={buttonClass({ variant: "solid", size: "md", className: "shrink-0" })}
      >
        <DownloadSimple aria-hidden className="size-4" />
        {t("download_menu")}
        <CaretDown aria-hidden className="size-3.5" />
      </Menu.Trigger>
      <MenuPopup open={open} className="w-96 max-w-[calc(100vw-24px)]">
        {packages.map(({ key, asset }) => (
          <Menu.LinkItem key={key} href={asset.url} closeOnClick className={menuItemClass}>
            <span className="min-w-0">
              <span className="block font-medium">{t(key)}</span>
              <span className="block text-xs text-neutral-text-low">
                {t(`${key}_for`)} · {mb(asset.size)}
              </span>
            </span>
          </Menu.LinkItem>
        ))}
      </MenuPopup>
    </Menu.Root>
  );
}

function ReleaseCard({ release, os, channel }: { release: Release; os: Os; channel: Channel }) {
  const t = useT("download");
  const locale = useLocale();
  // サーバーとブラウザで日付がずれないように、UTC で書く
  const date = new Intl.DateTimeFormat(locale, { dateStyle: "long", timeZone: "UTC" }).format(
    new Date(release.date),
  );
  const size = new Intl.NumberFormat(locale, {
    style: "unit",
    unit: "megabyte",
    maximumFractionDigits: 1,
  });
  const mb = (bytes: number) => size.format(bytes / 1e6);
  const packages = packagesFor(release, os);
  return (
    <section className="flex flex-col gap-6 rounded-2xl bg-ctp-mantle p-6">
      <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
        <h2 className="font-mono text-xl font-bold">{release.tag}</h2>
        <p className="text-sm text-neutral-text-low">{t("released", { date })}</p>
        {/* 変更履歴は GitHub のリリースのページに載せ、このサイトには置かない */}
        <span className="ml-auto">
          <External href={release.url}>{t("changelog")}</External>
        </span>
      </div>
      {channel === "nightly" && <p className={textClass("muted")}>{t("nightly_note")}</p>}
      {packages.length === 0 ? (
        <p className={textClass("muted")}>{t("no_package")}</p>
      ) : packages.length === 1 ? (
        <Row
          title={t(packages[0].key)}
          detail={`${t(`${packages[0].key}_for`)} · ${mb(packages[0].asset.size)}`}
        >
          <ButtonAnchor href={packages[0].asset.url} variant="solid" size="md" className="shrink-0">
            <DownloadSimple aria-hidden className="size-4" />
            {t("download")}
          </ButtonAnchor>
        </Row>
      ) : (
        // 形式ごとにボタンを並べると、どれを押せばよいか迷う。ボタンは一つにして、形式はメニューで選ぶ
        <Row title={t("packages")} detail={t("packages_for")}>
          <PackageMenu packages={packages} mb={mb} />
        </Row>
      )}
    </section>
  );
}

/** ダウンロードのページ。安定版とナイトリー、Windows と Linux を切り替える。OS の初期値は閲覧者の OS */
function Download() {
  const data = Route.useLoaderData();
  const t = useT("download");
  const locale = useLocale();
  const [channel, setChannel] = useState<Channel>("stable");
  const [os, setOs] = useState<Os>(data.os);
  const release = data.releases?.[channel];
  return (
    <div className={cx(containerClass, "mx-auto flex max-w-3xl flex-col gap-8 py-16")}>
      <div className="flex flex-col gap-3">
        <h1 className={textClass("section")}>{translate(locale, "meta", "download_title")}</h1>
        <p className={textClass("muted", "text-base")}>{t("lead")}</p>
      </div>
      <div className="flex flex-wrap gap-3">
        <Switch
          label={t("channel")}
          value={channel}
          onChange={setChannel}
          items={[
            { value: "stable", label: t("stable") },
            { value: "nightly", label: t("nightly") },
          ]}
        />
        <Switch
          label={t("os")}
          value={os}
          onChange={setOs}
          items={[
            {
              value: "windows",
              label: (
                <>
                  <WindowsLogo aria-hidden className="size-4" />
                  Windows
                </>
              ),
            },
            {
              value: "linux",
              label: (
                <>
                  <LinuxLogo aria-hidden className="size-4" />
                  Linux
                </>
              ),
            },
          ]}
        />
      </div>
      {release ? (
        <ReleaseCard release={release} os={os} channel={channel} />
      ) : (
        <p className={textClass("muted")}>{t("unavailable")}</p>
      )}
      <div className="flex flex-wrap items-baseline gap-x-6 gap-y-2">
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
  );
}
