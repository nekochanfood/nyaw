//! 起動処理: アプリを名乗り、VR ランタイムに接続して、フレームループにアプリの動作と最初のパネルを渡す。
//!
//! 引数で `--novr`、`--openxr`、`--openvr` を指定できる。指定がなければ VR ランタイムを探し、見つからなければ
//! デスクトップのエミュレーター（novr）で起動する。

use std::process::ExitCode;

use appinfo::AppInfo;
use kernel::{Kernel, config::Config, subsystems::os};
use logger::{Level, Logger, StderrSink};

/// アプリの識別情報。保存先やランタイムへの登録に使うため、自分のアプリの値に置き換える。
const APP: AppInfo = AppInfo {
    name: "starter",
    id: "starter",
    key: "example.starter",
    bus: "example.Starter",
    version: env!("CARGO_PKG_VERSION"),
    repository: None,
};

fn main() -> ExitCode {
    // ほかの処理より先に指定する。
    os::set_app(APP);
    logger::init(Logger::new(Level::Info).sink(StderrSink)).expect("first thing in main");
    let requested = std::env::args().nth(1);
    let mut kernel = match Kernel::boot(requested.as_deref(), Config::default(), true) {
        Ok(kernel) => kernel,
        Err(e) => {
            logger::error!("cannot start the VR runtime", error = ?e);
            return ExitCode::FAILURE;
        }
    };
    let devices = kernel.subsystems.backend.device_names();
    diagnostics::log(
        &format!("v{}", env!("CARGO_PKG_VERSION")),
        None,
        Some(kernel.runtime()),
        &devices,
        Some(&kernel.subsystems.audio),
    );
    panels::run_shell(
        starter::Starter,
        kernel,
        vec![starter::spec()],
        None,
        panels::Hooks::default(),
    );
    ExitCode::SUCCESS
}
