/**
 * Adobe Fonts のキット（Helvetica LT Pro、ヒラギノ角ゴ ProN、Droog）を読み込むスクリプト。キットの ID は環境変数
 * `VITE_ADOBE_FONTS_KIT_ID` で渡す（ビルド時に埋め込む）。未設定なら読み込まず、`typography.css` の後続フォントへフォールバックする。
 * JavaScript の埋め込みで読み込む。ページ遷移のたびに `head` のスクリプトが再実行されるため、
 * キットがすでに読み込まれていれば再読み込みしない（再読み込みすると遷移中にフォントを再適用してアニメーションが止まる）。
 * スクリプトを読み込めなかったときは、フォントを適用できなかった場合の Typekit と同様に `html` へ
 * `wf-inactive` を付与する（E2E テストはこれが付くまで待機する）。
 */
export const adobeFontsScripts = (kitId: string | undefined) =>
  kitId
    ? [
        {
          children: `(function(d){var u="https://use.typekit.net/${kitId}.js";if(d.querySelector('script[src="'+u+'"]'))return;var s=d.createElement("script");s.src=u;s.async=true;s.onload=function(){try{Typekit.load({async:true})}catch(e){}};s.onerror=function(){d.documentElement.classList.add("wf-inactive")};d.head.appendChild(s)})(document)`,
        },
      ]
    : [];
