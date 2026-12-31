//! ブートローダー: ロガーを構成し、カーネルを初期化して、メインスレッドと表示する画面（`wrist`・`beam`）を UI 層に引き渡す。それ以外の責務は持たない。
// リリースビルドではコンソールウィンドウを非表示にする（ログは `--console` で端末または新規コンソールに出力する）。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use kernel::{Kernel, Setting, config, subsystems::os};
use logger::{Level, Logger, StderrSink};
use preferences::Preferences;

fn main() -> ExitCode {
    // 保存先やランタイムへの登録に使うため、ほかの処理より先に指定する。
    os::set_app(identity::NYAW);
    #[cfg(windows)]
    match updater::redirect(updater::BUILD) {
        Ok(true) => return ExitCode::SUCCESS,
        Ok(false) => {}
        Err(e) => {
            os::error_dialog(identity::NYAW.name, &e);
            return ExitCode::FAILURE;
        }
    }
    // 設定から、管理者として再起動されたとき。登録だけをして終わる。
    let args: Vec<String> = std::env::args().skip(1).collect();
    match kernel::subsystems::ime::desktop::run_registration(&args) {
        Some(true) => return ExitCode::SUCCESS,
        Some(false) => return ExitCode::FAILURE,
        None => {}
    }
    // ロガーの初期化に先立ち出力先を確保する（事前に確保しないと初期ログが失われる）。
    if std::env::args().any(|a| a == "--console") {
        os::attach_console();
    }
    // 動いている間はロックを持つ（パッケージを開いたときに、動いている nyaw があるかを知るため）。パッケージを写すだけの
    // 起動（動いている nyaw があるとき）は、ログのファイルを開かない（動いている nyaw のログを入れ替えないため）。
    let instance = os::data_dir().and_then(|d| os::hold_instance(&d.join("instance.lock")).ok());
    let opens_package = std::env::args().skip(1).any(|a| is_package_arg(&a));
    let copy_only = opens_package && matches!(instance, Some(None));
    // 設定の「すべてのデータをリセット」で再起動したとき。
    let reset = (!opens_package)
        .then(|| settings::reset::erase_if_requested(matches!(instance, Some(Some(_)))))
        .flatten();
    let config = config::load();
    init_logger(
        config.as_ref().ok().and_then(|c| c.logger.level.clone()),
        !copy_only,
    );
    let config = config.unwrap_or_else(|e| {
        logger::warn!("failed to read config file, starting with defaults", path = ?config::path(), error = e);
        config::Config::default()
    });
    match reset {
        Some(Ok(())) => logger::info!("all data was reset"),
        Some(Err(e)) => {
            logger::error!("cannot reset all data", error = e);
            let message = format!("データをリセットできませんでした\n{e}");
            os::error_dialog(identity::NYAW.name, &message);
        }
        None => {}
    }
    let args = Args::parse(std::env::args().skip(1));
    // 昇格した権限では、プラグインを動かさない（サンドボックスの外に出る欠陥があったときに、管理者の権限まで渡さない）。
    if !args.force_plugins && os::elevated() {
        logger::warn!("running with elevated privileges, plugins are frozen");
        plugins::freeze();
    }
    if !args.packages.is_empty() {
        if plugins::frozen() {
            os::error_dialog(
                identity::NYAW.name,
                "管理者権限で起動しているため、プラグインをインストールできません。通常の権限で開き直してください",
            );
        } else {
            install_packages(&args.packages);
        }
        // 動いている nyaw があれば、そのウォッチャーが一覧に出すので、画面は起動しない（更新や SteamVR の自動起動の切り替えも
        // 要求されていれば、それに進む）。
        if copy_only && !args.update && args.steamvr_autostart.is_none() {
            return ExitCode::SUCCESS;
        }
    }
    if args.update {
        // 更新だけの起動でも環境は記録する（ランタイムとデバイスは無い）。
        log_diagnostics(None, &kernel::vr::DeviceNames::default(), None);
        return update(Preferences::load(&config.app).update_channel);
    }
    // ランタイムはコマンドラインでのみ指定する（novr は明示的な指定を必要とするため、設定ファイルには置かない）。
    let requested = args.runtime;
    kernel::vr::set_openxr_mode(args.openxr_mode.unwrap_or_default());
    let language = preferences::startup_language(&config.app);
    // リリースビルドでは VR ランタイムが見つからなくても自動的に novr へフォールバックせず、ダイアログで選ばれたときだけ novr で起動する。
    let fallback = cfg!(debug_assertions);
    let mut booted = Kernel::boot(requested.as_deref(), config.clone(), fallback);
    // SteamVR の自動起動の切り替えには SteamVR が必要なので、novr での起動は勧めない。
    if booted.is_err() && no_runtime_dialog(language, args.steamvr_autostart.is_none()) {
        logger::info!("starting novr, chosen in the dialog");
        booted = Kernel::boot(Some("novr"), config, false);
    }
    let Ok(mut kernel) = booted else {
        log_diagnostics(None, &kernel::vr::DeviceNames::default(), None);
        return ExitCode::FAILURE;
    };
    let devices = kernel.subsystems.backend.device_names();
    log_diagnostics(
        Some(kernel.runtime()),
        &devices,
        Some(&kernel.subsystems.audio),
    );
    if let Some(on) = args.steamvr_autostart {
        return steamvr_autostart(kernel, on);
    }
    #[cfg(windows)]
    updater::cleanup();
    plugins::set_dev_dirs(args.plugins.clone());
    let saved = Preferences::load(kernel.app_config());
    // ダッシュボードのデバッグボタンで開く画面は Testing、設定ボタンで開く画面は Testing の設定画面（内容はプレースホルダー）。
    let mut panels = vec![app_shell::spec(
        &kernel.settings(),
        &saved,
        |from, opened| {
            // リリースではデバッグのボタンが出ない。画面のコードも配布物に入れない。
            if !cfg!(debug_assertions) {
                unreachable!("the debug button is hidden in release builds");
            }
            testing::spec(from, move |id, cx| {
                // デバッグ画面経由でセットアップウィザードの再実行を可能にする。
                cx.set_global(testing::SetupWizardSpawn(setup::spawn_spec));
                opened(id, cx)
            })
        },
        |from, opened| settings::spec(from, opened),
    )];
    // novr もコントローラーをエミュレートするため、すべてのランタイムでレーザーを登録する（novr のレーザーは視線と重なり視認できない）。
    panels.extend(beam::specs());
    // 初回起動時（セットアップ未完了）はセットアップウィザードを表示する。
    if !saved.setup_done {
        panels.push(setup::spec());
    }
    let profiler = args.profile.map(start_profiler);
    ui::run(kernel, panels, profiler);
    ExitCode::SUCCESS
}

