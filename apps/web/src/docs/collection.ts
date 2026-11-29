import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";
import { z } from "zod";

import { DOC_ICON_NAMES } from "@/docs/iconNames";

/**
 * ドキュメント（content/docs/<言語>/）の定義。frontmatter と meta.json はビルド時に検査し、
 * 型はこの定義から決まる
 */
export const docs = defineDocs({
  dir: "content/docs",
  docs: {
    // 本文はページを開くときに読み込む
    async: true,
    // 説明は head の description に使い、アイコンは目次に並べるので、省略を認めない
    schema: pageSchema.extend({
      description: z.string().min(1),
      icon: z.enum(DOC_ICON_NAMES),
    }),
  },
  meta: { schema: metaSchema },
});
