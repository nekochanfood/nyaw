import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { List } from "@phosphor-icons/react/dist/csr/List";
import { Link } from "@tanstack/react-router";

import { locales, nativeNames } from "@/i18n/config";
import { useLocale, useT } from "@/i18n/index";
import { CornerMenu } from "@/layout/CornerMenu";
import { useChangeLocale } from "@/layout/LanguageMenu";
import { REPO_URL } from "@/links";
import { buttonClass } from "@/ui/variants";
import { useNavItems } from "@/layout/nav";

/**
 * サイト全体のメニュー。左上のボタンが広がって面になり（CornerMenu）、ホーム、ページの一覧、GitHub、言語が入る。
 * 開閉の状態はヘッダーが持つ
 */
export function MobileMenu({ open, setOpen }: { open: boolean; setOpen: (open: boolean) => void }) {
  const t = useT("nav");
  const locale = useLocale();
  const changeLocale = useChangeLocale();
  const items = useNavItems();
  const close = () => setOpen(false);
  const rowClass =
    "flex items-center gap-3 rounded-xl px-3 py-2.5 text-lg font-semibold transition-colors hover:bg-[#303030]";
  return (
    <CornerMenu
      corner="top-left"
      open={open}
      setOpen={setOpen}
      trigger={{
        "data-menu-trigger": "",
        "aria-label": t("open_menu"),
        className: buttonClass({ variant: "fixed", size: "iconXl" }),
      }}
      face={<List weight="bold" className="size-5 md:size-6" />}
      title={t("open_menu")}
      className="pb-2"
    >
      <nav className="flex flex-col px-2 pt-2">
        <Link data-menu-item to="/$locale" params={{ locale }} onClick={close} className={rowClass}>
          {t("home")}
        </Link>
        {items.map((item) => (
          <Link
            key={item.to}
            data-menu-item
            to={item.to}
            params={item.params}
            hash={item.hash}
            onClick={close}
            className={rowClass}
          >
            {item.label}
          </Link>
        ))}
        <a data-menu-item href={REPO_URL} target="_blank" rel="noopener" className={rowClass}>
          <GithubLogo size={22} />
          {t("github")}
        </a>
      </nav>
      <div
        data-menu-item
        className="mx-2 mt-2 flex flex-wrap items-center gap-2 border-t border-[#ffffff1a] px-2 pt-3 pb-1"
      >
        {locales.map((l) => (
          <button
            key={l}
            type="button"
            lang={l}
            aria-pressed={l === locale}
            onClick={() => changeLocale(l)}
            className={buttonClass({
              variant: "card",
              size: "md",
              className: l === locale ? "bg-neutral-text/8" : "",
            })}
          >
            {nativeNames[l]}
          </button>
        ))}
      </div>
    </CornerMenu>
  );
}
