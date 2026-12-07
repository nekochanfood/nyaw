//! nyaw の E2E テストで使う実ランタイムを導入するコマンド（`cargo runtimes`。使い方は `testkit::cli`）。

use std::process::ExitCode;

fn main() -> ExitCode {
    // 導入先はアプリのデータの保存先にする。
    kernel::subsystems::os::set_app(identity::NYAW);
    testkit::cli::main()
}
