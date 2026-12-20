import { Dialog } from "@base-ui/react/dialog";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import type { Node } from "fumadocs-core/page-tree";

import { PageList } from "@/docs/DocsNav";
import { useT } from "@/i18n/index";
import { CornerMenu } from "@/layout/CornerMenu";
import { useCornerMenu } from "@/layout/corners";
import { buttonClass } from "@/ui/variants";

/**
 * 狭い画面のページ一覧。左上のメニューの右に並ぶボタンが広がって面になり、左の目次と同じ一覧を出す。スマートフォンでは
 * ぼかしの描画でフレームが落ちるので使わない
 */
export function PageSheet({ nodes, url }: { nodes: Node[]; url: string }) {
  const t = useT("docs");
  const [open, setOpen] = useCornerMenu();
  return (
    <CornerMenu
      corner="top-left"
      index={1}
      open={open}
      setOpen={setOpen}
      blur={false}
      trigger={{
        "aria-label": t("pages"),
        className: buttonClass({ variant: "fixed", size: "iconXl" }),
      }}
      face={<BookOpen aria-hidden weight="bold" className="size-5 md:size-6" />}
      title={t("pages")}
      className="p-2"
    >
      <nav aria-label={t("pages")}>
        <PageList nodes={nodes} url={url} onNavigate={() => setOpen(false)} />
      </nav>
      {/* 面には閉じるボタンを見せないので、読み上げとキーボードのために置く */}
      <Dialog.Close className="sr-only">{t("close_pages")}</Dialog.Close>
    </CornerMenu>
  );
}
