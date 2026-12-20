# features

- **層**: 7（開発専用）
- **責務**: ビルドから外す機能を選ぶコマンド `cargo nyaw`。機能の足し方と外し方は [`../../../AGENT.md`](../../../AGENT.md) の「リリースに含めない機能」を参照する。

`cargo nyaw` は、続く引数をそのまま cargo に渡す（alias は `apps/nyaw/.cargo/config.toml`）。`--features-exclude="A;B"` があるときだけ、nyaw の `default` から A と B を外し、`--no-default-features --features=<残り>` に置き換える。

- `;` は、シェルがコマンドの区切りとして読むので、値を引用符で囲む。
- `default` に無い名前を指定したときと、残したフィーチャーが外したものを有効にするときは、ビルドせずにエラーにする。外したはずの機能が、書き間違いで配布物に入らないようにするためである。
- `--features-exclude` と、`--features`・`-F`・`--all-features` は一緒に使えない（エラーにする）。cargo は明示したフィーチャーを `--no-default-features` があっても有効にするので、外したものが戻りうるためである。
