/**
 * Adobe Fonts のキット（ヒラギノ角ゴ ProN、ヘルベチカ LT Pro、Droog）を読み込むスクリプト。キットの ID は環境変数
 * VITE_ADOBE_FONTS_KIT_ID で渡す（ビルド時に埋め込む）。未設定なら読み込まず、typography.css の後ろの書体に落ちる。
 * 日本語の書体は CSS の URL では配信されない（412 になる）ので、JavaScript の埋め込みで読み込む。ページを移るたびに head の
 * スクリプトがまた実行されるので、キットはすでに読み込んでいれば読み込み直さない（読み直すと、移る途中で書体を読み直して
 * 展開し、動きが止まる）
 */
export const adobeFontsScripts = (kitId: string | undefined) =>
  kitId
    ? [
        {
          children: `(function(d){var u="https://use.typekit.net/${kitId}.js";if(d.querySelector('script[src="'+u+'"]'))return;var s=d.createElement("script");s.src=u;s.async=true;s.onload=function(){try{Typekit.load({async:true})}catch(e){}};d.head.appendChild(s)})(document)`,
        },
      ]
    : [];
