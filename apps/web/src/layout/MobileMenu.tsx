import { CaretLeft } from "@phosphor-icons/react/dist/csr/CaretLeft";
import { CaretRight } from "@phosphor-icons/react/dist/csr/CaretRight";
import { Check } from "@phosphor-icons/react/dist/csr/Check";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { List } from "@phosphor-icons/react/dist/csr/List";
import { Translate } from "@phosphor-icons/react/dist/csr/Translate";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { locales, nativeNames } from "@/i18n/config";
import { useLocale, useT } from "@/i18n/index";
import { CornerMenu } from "@/layout/CornerMenu";
import { useChangeLocale } from "@/layout/LanguageMenu";
import { type MenuScreen, MenuStack } from "@/layout/MenuStack";
import { REPO_URL } from "@/links";
import { ExternalLink } from "@/ui/ExternalLink";
import { buttonClass, cx } from "@/ui/variants";
import { useNavItems } from "@/layout/nav";

/**
 * サイト全体のメニュー。左上のボタンが広がって面になり（CornerMenu）、ホーム、ページの一覧、GitHub、言語が入る。
 * 言語の変更は面を開いたまま中のスライドで表示するネストした一覧（MenuStack）に入れる。開閉の状態はヘッダーが持つ
 */
export function MobileMenu({ open, setOpen }: { open: boolean; setOpen: (open: boolean) => void }) {
  const t = useT("nav");
  const locale = useLocale();
  const changeLocale = useChangeLocale();
  const items = useNavItems();
  const [stack, setStack] = useState<string[]>(["root"]);
  const handleOpenChange = (next: boolean) => {
    // 閉じる間は今の画面のまま縮め、次に開くときにルートの一覧へ戻す（閉じる動きとスライドを重ねない）
    if (next) setStack((s) => (s.length === 1 ? s : ["root"]));
    setOpen(next);
  };
  const close = () => handleOpenChange(false);
  const push = (id: string) => setStack((s) => [...s, id]);
  const back = () => setStack((s) => (s.length > 1 ? s.slice(0, -1) : s));
  const rowClass =
    "flex items-center gap-3 rounded-xl px-3 py-2.5 text-lg font-semibold transition-colors hover:bg-[#303030]";
  const screens: MenuScreen[] = stack.map((id) =>
    id === "language"
      ? {
          id,
          content: (
            <div className="flex flex-col px-2 pt-2">
              <button
                type="button"
                data-menu-item
                onClick={back}
                className={cx(rowClass, "w-full cursor-pointer text-left")}
              >
                <CaretLeft size={22} weight="bold" />
                {t("back")}
              </button>
              {locales.map((l) => (
                <button
                  key={l}
                  type="button"
                  data-menu-item
                  lang={l}
                  aria-pressed={l === locale}
                  onClick={() => changeLocale(l)}
                  className={cx(rowClass, "w-full cursor-pointer text-left")}
                >
                  {nativeNames[l]}
                  <span className="ml-auto flex w-5 justify-end" aria-hidden>
                    {l === locale && <Check size={20} weight="bold" />}
                  </span>
                </button>
              ))}
            </div>
          ),
        }
      : {
          id: "root",
          content: (
            <nav className="flex flex-col px-2 pt-2">
              <Link
                data-menu-item
                to="/$locale"
                params={{ locale }}
                onClick={close}
                className={rowClass}
              >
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
              <ExternalLink
                data-menu-item
                href={REPO_URL}
                className={rowClass}
                iconClass="ml-auto text-base text-[#eeeeee]/70"
              >
                <GithubLogo size={22} />
                {t("github")}
              </ExternalLink>
              <button
                type="button"
                data-menu-item
                data-menu-target="language"
                aria-label={t("language")}
                onClick={() => push("language")}
                className={cx(rowClass, "w-full cursor-pointer text-left")}
              >
                <Translate size={22} />
                <span>{t("language")}</span>
                <span className="ml-auto flex items-center gap-1.5 text-sm font-normal text-[#eeeeee]/70">
                  <span lang={locale}>{nativeNames[locale]}</span>
                  <CaretRight size={16} weight="bold" aria-hidden />
                </span>
              </button>
            </nav>
          ),
        },
  );
  return (
    <CornerMenu
      corner="top-left"
      open={open}
      setOpen={handleOpenChange}
      trigger={{
        "data-menu-trigger": "",
        "aria-label": t("open_menu"),
        className: buttonClass({ variant: "fixed", size: "iconXl" }),
      }}
      face={<List weight="bold" className="size-5 md:size-6" />}
      title={t("open_menu")}
      className="pb-2"
    >
      <MenuStack screens={screens} onBack={stack.length > 1 ? back : undefined} />
    </CornerMenu>
  );
}