/// VR ランタイムに接続できなかったことをダイアログで伝える（コンソールが無くても見えるように）。`offer_novr` なら、
/// novr（画面では「VR なしモード」）で起動するボタンも出し、押されたら `true` を返す。
fn no_runtime_dialog(language: i18n::Lang, offer_novr: bool) -> bool {
    let heading = i18n::translate(language, "startup.no_runtime");
    if !offer_novr {
        os::error_dialog(identity::NYAW.name, &heading);
        return false;
    }
    os::error_dialog_with_action(
        identity::NYAW.name,
        &heading,
        &i18n::translate(language, "startup.no_runtime_help"),
        &i18n::translate(language, "startup.start_without_vr"),
        &i18n::translate(language, "common.close"),
    )
}

/// 引数 `a` がプラグインのパッケージのパスか（ファイルの関連付けで渡される）。
fn is_package_arg(a: &str) -> bool {
    !a.starts_with('-') && plugins::is_package(std::path::Path::new(a))
}

/// パッケージ（`.nyawplugin`。ファイルの関連付けで開かれたもの）を検査して、インストール先に写す。一覧に出すのは
/// プラグインのウォッチャー（動いている nyaw があればその nyaw、無ければこれから起動する nyaw）。有効にするのはユーザー。
fn install_packages(packages: &[PathBuf]) {
    let Some(root) = plugins::installed_dir() else {
        os::error_dialog(
            identity::NYAW.name,
            "プラグインのインストール先が分かりませんでした",
        );
        return;
    };
    for package in packages {
        match plugins::install(package, &root) {
            Ok(to) => logger::info!(
                "plugin package installed",
                from = package.display(),
                to = to.display()
            ),
            Err(e) => {
                logger::warn!(
                    "cannot install the plugin package",
                    path = package.display(),
                    error = e
                );
                let name = package.file_name().unwrap_or_default().to_string_lossy();
                let message = format!("プラグインをインストールできませんでした（{name}）\n{e}");
                os::error_dialog(identity::NYAW.name, &message);
            }
        }
    }
}

