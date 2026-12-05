import { createRouter } from "@tanstack/react-router";
import { routeTree } from "@/routeTree.gen";

export function getRouter() {
  return createRouter({
    routeTree,
    scrollRestoration: true,
    // サイト内のリンクは、乗せる、触れる、フォーカスするのいずれかで、移る先のコードとデータを先に読み込む
    defaultPreload: "intent",
  });
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof getRouter>;
  }
}
