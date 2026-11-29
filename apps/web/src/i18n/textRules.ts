/*
  文言と本文の表記の規則。テスト（locale/ の文言、content/docs/ の本文）が使う
*/

/** 米国式の綴り。英語はイギリス英語で書く */
export const AMERICAN_SPELLING =
  /\b(colors?|favorites?|behaviors?|centers?|minimiz\w*|localiz\w*|analyz\w*|catalog|license|canceled|toward|gray)\b/i;

/** 日本語の文字（ひらがな、カタカナ、漢字） */
const KANA = String.raw`\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Han}`;

/** 和欧文が半角スペースなしで接している */
export const TOUCHING_LATIN = new RegExp(`[${KANA}][A-Za-z]|[A-Za-z][${KANA}]`, "u");

/*
  数を入れる変数も数字とみなす。「Apache-2.0」や「x86_64」のように英字に続く数字は英字の一部として扱う
*/
const NUMBER = String.raw`((?<![A-Za-z\d._\-])\d+|\{(?:n|count|size)\})`;

/** 数字の前後に半角スペースがある */
export const SPACED_NUMBER = new RegExp(`[${KANA}] ${NUMBER}|${NUMBER} [${KANA}]`, "u");
