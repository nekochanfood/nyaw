# コントリビューション

[← ドキュメントの目次](README.md)

## 質問と要望

質問、不具合の報告、機能の要望は、[Issues](https://github.com/nekochanfood/nyaw/issues) で受け付けています。

## Pull Request

変更を提案する場合は、Pull Request を作成する前に Issue で相談してください。Pull Request を作成するときは、次の条件を満たしてください。

-   コミットメッセージは [Conventional Commits](https://www.conventionalcommits.org/ja/v1.0.0/) の形式にしてください。
-   CI の検査をすべて成功させてください。

詳しくは[開発規約と行動規範](../CODE_OF_CONDUCT.md)を参照してください。

ビルドと起動の手順は、[ビルドと起動](development/build.md)を参照してください。

## 不具合の報告

不具合を報告するときは、次のログファイルの該当箇所を添付してください。

| OS | ログファイル |
| --- | --- |
| Windows | `%LOCALAPPDATA%\nyaw\logs\nyaw.log` |
| Linux | `~/.local/state/nyaw/logs/nyaw.log`（`XDG_STATE_HOME` を設定している場合は `$XDG_STATE_HOME/nyaw/logs/nyaw.log`） |

ログは起動のたびに作り直されます。直前の起動のログは、同じ場所の `nyaw-prev.log` に残ります。