/// 起動時の診断情報（バージョン・配布形式・環境・ランタイム・デバイス）を1つのブロックとして記録する。
/// バージョンはリリース時の表示形（`updater::VERSION`）を使い、`v` を付ける。
fn log_diagnostics(
    runtime: Option<kernel::vr::Runtime>,
    devices: &kernel::vr::DeviceNames,
    audio: Option<&kernel::subsystems::audio::Engine>,
) {
    diagnostics::log(
        &format!("v{}", updater::VERSION),
        Some(updater::BUILD),
        runtime,
        devices,
        audio,
    );
}

/// `--update`: 画面を起動せずに更新する。適用した場合は、`--update` とパッケージ（もうインストールしたので、更新の間に
/// 入れた新しいバージョンを古いバージョンで置き換えないよう）を除いた引数で、更新後のバージョンが起動する。
fn update(channel: preferences::UpdateChannel) -> ExitCode {
    let relaunch = std::env::args()
        .skip(1)
        .filter(|a| a != "--update" && !is_package_arg(a))
        .collect();
    match updater::update_headless(channel, relaunch) {
        Ok(Some(release)) => {
            logger::info!(
                "update applied, restarting",
                version = release.version,
                build = release.build
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            logger::info!("up to date");
            ExitCode::SUCCESS
        }
        Err(e) => {
            logger::error!("cannot update", error = e);
            ExitCode::FAILURE
        }
    }
}

/// `--steamvr-autostart=on|off`: 画面を起動せずに、SteamVR の起動と同時に nyaw を起動する設定を切り替える。
/// 実行中の SteamVR が必要。
fn steamvr_autostart(mut kernel: Kernel, on: bool) -> ExitCode {
    kernel.set(Setting::AutoLaunch(on));
    match kernel.settings().auto_launch {
        Some(now) if now == on => {
            logger::info!("SteamVR auto launch changed", enabled = on);
            ExitCode::SUCCESS
        }
        now => {
            logger::error!("cannot change SteamVR auto launch", current = ?now);
            ExitCode::FAILURE
        }
    }
}

/// 昇格した権限で起動しても、プラグインを動かす引数。
const FORCE_PLUGINS: &str = "--enable-plugins-if-you-know-what-youre-doing";

#[derive(Debug, Default, PartialEq)]
struct Args {
    /// `--novr` / `--openxr` / `--openvr`（`--profile` 以外の最初の引数）。
    runtime: Option<String>,
    /// `--openxr-standalone` / `--openxr-overlay`: OpenXR のセッションの種類（既定は主アプリの有無で自動判定）。
    openxr_mode: Option<kernel::vr::OpenXrMode>,
    /// `--update`: 画面を起動せずに更新する。
    update: bool,
    /// `--steamvr-autostart=on|off`: SteamVR の自動起動を切り替える。
    steamvr_autostart: Option<bool>,
    /// `--profile` で `Some(None)`（既定のダンプ先）、`--profile=PATH` で `Some(Some(PATH))`。
    profile: Option<Option<PathBuf>>,
    /// `--plugins=DIR`（複数可）: 下の各フォルダーをプラグインとして読み込み、変更を見張る（開発用）。
    plugins: Vec<PathBuf>,
    /// [`FORCE_PLUGINS`]: 昇格した権限で起動しても、プラグインを動かす。
    force_plugins: bool,
    /// プラグインのパッケージ（`.nyawplugin`。ファイルの関連付けで渡される）。
    packages: Vec<PathBuf>,
}

impl Args {
    fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut out = Self::default();
        for a in args {
            // main の先頭で処理済み
            if a == "--console" || a.starts_with("--wait-update=") {
                continue;
            }
            if let Some(mode) = match a.as_str() {
                "--openxr-standalone" => Some(kernel::vr::OpenXrMode::Standalone),
                "--openxr-overlay" => Some(kernel::vr::OpenXrMode::Overlay),
                _ => None,
            } {
                out.openxr_mode = Some(mode);
                out.runtime.get_or_insert_with(|| "--openxr".into());
                continue;
            }
            if a == "--update" {
                out.update = true;
                continue;
            }
            if a == FORCE_PLUGINS {
                out.force_plugins = true;
                continue;
            }
            if is_package_arg(&a) {
                out.packages.push(PathBuf::from(a));
                continue;
            }
            if let Some(dir) = a.strip_prefix("--plugins=") {
                out.plugins.push(PathBuf::from(dir));
                continue;
            }
            if let Some(value @ ("on" | "off")) = a.strip_prefix("--steamvr-autostart=") {
                out.steamvr_autostart = Some(value == "on");
                continue;
            }
            match a.strip_prefix("--profile") {
                Some("") => out.profile = Some(None),
                Some(rest) if rest.starts_with('=') => {
                    out.profile = Some(Some(PathBuf::from(&rest[1..])))
                }
                _ if out.runtime.is_none() => out.runtime = Some(a),
                _ => logger::warn!("ignoring unknown argument", arg = a),
            }
        }
        out
    }
}

