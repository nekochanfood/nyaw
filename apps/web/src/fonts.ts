/**
 * Adobe Fonts のキット（ヒラギノ角ゴ ProN とヘルベチカ LT Pro）を読み込むスクリプト。キットの ID は環境変数
 * VITE_ADOBE_FONTS_KIT_ID で渡す（ビルド時に埋め込む）。未設定なら読み込まず、typography.css の後ろの書体に落ちる。
 * 日本語の書体は CSS の URL では配信されない（412 になる）ので、JavaScript の埋め込みで読み込む
 */
export const adobeFontsScripts = (kitId: string | undefined) =>
  kitId
    ? [
        {
          children: `(function(d){var s=d.createElement("script");s.src="https://use.typekit.net/${kitId}.js";s.async=true;s.onload=function(){try{Typekit.load({async:true})}catch(e){}};d.head.appendChild(s)})(document)`,
        },
      ]
    : [];
