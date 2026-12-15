import { Dialog } from "@base-ui/react/dialog";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { List } from "@phosphor-icons/react/dist/csr/List";
import { X } from "@phosphor-icons/react/dist/csr/X";
import { Link } from "@tanstack/react-router";
import { animate } from "animejs";
import { useCallback, useLayoutEffect, useRef } from "react";

import { locales, nativeNames } from "@/i18n/config";
import { useLocale, useT } from "@/i18n/index";
import { CORNER_POSITION } from "@/layout/CornerSlot";
import { useChangeLocale } from "@/layout/LanguageMenu";
import { Logo } from "@/layout/Logo";
import { CLOSE_MS, menuMotion } from "@/layout/menuMotion";
import { ThemeToggle } from "@/layout/ThemeToggle";
import { REPO_URL } from "@/links";
import { reducedMotion } from "@/motion/reducedMotion";
import { usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass } from "@/ui/variants";
import { useNavItems } from "@/layout/nav";

/** ハンバーガーと X が入れ替わるたびに、新しいアイコンが少し行き過ぎながら回って入る */
function spin(el: HTMLElement) {
  if (reducedMotion()) return;
  animate(el, { rotate: [-90, 0], duration: 250, ease: "outBack(1.7)" });
}

/** 作られたときに回す ref（関数を固定して、描き直しで回し直さない） */
const spinOnMount = (el: HTMLElement | null) => {
  if (el) spin(el);
};

/**
 * サイト全体のメニュー。左上のボタンが広がって面になり（menuMotion）、ロゴ、ページの一覧、GitHub、言語、テーマが入る。
 * 面の色はボタンと同じで、開く前の姿はボタンそのもの（同じ位置と大きさ）。左上のボタンは面の中にもあり、閉じるボタンになる。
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
        aria-label={t("open_menu")}
        className={buttonClass({ variant: "fixed", size: "iconXl" })}
      >
        <List weight="bold" className="size-5 md:size-6" />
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
            className={`pointer-events-auto absolute ${CORNER_POSITION["top-left"]} size-(--notch-button) overflow-hidden rounded-[calc(var(--notch-button)/2)] bg-[#282828] text-[#eeeeee] [color-scheme:dark] [corner-shape:round]`}
          >
            <div className="w-[min(20rem,calc(100vw-2*var(--frame-gutter)-1rem))] pb-2">
              <div className="flex h-(--notch-button) items-center gap-1 pr-3">
                {/* ボタンは面の下になるので、同じ位置に同じボタンを置く。閉じ始めたらすぐ、ハンバーガーに替えて回す */}
                <Dialog.Close
                  aria-label={open ? t("close_menu") : t("open_menu")}
                  className={buttonClass({
                    variant: "fixed",
                    size: "iconXl",
                    className: "shrink-0",
                  })}
                >
                  <span key={open ? "x" : "list"} ref={spinOnMount} className="inline-flex">
                    {open ? (
                      <X weight="bold" className="size-5 md:size-6" />
                    ) : (
                      <List weight="bold" className="size-5 md:size-6" />
                    )}
                  </span>
                </Dialog.Close>
                <Dialog.Title className="sr-only">{t("open_menu")}</Dialog.Title>
                <Link
                  data-menu-item
                  to="/$locale"
                  params={{ locale }}
                  aria-label={t("home")}
                  draggable={false}
                  onClick={close}
                  className="flex h-10 select-none items-center px-2"
                >
                  <Logo kind="mini" className="h-7 w-auto" />
                </Link>
              </div>
              <nav className="flex flex-col px-2">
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