/// プロファイラーを初期化する。出力先の既定は `os::log_dir()/profile.csv`（前回分は `profile-prev.csv`）。
/// ファイルの作成に失敗しても計測と表示は行う。
fn start_profiler(path: Option<PathBuf>) -> profiler::Profiler {
    let path = path.or_else(|| os::log_dir().map(|d| d.join("profile.csv")));
    let out = path.as_ref().and_then(|p| match logger::create_rotated(p) {
        Ok(f) => Some(Box::new(BufWriter::new(f)) as Box<dyn Write>),
        Err(e) => {
            logger::warn!(
                "failed to create profile dump file",
                path = p.display(),
                error = e
            );
            None
        }
    });
    if let (Some(p), Some(_)) = (&path, &out) {
        logger::info!("dumping profile to CSV", path = p.display());
    }
    profiler::Profiler::new(out).unwrap_or_else(|e| {
        logger::warn!("failed to write profile CSV, display only", error = e);
        profiler::Profiler::new(None).expect("cannot fail without an output")
    })
}

/// 標準エラー出力と `os::log_dir()/nyaw.log` に出力するロガーを初期化する。レベルの優先順位は `NYAW_LOG` > 設定ファイルの `logger.level`（既定 info）。
/// `to_file` が `false` なら、ログのファイルには書かない（標準エラーだけ）。
fn init_logger(from_config: Option<String>, to_file: bool) {
    let requested = std::env::var("NYAW_LOG")
        .ok()
        .filter(|value| !value.is_empty())
        .or(from_config);
    let level = requested.as_deref().and_then(|s| s.parse().ok());
    let path = os::log_dir()
        .filter(|_| to_file)
        .map(|d| d.join("nyaw.log"));
    let file = path.as_ref().map(logger::FileSink::create);

    let mut logger = Logger::new(level.unwrap_or(Level::Info)).sink(StderrSink);
    let mut file_error = None;
    match file {
        Some(Ok(sink)) => logger = logger.sink(sink),
        Some(Err(e)) => file_error = Some(e),
        None => {}
    }
    logger::init(logger).expect("logger is initialized once, first thing in main");

    // パニックもロガー経由で記録する（ファイルにも出力される）
    std::panic::set_hook(Box::new(|info| {
        logger::error!("panic", info = info);
        logger::global().flush();
    }));

    if let (Some(raw), None) = (&requested, level) {
        logger::warn!("unrecognized log level, using info", value = raw);
    }
    match (path, file_error) {
        (Some(p), None) => logger::debug!("also logging to file", path = p.display()),
        (Some(p), Some(e)) => logger::warn!(
            "failed to open log file, using stderr only",
            path = p.display(),
            error = e
        ),
        (None, _) if to_file => logger::warn!("no log file location, using stderr only"),
        (None, _) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Args {
        Args::parse(args.iter().map(|s| s.to_string()))
    }

    /// 関連付けで渡されたパッケージは、ランタイムの指定と取り違えない。
    #[test]
    fn package_paths_are_not_a_runtime() {
        assert_eq!(
            parse(&["C:\\Downloads\\clock.NyawPlugin", "--novr"]),
            Args {
                runtime: Some("--novr".into()),
                packages: vec![PathBuf::from("C:\\Downloads\\clock.NyawPlugin")],
                ..Args::default()
            }
        );
    }

    /// 昇格していてもプラグインを動かす引数は、全体が一致したときだけ受け付け、ランタイムの指定と取り違えない。
    #[test]
    fn plugins_are_forced_only_by_the_exact_flag() {
        let flag = "--enable-plugins-if-you-know-what-youre-doing";
        assert_eq!(
            parse(&[flag, "--novr"]),
            Args {
                runtime: Some("--novr".into()),
                force_plugins: true,
                ..Args::default()
            }
        );
        assert!(!parse(&["--enable-plugins"]).force_plugins);
    }

    #[test]
    fn profile_flag_is_off_by_default_and_independent_of_runtime() {
        assert_eq!(parse(&[]), Args::default());
        assert_eq!(
            parse(&["--novr"]),
            Args {
                runtime: Some("--novr".into()),
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--update", "--novr"]),
            Args {
                runtime: Some("--novr".into()),
                update: true,
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--profile", "--openxr"]),
            Args {
                runtime: Some("--openxr".into()),
                profile: Some(None),
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--openvr", "--profile=out/p.csv"]),
            Args {
                runtime: Some("--openvr".into()),
                profile: Some(Some(PathBuf::from("out/p.csv"))),
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--openxr-standalone"]),
            Args {
                runtime: Some("--openxr".into()),
                openxr_mode: Some(kernel::vr::OpenXrMode::Standalone),
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--openxr-overlay"]),
            Args {
                runtime: Some("--openxr".into()),
                openxr_mode: Some(kernel::vr::OpenXrMode::Overlay),
                ..Args::default()
            }
        );
        // 指定がなければ自動（`None`）。
        assert_eq!(parse(&["--openxr"]).openxr_mode, None);
        assert_eq!(parse(&["--console"]), Args::default());
        // 再起動したときに付く、終了を待つ相手の指定（`update::restart`）は、ランタイムの指定と取り違えない。
        assert_eq!(parse(&["--wait-update=12"]), Args::default());
        assert_eq!(
            parse(&["--steamvr-autostart=off", "--openvr"]),
            Args {
                runtime: Some("--openvr".into()),
                steamvr_autostart: Some(false),
                ..Args::default()
            }
        );
        assert_eq!(
            parse(&["--plugins=a", "--novr", "--plugins=b/c"]),
            Args {
                runtime: Some("--novr".into()),
                plugins: vec![PathBuf::from("a"), PathBuf::from("b/c")],
                ..Args::default()
            }
        );
    }
}
