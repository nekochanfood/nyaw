import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";
import { z } from "zod";

import { DOC_ICON_NAMES } from "@/docs/iconNames";

/**
 * ドキュメント（ルートの docs/<言語>/）の定義。frontmatter と meta.json はビルド時に検査し、
 * 型はこの定義から決まる
 */
export const docs = defineDocs({
  dir: "../../docs",
  docs: {
    // 本文はページを開くときに読み込む
    async: true,
    // 説明は head の description に使い、アイコンは目次に並べるので、省略を認めない
    schema: pageSchema.extend({
      description: z.string().min(1),
      icon: z.enum(DOC_ICON_NAMES),
    }),
  },
  // meta.json は、目次の並びと、カテゴリ（ディレクトリ）の名前、アイコン、開閉の初期状態を持つ
  meta: { schema: metaSchema.extend({ icon: z.enum(DOC_ICON_NAMES).optional() }) },
});

// 検証用の本文は E2E のビルドだけで読む。公開する文書のコレクションには入れない
export const e2eDocs =
  import.meta.env.MODE === "e2e" ? (await import("@/docs/e2eCollection")).fixtures : undefined;

export const getDocEntry = (path: string) => docs.getPage(path) ?? e2eDocs?.getPage(path);
