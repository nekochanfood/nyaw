import type { Icon } from "@phosphor-icons/react";
import { ArrowsClockwise } from "@phosphor-icons/react/dist/csr/ArrowsClockwise";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { Code } from "@phosphor-icons/react/dist/csr/Code";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { GitPullRequest } from "@phosphor-icons/react/dist/csr/GitPullRequest";
import { Hammer } from "@phosphor-icons/react/dist/csr/Hammer";
import { Lifebuoy } from "@phosphor-icons/react/dist/csr/Lifebuoy";
import { ListChecks } from "@phosphor-icons/react/dist/csr/ListChecks";
import { Package } from "@phosphor-icons/react/dist/csr/Package";
import { Play } from "@phosphor-icons/react/dist/csr/Play";
import { PuzzlePiece } from "@phosphor-icons/react/dist/csr/PuzzlePiece";
import { Scales } from "@phosphor-icons/react/dist/csr/Scales";
import { Users } from "@phosphor-icons/react/dist/csr/Users";
import { VirtualReality } from "@phosphor-icons/react/dist/csr/VirtualReality";

import type { DocIconName } from "@/docs/iconNames";

const ICONS: Record<DocIconName, Icon> = {
  ArrowsClockwise,
  BookOpen,
  Code,
  DownloadSimple,
  GitPullRequest,
  Hammer,
  Lifebuoy,
  ListChecks,
  Package,
  Play,
  PuzzlePiece,
  Scales,
  Users,
  VirtualReality,
};

/** 目次の項目の前に置くアイコン。名前がないか、知らない名前なら置かない */
export function docIcon(name: string | undefined) {
  if (!name || !Object.hasOwn(ICONS, name)) return;
  const PageIcon = ICONS[name as DocIconName];
  return <PageIcon aria-hidden />;
}
