import type { Icon } from "@phosphor-icons/react";
import { AppWindow } from "@phosphor-icons/react/dist/csr/AppWindow";
import { ArrowsClockwise } from "@phosphor-icons/react/dist/csr/ArrowsClockwise";
import { Bell } from "@phosphor-icons/react/dist/csr/Bell";
import { BookOpen } from "@phosphor-icons/react/dist/csr/BookOpen";
import { Code } from "@phosphor-icons/react/dist/csr/Code";
import { Cursor } from "@phosphor-icons/react/dist/csr/Cursor";
import { DownloadSimple } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { GameController } from "@phosphor-icons/react/dist/csr/GameController";
import { Gear } from "@phosphor-icons/react/dist/csr/Gear";
import { GitPullRequest } from "@phosphor-icons/react/dist/csr/GitPullRequest";
import { Hammer } from "@phosphor-icons/react/dist/csr/Hammer";
import { Keyboard } from "@phosphor-icons/react/dist/csr/Keyboard";
import { Lifebuoy } from "@phosphor-icons/react/dist/csr/Lifebuoy";
import { ListChecks } from "@phosphor-icons/react/dist/csr/ListChecks";
import { Monitor } from "@phosphor-icons/react/dist/csr/Monitor";
import { Newspaper } from "@phosphor-icons/react/dist/csr/Newspaper";
import { Package } from "@phosphor-icons/react/dist/csr/Package";
import { Palette } from "@phosphor-icons/react/dist/csr/Palette";
import { Play } from "@phosphor-icons/react/dist/csr/Play";
import { PuzzlePiece } from "@phosphor-icons/react/dist/csr/PuzzlePiece";
import { Question } from "@phosphor-icons/react/dist/csr/Question";
import { Scales } from "@phosphor-icons/react/dist/csr/Scales";
import { Sparkle } from "@phosphor-icons/react/dist/csr/Sparkle";
import { SquaresFour } from "@phosphor-icons/react/dist/csr/SquaresFour";
import { Users } from "@phosphor-icons/react/dist/csr/Users";
import { VirtualReality } from "@phosphor-icons/react/dist/csr/VirtualReality";
import { Watch } from "@phosphor-icons/react/dist/csr/Watch";

import type { DocIconName } from "@/docs/iconNames";

const ICONS: Record<DocIconName, Icon> = {
  AppWindow,
  ArrowsClockwise,
  Bell,
  BookOpen,
  Code,
  Cursor,
  DownloadSimple,
  GameController,
  Gear,
  GitPullRequest,
  Hammer,
  Keyboard,
  Lifebuoy,
  ListChecks,
  Monitor,
  Newspaper,
  Package,
  Palette,
  Play,
  PuzzlePiece,
  Question,
  Scales,
  Sparkle,
  SquaresFour,
  Users,
  VirtualReality,
  Watch,
};

/** 目次の項目の前に置くアイコン。名前がないか、知らない名前なら置かない */
export function docIcon(name: string | undefined) {
  if (!name || !Object.hasOwn(ICONS, name)) return;
  const PageIcon = ICONS[name as DocIconName];
  return <PageIcon aria-hidden />;
}
