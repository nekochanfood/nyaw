import { Dialog } from "@base-ui/react/dialog";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { List } from "@phosphor-icons/react/dist/csr/List";
import { Link } from "@tanstack/react-router";
import { useCallback, useLayoutEffect, useRef } from "react";

import { locales, nativeNames } from "@/i18n/config";
import { useLocale, useT } from "@/i18n/index";
import { CORNER_POSITION } from "@/layout/CornerSlot";
import { useChangeLocale } from "@/layout/LanguageMenu";
import { CLOSE_MS, menuMotion } from "@/layout/menuMotion";
import { ThemeToggle } from "@/layout/ThemeToggle";
import { REPO_URL } from "@/links";
import { usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass } from "@/ui/variants";
import { useNavItems } from "@/layout/nav";

/**
 * サイト全体のメニュー。左上のボタンが広がって面になり（menuMotion）、ホーム、ページの一覧、GitHub、言語、テーマが入る。
 * 面の色はボタンと同じで、開く前の姿はボタンそのもの（同じ位置と大きさ）。閉じるのは、外を押す、Esc、リンクを選ぶとき。
 * 開閉の状態はヘッダーが持つ
 */
export function MobileMenu({ open, setOpen }: { open: boolean; setOpen: (open: boolean) => void }) {
  const t = useT("nav");
  const locale = useLocale();
  const changeLocale = useChangeLocale();
  const items = useNavItems();
  // 面は、閉じる動きが終わってから外す
  const presence = usePopupPresence<HTMLDivElement>(open, {
    axis: "y",
    offset: 0,
    enter: 0,
    exit: 0,
    exitDelay: CLOSE_MS,
  });
  const motion = useRef<ReturnType<typeof menuMotion> | null>(null);
  const openNow = useRef(open);
  useLayoutEffect(() => {
    openNow.current = open;
  });
  // 面は開くたびに挿入される。挿入されたら、ボタンの姿から広げ始める
  const ref = useCallback(
    (el: HTMLDivElement | null) => {
      presence(el);
      motion.current?.cancel();
      motion.current = el ? menuMotion(el) : null;
      if (openNow.current) motion.current?.open();
    },
    [presence],
  );
  // 閉じると縮む。閉じている途中で開き直したときは、その姿から広がる
  useLayoutEffect(() => {
    if (open) motion.current?.open();
    else motion.current?.close();
  }, [open]);
  const close = () => setOpen(false);
  const rowClass =
    "flex items-center gap-3 rounded-xl px-3 py-2.5 text-lg font-semibold transition-colors hover:bg-[#303030]";
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger
        data-menu-trigger
        aria-label={t("open_menu")}
        className={buttonClass({
          variant: "fixed",
          size: "none",
          className: "flex h-12 w-full items-center justify-start overflow-hidden md:h-14",
        })}
      >
        <span className="grid size-12 shrink-0 place-items-center md:size-14">
          <List weight="bold" className="size-5 md:size-6" />
        </span>
        {/* ホバーで伸びたときに見せる（cornerMotion） */}
        <span
          data-corner-label
          aria-hidden
          className="shrink-0 pr-5 pl-1 text-sm font-semibold whitespace-nowrap"
        >
          {t("menu")}
        </span>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Popup
          ref={ref}
          // タップやクリックで開いたときに、最初のリンクにフォーカスの枠を出さない。キーボードのときだけ中へ移す
          initialFocus={(type) => type === "keyboard"}
          className="frame-x pointer-events-none fixed inset-x-0 top-(--frame-top) bottom-(--frame-gutter) z-(--layer-menu) outline-none"
        >
          <div
            data-menu-panel
            className={`pointer-events-auto absolute ${CORNER_POSITION["top-left"]} overflow-hidden bg-[#282828] text-[#eeeeee] [color-scheme:dark] [corner-shape:round]`}
          >
            {/* 閉じた姿のボタンのアイコン。面の左上に置く（ボタンが伸びていても、ラベルは面に出さない） */}
            <span
              aria-hidden
              data-menu-icon
              className="pointer-events-none absolute top-0 left-0 flex h-(--notch-button) items-center"
            >
              <span className="grid size-(--notch-button) shrink-0 place-items-center">
                <List weight="bold" className="size-5 md:size-6" />
              </span>
            </span>
            <div
              data-menu-content
              className="w-[min(20rem,calc(100vw-2*var(--frame-gutter)-1rem))] pb-2"
            >
              <Dialog.Title className="sr-only">{t("open_menu")}</Dialog.Title>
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
                <a
                  data-menu-item
                  href={REPO_URL}
                  target="_blank"
                  rel="noopener"
                  className={rowClass}
                >
                  <GithubLogo size={22} />
                  {t("github")}
                </a>
              </nav>
              <div
                data-menu-item
                className="mx-2 mt-2 flex flex-wrap items-center gap-2 border-t border-[#ffffff1a] px-2 pt-3 pb-1"
              >
                <ThemeToggle />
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
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
