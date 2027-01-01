# features

- **層**: 7（開発専用）
- **責務**: ビルドの構成（足す機能、外す機能、同梱するプラグイン）を選ぶコマンド `cargo nyaw`。考え方は [`../../../AGENTS.md`](../../../AGENTS.md) の「リリースに含めない機能」「明示したビルドにだけ含める機能」「同梱するプラグイン」を参照する。

`cargo nyaw` は、続く引数をそのまま cargo に渡す（alias は `apps/nyaw/.cargo/config.toml`）。次の 3 つの引数だけは、cargo に渡す前に置き換える。

## `--features-include="A;B"`

`default` に無いフィーチャーを足す。単独では `--features=A,B` と同じで、`--features-exclude` と一緒に指定すると、残したフィーチャーと合わせて並べる。

- 足したフィーチャーが、`--features-exclude` で外したものを有効にするときは、ビルドせずにエラーにする。
- `--features-exclude` と一緒に指定できるのは、nyaw の `[features]` にある名前だけである。`kernel/desktop-ime` のような依存のフィーチャーは、外したものを有効にしうるので受け付けない。

## `--features-exclude="A;B"`

nyaw の `default` から A と B を外し、`--no-default-features --features=<残り>` に置き換える。

- `;` は、シェルがコマンドの区切りとして読むので、値を引用符で囲む。
- `default` に無い名前を指定したときと、残したフィーチャーが外したものを有効にするときは、ビルドせずにエラーにする。外したはずの機能が、書き間違いで配布物に入らないようにするためである。
- `--features-exclude` と、`--features`・`-F`・`--all-features` は一緒に使えない（エラーにする）。cargo は明示したフィーチャーを `--no-default-features` があっても有効にするので、外したものが戻りうるためである。フィーチャーを足すには `--features-include` を使う。

## `--bundle-plugins="A;B"`

同梱するプラグインのパスを、環境変数 `NYAW_BUNDLED_PLUGINS`（絶対パス、`;` 区切り）で `plugins` のビルドスクリプトに渡す。パスは、コマンドを実行した場所からの相対パスでも書ける。無いフォルダーは、ビルドを始める前にエラーにする。何をプラグインとして集めるかは [`plugins`](../../plugins/AGENTS.md) の「同梱プラグイン」に書く。

`cargo nyaw` の引数書き換えやリリースのフィーチャー指定を変更するときは、先に [nyaw-release-and-feature-gating](../../../../../.agents/skills/nyaw-release-and-feature-gating/SKILL.md) を読む。
