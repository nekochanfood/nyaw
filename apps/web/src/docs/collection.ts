import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";
import { z } from "zod";

/**
 * ドキュメント（content/docs/<言語>/）の定義。frontmatter と meta.json はビルド時に検査し、
 * 型はこの定義から決まる
 */
export const docs = defineDocs({
  dir: "content/docs",
  docs: {
    // 本文はページを開くときに読み込む
    async: true,
    // 説明は head の description に使うので、省略を認めない
    schema: pageSchema.extend({ description: z.string().min(1) }),
  },
  meta: { schema: metaSchema },
});
