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
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { slideFrom, usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass } from "@/ui/variants";
import { useNavItems } from "@/layout/nav";

/** メニューの開閉で、項目が動く距離（px） */
const MENU_ITEM_SHIFT = 24;

/** ハンバーガーと X が入れ替わるたびに、新しいアイコンが少し行き過ぎながら回って入る */
function spin(el: HTMLElement) {
  if (reducedMotion()) return;
  animate(el, { rotate: [-90, 0], duration: duration("normal"), ease: "outBack(1.7)" });
}

/** 作られたときに回す ref（関数を固定して、描き直しで回し直さない） */
const spinOnMount = (el: HTMLElement | null) => {
  if (el) spin(el);
};

/**
 * 面の出入り。面は帯と同じ色で動きが見えないので、ずらさずに薄れるだけにする。閉じるときは、項目が消え始めてから面を薄れさせ、下の本文のカードが
 * ゆっくり見えてくるようにする（既定の in(3) では、最後の一瞬で消えたように見える）
 */
const PRESENCE = { ...slideFrom("bottom", 0, "slow", "slow"), exitEase: "out(2)", exitDelay: 120 };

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
  const presence = usePopupPresence<HTMLDivElement>(open, PRESENCE);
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
        y: [MENU_ITEM_SHIFT, 0],
        duration: 500,
        delay: stagger(60, { start: 80 }),
        ease: "out(4)",
      });
    },
    [presence],
  );
  /*
    閉じるときは、項目が下から順に沈みながら消え、少し遅れて面が薄れる（PRESENCE）。
    閉じている途中で開き直したときは戻す
  */
  useLayoutEffect(() => {
    const el = popupRef.current;
    const mounted = justMounted.current;
    justMounted.current = false;
    if (!el || (open && mounted) || reducedMotion()) return;
    const anim = animate(el.querySelectorAll("[data-menu-item]"), {
      opacity: open ? 1 : 0,
      y: open ? 0 : MENU_ITEM_SHIFT,
      duration: duration("normal"),
      delay: stagger(40, { reversed: !open }),
      ease: open ? "out(3)" : "in(2)",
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
