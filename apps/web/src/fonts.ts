/**
 * Adobe Fonts のキット（ヒラギノ角ゴ ProN とヘルベチカ LT Pro）の CSS。キットの ID は環境変数 VITE_ADOBE_FONTS_KIT_ID で
 * 渡す（ビルド時に埋め込む）。未設定なら読み込まず、typography.css の後ろの書体に落ちる
 */
export const adobeFontsLinks = (kitId: string | undefined) =>
  kitId ? [{ rel: "stylesheet", href: `https://use.typekit.net/${kitId}.css` }] : [];
