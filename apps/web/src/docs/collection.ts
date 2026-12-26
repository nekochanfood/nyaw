import { metaSchema, pageSchema } from "fumadocs-core/source/schema";
import { defineDocs } from "fumadocs-mdx/macro";
import { z } from "zod";

import { DEVICE_VALUES, ENV_AXES, OS_VALUES, RUNTIME_VALUES, WM_VALUES } from "@/docs/docEnv";
import { DOC_ICON_NAMES } from "@/docs/iconNames";

/**
 * ドキュメント（ルートの docs/<言語>/）の定義。frontmatter と meta.json はビルド時に検査し、
 * 型はこの定義から決まる
 */
export const docs = defineDocs({
  dir: "../../docs",
  docs: {
    // ルートの docs/GUIDELINES.md など補助文書を除き、言語ディレクトリーの MDX だけを対象にする
    files: ["**/*.mdx"],
    // 本文はページを開くときに読み込む
    async: true,
    // 説明は head の description に使い、アイコンは目次に並べるので、省略を認めない
    schema: pageSchema.extend({
      description: z.string().min(1),
      icon: z.enum(DOC_ICON_NAMES),
      /** ページ内で違いが出る環境軸（os / wm / runtime / device）。指定した軸だけスイッチャーを表示する */
      env: z.array(z.enum(ENV_AXES)).optional(),
      /** ページが特定の環境だけを対象にするときの、その環境。題名の下に選べないチップで示す */
      target: z
        .object({
          os: z.enum(OS_VALUES).optional(),
          wm: z.enum(WM_VALUES).optional(),
          runtime: z.enum(RUNTIME_VALUES).optional(),
          device: z.enum(DEVICE_VALUES).optional(),
        })
        .optional(),
    }),
  },
  // meta.json は、目次の並びと、カテゴリー（ディレクトリー）の名前、アイコン、開閉の初期状態を持つ
  meta: { schema: metaSchema.extend({ icon: z.enum(DOC_ICON_NAMES).optional() }) },
});

// 検証用の本文は E2E のビルドだけで読む。公開する文書のコレクションには入れない
export const e2eDocs =
  import.meta.env.MODE === "e2e" ? (await import("@/docs/e2eCollection")).fixtures : undefined;

export const getDocEntry = (path: string) => docs.getPage(path) ?? e2eDocs?.getPage(path);
