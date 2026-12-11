import { Dialog } from "@base-ui/react/dialog";
import { ListBullets } from "@phosphor-icons/react/dist/csr/ListBullets";
import { X } from "@phosphor-icons/react/dist/csr/X";
import type { Node } from "fumadocs-core/page-tree";
import { useState } from "react";

import { PageList } from "@/docs/DocsNav";
import { useT } from "@/i18n/index";
import { slideFrom, usePopupPresence } from "@/ui/usePopupPresence";
import { buttonClass, textIconClass } from "@/ui/variants";

/** パネルは左から滑り込み、背景はその場で現れる */
const PANEL = slideFrom("right", 48, "slow", "normal");
const BACKDROP = slideFrom("bottom", 0, "slow", "normal");

/**
 * 狭い画面のページ一覧。左端に帯の色の面を出し、中のカードに左の目次と同じ一覧を置く。角は帯の内側と
 * 同心にする。背景は影の色を重ねて暗くする。スマートフォンではぼかし（背景のぼかし、ぼかした影）の描画で
 * フレームが落ちるので使わない。背景とパネルは will-change で別の層にし、開閉の間に描き直さない
 */
export function PageSheet({ nodes, url }: { nodes: Node[]; url: string }) {
  const t = useT("docs");
  const [open, setOpen] = useState(false);
  const panel = usePopupPresence<HTMLDivElement>(open, PANEL);
  const backdrop = usePopupPresence<HTMLDivElement>(open, BACKDROP);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger
        className={buttonClass({ variant: "onFrame", size: "md", className: "px-2.5!" })}
      >
        <span className="inline-flex items-baseline gap-2">
          <ListBullets aria-hidden size={20} className={textIconClass} />
          {t("pages")}
        </span>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Backdrop
          ref={backdrop}
          className="fixed inset-0 z-(--layer-menu) bg-(--popup-shadow) will-change-[opacity]"
        />
        <Dialog.Popup
          ref={panel}
          // タップやクリックで開いたときに、最初の項目にフォーカスの枠を出さない。キーボードのときだけ中へ移す
          initialFocus={(type) => type === "keyboard"}
          className="fixed inset-y-(--frame-gutter) left-(--frame-gutter) z-(--layer-menu) flex w-[min(20rem,calc(100vw-4rem))] flex-col gap-2 rounded-(--frame-radius) border border-frame-line bg-frame p-2 outline-none will-change-[transform,opacity]"
        >
          <div className="flex items-center justify-between ps-4">
            <Dialog.Title className="text-sm font-bold">{t("pages")}</Dialog.Title>
            <Dialog.Close
              aria-label={t("close_pages")}
              className={buttonClass({ variant: "onFrame" })}
            >
              <X aria-hidden size={20} weight="bold" />
            </Dialog.Close>
          </div>
          <nav
            aria-label={t("pages")}
            data-own-scroll
            className="min-h-0 flex-1 overflow-y-auto overscroll-contain rounded-[calc(var(--frame-radius)-0.5rem)] bg-card p-2"
          >
            <PageList nodes={nodes} url={url} onNavigate={() => setOpen(false)} />
          </nav>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
