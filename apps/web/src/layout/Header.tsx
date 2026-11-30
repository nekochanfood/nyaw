import { GithubLogo } from "@phosphor-icons/react/dist/csr/GithubLogo";
import { Link } from "@tanstack/react-router";
import { animate, createTimeline, stagger } from "animejs";
import { useLayoutEffect, useRef, useState } from "react";

import { useLocale, useT } from "@/i18n/index";
import { REPO_URL } from "@/links";
import { reducedMotion } from "@/motion/reducedMotion";
import { ButtonAnchor, ButtonLink } from "@/ui/Button";
import { Tooltip } from "@/ui/Popup";
import { LanguageMenu } from "@/layout/LanguageMenu";
import { Logo } from "@/layout/Logo";
import { useLoadingDone } from "@/layout/Loading";
import { MENU_ITEM_SHIFT, MobileMenu } from "@/layout/MobileMenu";
import { useNavItems } from "@/layout/nav";
import { ThemeToggle } from "@/layout/ThemeToggle";

/** ロゴをホバーしたときに、首をかしげるように小さく揺らす */
function wiggle(el: Element | null) {
  if (!el || reducedMotion()) return;
  animate(el, {
    rotate: [0, -10, 8, -4, 0],
    duration: 700,
    ease: "out(2)",
    composition: "replace",
  });
}

export function Header() {
  const t = useT("nav");
  const locale = useLocale();
  const items = useNavItems();
  const ref = useRef<HTMLElement>(null);
  const loaded = useLoadingDone();
  const [menuOpen, setMenuOpen] = useState(false);
  const menuWasOpen = useRef(false);

  // 狭い画面のメニューを開いている間は、ロゴと右のボタンを上へ引っ込める。閉じたら戻す
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || menuWasOpen.current === menuOpen) return;
    menuWasOpen.current = menuOpen;
    const targets = [...el.querySelectorAll<HTMLElement>("[data-menu-hide]")];
    // 引っ込めている間は、フォーカスも当たらないようにする
    for (const target of targets) target.inert = menuOpen;
    if (reducedMotion()) {
      for (const target of targets) target.style.visibility = menuOpen ? "hidden" : "";
      return;
    }
    const anim = animate(targets, {
      opacity: menuOpen ? 0 : 1,
      y: menuOpen ? -MENU_ITEM_SHIFT : 0,
      duration: menuOpen ? 250 : 500,
      delay: stagger(40),
      ease: menuOpen ? "in(2)" : "out(3)",
    });
    return () => {
      anim.cancel();
    };
  }, [menuOpen]);

  /*
    読み込み画面が消えたら、ページのフェードイン（PageTransition）に少し遅れて、項目が上から降りてくる。
    左側（メニューのボタン、ロゴ、ページへのリンク）と右側（GitHub、言語、テーマ）は同時に動き出し、
    左側は左端の項目から、右側は右端の項目から順に降りてくる。幅によって出ない項目は数えない
  */
  useLayoutEffect(() => {
    const el = ref.current;
    if (!loaded || !el || reducedMotion()) return;
    // 登場が終わったら、項目を隠す CSS（styles.css の .motion）を外す。あとで作り直された項目も見えるようにする
    const ready = () => (document.documentElement.dataset.headerReady = "");
    const items = (side: "left" | "right") =>
      [
        ...el.querySelectorAll<HTMLElement>(`[data-header-side="${side}"] [data-header-item]`),
      ].filter((item) => item.getClientRects().length > 0);
    const drop = { opacity: [0, 1], y: [-32, 0], duration: 800, ease: "out(3)" };
    const timeline = createTimeline({ onComplete: ready })
      .add(items("left"), { ...drop, delay: stagger(50, { start: 300 }) }, 0)
      .add(items("right"), { ...drop, delay: stagger(50, { start: 300, from: "last" }) }, 0);
    return () => {
      timeline.cancel();
      ready();
    };
  }, [loaded]);

  return (
    <header ref={ref} className="frame-x sticky top-0 z-(--layer-header) h-(--frame-top)">
      {/*
        上辺の帯（styles.css の --frame-top）に載せる。面は持たず、帯の色がそのまま見える。
        md 以上では、左右を本文のカードの角丸の分（--frame-radius-base）空ける。倍率を掛けた --frame-radius は、
        40px のボタンの中の余白も加わって空きすぎるので使わない。ロゴは自分の左の余白で本文の端にそろえる。
        メニューのボタンを出す幅（md 未満）では、左右の余白を置かない
      */}
      <div className="flex h-full w-full items-center justify-between gap-2 md:px-(--frame-radius-base)">
        <div data-header-side="left" className="flex items-center gap-2">
          {/* 狭い画面のメニューのボタン。ロゴの左隣に置く */}
          <div data-header-item className="md:hidden">
            <MobileMenu open={menuOpen} setOpen={setMenuOpen} />
          </div>
          <Link
            data-header-item
            data-menu-hide
            to="/$locale"
            params={{ locale }}
            aria-label={t("home")}
            // ロゴの画像をドラッグ不可にしても、リンクごとドラッグできるので、リンクも止める
            draggable={false}
            // 左の余白は、ヘッダーの余白と足して本文の端（--content-pad-x）になる幅。右は、md 以上で隣のリンクの文字までが
            // 左と同じ 32px になる幅（px-1 の 4px + mr-1 の 4px + gap-2 の 8px + リンクの余白の 16px）
            className="mr-1 flex h-10 select-none items-center rounded-lg px-1 md:pl-[calc(var(--content-pad-x)-var(--frame-radius-base))]"
            onMouseEnter={(e) => wiggle(e.currentTarget.querySelector("[data-logo]"))}
          >
            {/* 揺らすのはロゴの絵だけ。余白込みの箱を回すと、回転の中心がずれる */}
            <span data-logo className="inline-flex">
              <Logo kind="mini" className="h-8 w-auto" />
            </span>
          </Link>
          <nav className="hidden items-center gap-1 md:flex">
            {items.map((item) => (
              // key は言語で変わらないリンク先にする（文言にすると、言語を替えたときに作り直される）
              <ButtonLink
                key={item.to}
                data-header-item
                to={item.to}
                params={item.params}
                hash={item.hash}
                variant="onFrame"
                size="md"
                // 開いているページのリンクの下に点を出す。ルーターは配下のページでも data-status を付ける
                className="relative after:absolute after:bottom-1 after:left-1/2 after:size-1 after:-translate-x-1/2 after:rounded-full data-[status=active]:after:bg-ctp-blue"
              >
                {/* 太さは中の span で指定する。ボタンの className では md の font-medium を上書きできない */}
                <span className="font-bold">{item.label}</span>
              </ButtonLink>
            ))}
          </nav>
        </div>
        <div data-header-side="right" data-menu-hide className="flex items-center gap-1">
          {/* GitHub への入口は、狭い画面（md 未満）ではフルスクリーンメニューの項目に任せる */}
          <div data-header-item className="hidden md:block">
            <Tooltip label={t("github")}>
              <ButtonAnchor
                href={REPO_URL}
                target="_blank"
                rel="noopener"
                aria-label={t("github")}
                variant="onFrame"
              >
                <GithubLogo size={20} />
              </ButtonAnchor>
            </Tooltip>
          </div>
          <div data-header-item>
            <LanguageMenu />
          </div>
          <div data-header-item>
            <ThemeToggle />
          </div>
        </div>
      </div>
    </header>
  );
}
