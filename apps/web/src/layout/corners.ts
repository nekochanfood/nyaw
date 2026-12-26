import { useLocation } from "@tanstack/react-router";
import {
  type ReactNode,
  useCallback,
  useLayoutEffect,
  useState,
  useSyncExternalStore,
} from "react";

/**
 * ページが角のボタンの並びに追加するボタン。`pages` は左上のメニューの右（Header）、`outline` は右上の角（OutlineCorner）。
 * 角のコンテナはページの外にあり、ページを遷移しても残るため、増減のアニメーションを出せる。ページ側は要素だけを渡す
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

/** ページが角に配置するメニューの開閉状態。角のコンテナはページを遷移しても残るため、リンク以外（戻る・進むなど）で遷移したときも閉じる */
export function useCornerMenu() {
  const path = useLocation({ select: (location) => location.pathname });
  const [state, setState] = useState({ open: false, path });
  if (state.path !== path) setState({ open: false, path });
  return [state.open, (open: boolean) => setState({ open, path })] as const;
}
