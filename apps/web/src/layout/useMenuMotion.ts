import { useCallback, useLayoutEffect, useRef } from "react";

import { CLOSE_MS } from "@/layout/menuMotion";
import { usePopupPresence } from "@/ui/usePopupPresence";

export type MenuMotion = { open: () => void; close: () => void; cancel: () => void };

/**
 * ボタンが広がるメニューの動きを、ポップアップの出入りに合わせて再生する。返す ref をポップアップに付ける。
 * `create` は挿入されたポップアップの動きを作る（`useCallback` で包んで渡す）
 */
export function useMenuMotion(open: boolean, create: (popup: HTMLDivElement) => MenuMotion | null) {
  // 面は、閉じる動きが終わってから外す
  const presence = usePopupPresence<HTMLDivElement>(open, {
    axis: "y",
    offset: 0,
    enter: 0,
    exit: 0,
    exitDelay: CLOSE_MS,
  });
  const motion = useRef<MenuMotion | null>(null);
  const openNow = useRef(open);
  useLayoutEffect(() => {
    openNow.current = open;
  });
  // 面は開くたびに挿入される。挿入されたら、ボタンの姿から広げ始める
  const ref = useCallback(
    (el: HTMLDivElement | null) => {
      presence(el);
      motion.current?.cancel();
      motion.current = el && create(el);
      if (openNow.current) motion.current?.open();
    },
    [presence, create],
  );
  // 閉じると縮む。閉じている途中で開き直したときは、その姿から広がる
  useLayoutEffect(() => {
    if (open) motion.current?.open();
    else motion.current?.close();
  }, [open]);
  return ref;
}
