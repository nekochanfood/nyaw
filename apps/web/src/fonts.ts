/**
 * Adobe Fonts のキット（Helvetica LT Pro、ヒラギノ角ゴ ProN、Droog）を読み込むスクリプト。キットの ID は環境変数
 * VITE_ADOBE_FONTS_KIT_ID で渡す（ビルド時に埋め込む）。未設定なら読み込まず、typography.css の後ろの書体に落ちる。
 * JavaScript の埋め込みで読み込む。ページを移るたびに head の
 * スクリプトがまた実行されるので、キットはすでに読み込んでいれば読み込み直さない（読み直すと、移る途中で書体を読み直して
 * 展開し、動きが止まる）。スクリプトを読み込めなかったときは、書体を当てられなかったときの Typekit と同じく html に
 * `wf-inactive` を付ける（E2E テストは、これが付くまで待つ）
 */
export const adobeFontsScripts = (kitId: string | undefined) =>
  kitId
    ? [
        {
          children: `(function(d){var u="https://use.typekit.net/${kitId}.js";if(d.querySelector('script[src="'+u+'"]'))return;var s=d.createElement("script");s.src=u;s.async=true;s.onload=function(){try{Typekit.load({async:true})}catch(e){}};s.onerror=function(){d.documentElement.classList.add("wf-inactive")};d.head.appendChild(s)})(document)`,
        },
      ]
    : [];
