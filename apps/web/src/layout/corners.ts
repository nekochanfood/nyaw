import { useLocation } from "@tanstack/react-router";
import {
  type ReactNode,
  useCallback,
  useLayoutEffect,
  useState,
  useSyncExternalStore,
} from "react";

/**
 * ページが、角のボタンの並びに足すボタン。`pages` は左上のメニューの右（Header）、`outline` は右上の角（OutlineCorner）。
 * 角の箱はページの外にあり、ページを移っても残るので、増減の動きを出せる。ページの側は要素だけを渡す
 */
type Name = "pages" | "outline";

const items: Record<Name, ReactNode> = { pages: null, outline: null };
const listeners = new Set<() => void>();

function put(name: Name, node: ReactNode) {
  items[name] = node;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** ページが出ている間、`node` を角に置く */
export function useProvideCorner(name: Name, node: ReactNode) {
  useLayoutEffect(() => put(name, node));
  useLayoutEffect(() => () => put(name, null), [name]);
}

/** 角に置くボタン。なければ null */
export const useCorner = (name: Name) =>
  useSyncExternalStore(
    subscribe,
    () => items[name],
    () => null,
  );

/** メディアクエリに当てはまるか。サーバーでは false */
export function useMedia(query: string) {
  return useSyncExternalStore(
    useCallback(
      (listener) => {
        const media = matchMedia(query);
        media.addEventListener("change", listener);
        return () => media.removeEventListener("change", listener);
      },
      [query],
    ),
    () => matchMedia(query).matches,
    () => false,
  );
}

/** ページが角に置くメニューの開閉。角の箱はページを移っても残るので、リンク以外（戻る、進むなど）で移ったときも閉じる */
export function useCornerMenu() {
  const path = useLocation({ select: (location) => location.pathname });
  const [state, setState] = useState({ open: false, path });
  if (state.path !== path) setState({ open: false, path });
  return [state.open, (open: boolean) => setState({ open, path })] as const;
}
