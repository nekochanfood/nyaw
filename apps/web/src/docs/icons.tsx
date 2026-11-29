import type { Icon } from "@phosphor-icons/react";
import { ArrowsClockwise } from "@phosphor-icons/react/dist/csr/ArrowsClockwise";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { Code } from "@phosphor-icons/react/dist/csr/Code";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { Hammer } from "@phosphor-icons/react/dist/csr/Hammer";
import { RocketLaunch } from "@phosphor-icons/react/dist/csr/RocketLaunch";

import type { DocIconName } from "@/docs/iconNames";

const ICONS: Record<DocIconName, Icon> = {
  ArrowsClockwise,
  BookOpen,
  Code,
  DownloadSimple,
  Hammer,
  RocketLaunch,
};

/** 目次の項目の前に置くアイコン。名前がないか、知らない名前なら置かない */
export function docIcon(name: string | undefined) {
  if (!name || !Object.hasOwn(ICONS, name)) return;
  const PageIcon = ICONS[name as DocIconName];
  return <PageIcon aria-hidden />;
}
