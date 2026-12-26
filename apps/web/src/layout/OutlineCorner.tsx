import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import { setNotchExtend } from "@/layout/CornerNotch";
import { introDelay } from "@/layout/cornerIntro";
import { CornerSlot, STRETCH_SLOT } from "@/layout/CornerSlot";
import { cornerMotion } from "@/layout/cornerMotion";
import { useCorner, useMedia } from "@/layout/corners";
import { useLoadingSettled } from "@/layout/Loading";

/**
 * 本文のカードの右上の角に置く、見出しの一覧のボタン。ドキュメントのページが渡し、右に見出しの列が出ない幅（xl 未満）で出す。
 * 出入りの動きは、左上のメニューや右下のボタンと同じ（cornerMotion）
 */
export function OutlineCorner() {
  const outline = useCorner("outline");
  const narrow = useMedia("(width < 80rem)");
  const loaded = useLoadingSettled();
  const show = loaded && narrow && outline !== null;
  // しまい終わるまでは、最後に渡されたボタンを見せる
  const [kept, setKept] = useState<ReactNode>(null);
  if (show && kept !== outline) setKept(outline);
  if (kept === null) return null;
  return (
    <Slot show={show} onHidden={() => setKept(null)}>
      {kept}
    </Slot>
  );
}

function Slot({
  show,
  onHidden,
  children,
}: {
  show: boolean;
  onHidden: () => void;
  children: ReactNode;
}) {
  const slot = useRef<HTMLDivElement>(null);
  const motion = useRef<ReturnType<typeof cornerMotion> | null>(null);

  useLayoutEffect(() => {
    const el = slot.current!;
    // 見出しの名前でボタンの幅が変わるので、凹みの長さを合わせ続ける
    const fit = () => setNotchExtend("top-right", el.offsetWidth - el.offsetHeight);
    fit();
    const resize = new ResizeObserver(fit);
    resize.observe(el);
    motion.current = cornerMotion("top-right", el);
    return () => {
      resize.disconnect();
      motion.current?.cancel();
    };
  }, []);
  useLayoutEffect(() => {
    motion.current?.set(show, { delay: show ? introDelay("top-right") : 0, onHidden });
    // oxlint-disable-next-line react-hooks/exhaustive-deps -- 出入りは show が変わったときだけ始める
  }, [show]);

  return (
    <CornerSlot
      corner="top-right"
      slotRef={slot}
      // 狭い画面では、左上の2つのボタンのノッチに届かない幅までに制限する
      className="max-w-[calc(100%-var(--notch-depth)-var(--notch-button)-2.5rem)] md:max-w-72"
      style={{ visibility: "hidden", transformOrigin: STRETCH_SLOT.transformOrigin }}
    >
      {children}
    </CornerSlot>
  );
}
