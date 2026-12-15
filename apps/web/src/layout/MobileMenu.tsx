import { Dialog } from "@base-ui/react/dialog";
import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { List } from "@phosphor-icons/react/dist/csr/List";
import { X } from "@phosphor-icons/react/dist/csr/X";
import { Link } from "@tanstack/react-router";
import { animate, stagger } from "animejs";
import { useCallback, useEffect, useLayoutEffect, useRef } from "react";

import { locales, nativeNames } from "@/i18n/config";
import { useLocale, useT } from "@/i18n/index";
import { useChangeLocale } from "@/layout/LanguageMenu";
import { Logo } from "@/layout/Logo";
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

/*
  出入りの動きは website_V3 の pomacentrus（FullScreenMenu）と同じ。
  開くときは、面が 300ms でフェードインし、250ms 遅れて項目が 128px 下から 50ms ずつ遅らせて入る。
  閉じるときは、項目が 300ms で下へ沈みながら消え（最後の項目から順に 50ms ずつ遅らせる）、全部消えてから面が 300ms で薄れる。
  GSAP の power2 は anime.js の 3 乗（out(3)）に当たる
*/
const PANEL_MS = 300;
const ITEM_SHIFT = 128;
const ITEM_STAGGER = 50;
const ITEM_START = 250;
const ITEM_ENTER = { duration: 1000, ease: "cubicBezier(0.16, 1, 0.3, 1)" };
const ITEM_EXIT = { duration: 300, ease: "in(3)" };

/**
 * サイト全体のメニュー。ヘッダーの下から画面の下端までを帯と同じ色で覆い、本文のカードを隠して、帯の上にロゴ、
 * ページの一覧、GitHub、言語、テーマを並べる。開閉の状態はヘッダーが持つ
 */
export function MobileMenu({ open, setOpen }: { open: boolean; setOpen: (open: boolean) => void }) {
  const t = useT("nav");
  const locale = useLocale();
  const changeLocale = useChangeLocale();
  const items = useNavItems();
  const iconRef = useRef<HTMLSpanElement>(null);
  const wasOpen = useRef(open);
  // 閉じたときに、ハンバーガーが回って戻る（X は開くたびに作り直されるので、作られたときに回す）
  useEffect(() => {
    if (wasOpen.current && !open && iconRef.current) spin(iconRef.current);
    wasOpen.current = open;
  }, [open]);
  // 項目は、ロゴ、ページ、GitHub、言語とテーマの行の順。面は、すべての項目が消えてから薄れる
  const itemCount = items.length + 3;
  const presence = usePopupPresence<HTMLDivElement>(open, {
    axis: "y",
    offset: 0,
    enter: PANEL_MS,
    exit: PANEL_MS,
    enterEase: "out(3)",
    exitEase: "inOut(3)",
    exitDelay: ITEM_EXIT.duration + ITEM_STAGGER * (itemCount - 1),
  });
  const popupRef = useRef<HTMLDivElement | null>(null);
  const justMounted = useRef(false);
  // 開いたときに、項目が上から順に入る
  const ref = useCallback(
    (el: HTMLDivElement | null) => {
      presence(el);
      popupRef.current = el;
      if (!el) return;
      justMounted.current = true;
      if (reducedMotion()) return;
      animate(el.querySelectorAll("[data-menu-item]"), {
        opacity: [0, 1],
        y: [ITEM_SHIFT, 0],
        ...ITEM_ENTER,
        delay: stagger(ITEM_STAGGER, { start: ITEM_START }),
      });
    },
    [presence],
  );
  /*
    閉じるときは、項目が下から順に沈みながら消え、全部消えてから面が薄れる。
    閉じている途中で開き直したときは戻す
  */
  useLayoutEffect(() => {
    const el = popupRef.current;
    const mounted = justMounted.current;
    justMounted.current = false;
    if (!el || (open && mounted) || reducedMotion()) return;
    const anim = animate(el.querySelectorAll("[data-menu-item]"), {
      opacity: open ? 1 : 0,
      y: open ? 0 : ITEM_SHIFT,
      ...(open ? ITEM_ENTER : ITEM_EXIT),
      delay: stagger(ITEM_STAGGER, { from: open ? "first" : "last" }),
    });
    return () => {
      anim.cancel();
    };
  }, [open]);
  const close = () => setOpen(false);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger
        aria-label={t("open_menu")}
        className={buttonClass({ variant: "card", size: "iconXl" })}
      >
        <span ref={iconRef} className="inline-flex">
          <List weight="bold" className="size-5 md:size-6" />
        </span>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Popup
          ref={ref}
          // タップやクリックで開いたときに、最初のリンクにフォーカスの枠を出さない。キーボードのときだけ中へ移す
          initialFocus={(type) => type === "keyboard"}
          className="frame-x fixed inset-x-0 top-(--frame-top) bottom-0 z-(--layer-menu) flex flex-col gap-2 overflow-y-auto bg-frame px-5 pt-24 pb-8 outline-none"
        >
          {/* ボタンは面の下になるので、同じ位置に閉じるボタンを置く */}
          <Dialog.Close
            aria-label={t("close_menu")}
            className={buttonClass({
              variant: "card",
              size: "iconXl",
              className:
                "absolute top-[calc(var(--notch-center)-var(--notch-button)/2)] left-[calc(var(--notch-center)-var(--notch-button)/2)]",
            })}
          >
            <span ref={spinOnMount} className="inline-flex">
              <X weight="bold" className="size-5 md:size-6" />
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
            className="mb-2 flex h-10 select-none items-center self-start"
          >
            <Logo kind="mini" className="h-8 w-auto" />
          </Link>
          <nav className="flex flex-col">
            {items.map((item) => (
              <Link
                key={item.to}
                data-menu-item
                to={item.to}
                params={item.params}
                hash={item.hash}
                onClick={close}
                className="border-b border-frame-line py-4 text-3xl font-bold"
              >
                {item.label}
              </Link>
            ))}
            <a
              data-menu-item
              href={REPO_URL}
              target="_blank"
              rel="noopener"
              className="flex items-center gap-3 py-4 text-3xl font-bold"
            >
              <GithubLogo size={28} />
              {t("github")}
            </a>
          </nav>
          <div data-menu-item className="mt-4 flex flex-wrap items-center gap-2">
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
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
