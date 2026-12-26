# Noto Animated Emoji

Google の [Noto Animated Emoji](https://googlefonts.github.io/noto-emoji-animation/) の全件（879件、2026-12-26 に取得）を、`noto.zip` にまとめたもの。Lottie の検証画面（`src/lottie.rs`）が読む。アプリは通信しない。

- `<コードポイント>.json`: 配布元（`https://fonts.gstatic.com/s/e/notoemoji/latest/<コードポイント>/lottie.json`）から変えていない Lottie。
- `index.tsv`: 配布元の一覧の順に、コードポイントと名前を並べたもの。

`node build.mjs` で、配布元から取得し直して作り直す。

ライセンスは [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)（Copyright Google LLC）。
