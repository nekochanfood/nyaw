//! アプリの更新。GitHub のリリースから現在より新しいビルドを検出して通知し、既定では自動でダウンロードして適用する。再起動はユーザーの操作を待つ。
//! Linux で適用まで行うのは AppImage だけで、他の配布形式では通知だけを行う（[`notify_only`]）。
//! 新旧はバージョン文字列（CalVer。書式は不定）ではなく、ビルド番号で比較する（`AGENT.md`）。
//! 推奨リリースは設定のチャンネル（`update_channel`。安定版はプレリリースを除外）で決定する。
//! 通信・ダウンロード・インストーラーの起動は `update` サブシステムが行い、このクレートは更新の状態と画面からの操作だけを持つ。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use gpui::App;
use preferences::UpdateChannel;
use ui::PanelControl;

pub use update::{Feed, Installer, Release, start_installer};

// `VERSION`（表示用バージョン。`2026.0.1-beta.1` など）と `BUILD`（ビルド番号 = HEAD までのコミット数）。build.rs が生成する。
include!(concat!(env!("OUT_DIR"), "/version.rs"));

/// 再確認間隔（ダッシュボードが起動時およびこの間隔で確認する）。GitHub の API は認証なしで1時間に60回まで。
pub const RECHECK: Duration = Duration::from_secs(6 * 60 * 60);

/// `releases` のうち `channel` で受け入れるもの（安定版はプレリリースを除外）で、ビルド番号が `build` より大きいもののうち
/// 最新のもの。
pub fn newest(releases: &[Release], build: u32, channel: UpdateChannel) -> Option<Release> {
    releases
        .iter()
        .filter(|r| r.build > build && (channel == UpdateChannel::Nightly || !r.prerelease))
        .max_by_key(|r| r.build)
        .cloned()
}

/// 更新できないビルドで、確認の代わりに表示するエラー。
const UNSUPPORTED: &str = "this build does not support updates (built without the updater feature, or not installed from a release package)";

/// 通知だけを行うビルドで、`--update` の結果として表示するエラー。
const NOTIFY_ONLY: &str = concat!(
    "this package format does not update itself; install the new version from ",
    env!("CARGO_PKG_REPOSITORY"),
    "/releases"
);

/// 実行中のビルドの更新の取得元。`enabled` フィーチャーの無いビルドと、配布物から起動していないビルドは `None` であり、更新を確認しない。
fn installed() -> Option<Feed> {
    cfg!(feature = "enabled").then(Feed::installed).flatten()
}

/// 以前の更新で展開した新しいビルドがあれば起動し、`true` を返す（[`update::redirect`]）。`enabled` フィーチャーの無いビルドは、
/// 自分でビルドしたものの代わりに公式のリリースを起動しないよう、常に自分が起動する。
#[cfg(windows)]
pub fn redirect(build: u32) -> Result<bool, String> {
    if !cfg!(feature = "enabled") {
        // 更新しないビルドも、設定のリセットで再起動する（[`relaunch`]）。
        return update::wait_previous().map(|()| false);
    }
    update::redirect(build)
}

/// 以前のビルドを削除する（[`update::cleanup`]）。
#[cfg(windows)]
pub fn cleanup() {
    if cfg!(feature = "enabled") {
        update::cleanup();
    }
}

/// 更新の状態（GPUI のグローバル）。ダッシュボードのボタンと設定のアップデート画面が同一インスタンスを参照する。
pub struct Updater {
    /// 比較元（現在実行中のビルド）・取得元・ダウンロード先・インストーラーの実行方法。テストが差し替える。
    pub build: u32,
    /// `None` であれば更新を確認しない（[`supported`]）。
    pub feed: Option<Feed>,
    pub dir: PathBuf,
    pub launch: update::Apply,
    pub downloaded: Option<(Installer, PathBuf)>,
    /// 最後に確認したリリース一覧（チャンネル不問）。推奨リリースは [`latest`] が現在のチャンネルで選択するため、
    /// チャンネルを切り替えると再確認なしで即座に反映される。
    pub found: Vec<Release>,
    pub step: Step,
    /// 1回以上確認完了済み。
    pub checked: bool,
    /// 最後のエラー。
    pub error: Option<String>,
    /// 前回インストーラーを起動したが完了しなかった更新の対象ビルド（成功時は次回起動で消える）。
    pub incomplete_attempt: Option<u32>,
    /// ダッシュボードのボタンから設定のアップデート画面を開くよう要求された（設定画面が参照して消費する）。
    pub reveal: bool,
}

impl Default for Updater {
    fn default() -> Self {
        let dir = update::download_dir();
        let incomplete_attempt = update::pending_attempt(&dir, BUILD);
        if let Some(build) = incomplete_attempt {
            logger::warn!(
                "the previous update did not complete",
                build = build,
                current = BUILD
            );
        }
        Self {
            build: BUILD,
            feed: installed(),
            dir,
            launch: update::apply,
            downloaded: None,
            found: Vec::new(),
            step: Step::Idle,
            checked: false,
            error: None,
            incomplete_attempt,
            reveal: false,
        }
    }
}

impl gpui::Global for Updater {}

/// 現在の処理状態。
#[derive(Debug, Clone, Default)]
pub enum Step {
    #[default]
    Idle,
    Checking,
    /// ダウンロード中（ダウンロード済みバイト数。合計は `Installer::size`）。
    Downloading(Arc<AtomicU64>),
    /// ダウンロードしたファイルの適用中。
    Applying,
    Ready(PathBuf),
    Restarting,
}

/// 現在の状態（未初期化であれば既定値）。
pub fn state(cx: &mut App) -> &Updater {
    // 読み取りだけで監視側に変更を通知しない。
    if !cx.has_global::<Updater>() {
        cx.set_global(Updater::default());
    }
    cx.global::<Updater>()
}

/// このビルドが新しいリリースを確認できるか。できなければ、画面は更新の設定と操作を出さない。
pub fn supported(cx: &mut App) -> bool {
    state(cx).feed.is_some()
}

/// 新しいリリースの通知だけを行うビルドか（AppImage 以外の Linux の配布物）。画面は適用の代わりにリリースページを案内する。
pub fn notify_only(cx: &App) -> bool {
    !simulating(cx)
        && cx
            .try_global::<Updater>()
            .and_then(|u| u.feed.as_ref())
            .is_some_and(|feed| !feed.self_updating())
}

/// 現在のチャンネル（設定の `update_channel`）で推奨する新しいリリース（最新版であれば `None`）。
pub fn latest(cx: &App) -> Option<Release> {
    let u = cx.try_global::<Updater>()?;
    if matches!(u.step, Step::Applying | Step::Ready(_) | Step::Restarting) {
        return u.found.first().cloned();
    }
    newest(&u.found, u.build, preferences::get(cx).update_channel)
}

/// 新しいリリースが利用可能か（ダッシュボードのボタン用）。
pub fn available(cx: &App) -> bool {
    latest(cx).is_some()
}

/// 新しいリリースの有無を確認する（別スレッド）。処理中であれば何もしない。
pub fn check_now(cx: &mut App) {
    if simulating(cx) {
        return;
    }
    let u = cx.default_global::<Updater>();
    if !matches!(u.step, Step::Idle) {
        return;
    }
    let Some(feed) = u.feed.clone() else {
        u.error = Some(UNSUPPORTED.into());
        return;
    };
    u.step = Step::Checking;
    u.error = None;
    let (attempt, dir) = (u.incomplete_attempt, u.dir.clone());
    let task = cx.background_executor().spawn(async move {
        let result = update::check(&feed);
        // 完了していない更新の対象が一覧から消えていれば記録も意味を失う。背景で消してから
        // 完了を返し、Idle に戻る前に終わらせる（次の更新の記録と競合させない）。
        let stale = attempt.is_some_and(
            |target| matches!(&result, Ok(found) if !found.iter().any(|r| r.build == target)),
        );
        if stale {
            update::remove_attempt(&dir);
        }
        (result, stale)
    });
    cx.spawn(async move |cx| {
        let (result, stale) = task.await;
        cx.update(|cx| {
            let u = cx.default_global::<Updater>();
            u.step = Step::Idle;
            match result {
                Ok(found) => {
                    u.found = found;
                    u.checked = true;
                    // 前回の更新が完了していない場合、確認できてもその旨をエラーとして残す。
                    if let Some(target) = u.incomplete_attempt {
                        if stale {
                            u.incomplete_attempt = None;
                        } else if u.found.iter().any(|r| r.build == target) {
                            u.error = Some(format!(
                                "the previous update (build {target}) did not complete; retry the update"
                            ));
                        }
                    }
                    let build = u.build;
                    match latest(cx) {
                        Some(r) => logger::info!(
                            "update available",
                            version = r.version,
                            build = r.build,
                            current = build
                        ),
                        None => logger::info!("up to date", build = build),
                    }
                    auto_update(cx);
                }
                Err(e) => {
                    logger::warn!("cannot check for updates", error = e);
                    u.error = Some(e);
                }
            }
        })
    })
    .detach();
}

pub fn auto_update(cx: &mut App) {
    if !preferences::get(cx).auto_download {
        return;
    }
    let Some(release) = latest(cx) else { return };
    if !downloaded(cx) {
        download(cx);
    } else if cx.global::<Updater>().incomplete_attempt != Some(release.build) {
        // 前回中断したビルドは自動で繰り返さず、手動での再試行を待つ。
        install(cx);
    }
}

pub fn downloaded(cx: &App) -> bool {
    latest(cx).is_some_and(|r| {
        cx.global::<Updater>()
            .downloaded
            .as_ref()
            .is_some_and(|(i, _)| i == &r.installer)
    })
}

/// 推奨リリースをダウンロードする。自動と手動の更新はどちらもここを通るため、通知だけを行うビルドはここで止める。
pub fn download(cx: &mut App) {
    if notify_only(cx) {
        return;
    }
    let Some(release) = latest(cx) else { return };
    let u = cx.default_global::<Updater>();
    if !matches!(u.step, Step::Idle) {
        return;
    }
    let progress = Arc::new(AtomicU64::new(0));
    u.step = Step::Downloading(progress.clone());
    if u.incomplete_attempt.is_none() {
        u.error = None;
    }
    if simulating(cx) {
        simulation::download(release.installer, progress, cx);
        return;
    }
    let dir = cx.global::<Updater>().dir.clone();
    let installer = release.installer.clone();
    let task = cx
        .background_executor()
        .spawn(async move { update::download(&release, &dir, &progress) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let u = cx.default_global::<Updater>();
            u.step = Step::Idle;
            match result {
                Ok(path) => {
                    u.downloaded = Some((installer, path));
                    auto_update(cx);
                }
                Err(_) if latest(cx).is_some_and(|r| r.installer != installer) => auto_update(cx),
                Err(e) => cx.global_mut::<Updater>().error = Some(e),
            }
        })
    })
    .detach();
}

pub fn install(cx: &mut App) {
    let Some(release) = latest(cx) else { return };
    if !downloaded(cx) {
        return;
    }
    let u = cx.default_global::<Updater>();
    if !matches!(u.step, Step::Idle) {
        return;
    }
    let Some((_, path)) = u.downloaded.clone() else {
        return;
    };
    let (dir, launch) = (u.dir.clone(), u.launch);
    let found = std::mem::replace(&mut u.found, vec![release.clone()]);
    u.step = Step::Applying;
    u.error = None;
    u.incomplete_attempt = None;
    if simulating(cx) {
        simulation::apply(cx);
        return;
    }
    let task = cx
        .background_executor()
        .spawn(async move { update::install(&path, &release, &dir, launch) });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let u = cx.default_global::<Updater>();
            match result {
                Ok(exe) => {
                    u.step = Step::Ready(exe);
                    ui::notification::update_ready(cx);
                }
                Err(error) => {
                    u.found = found;
                    u.step = Step::Idle;
                    u.error = Some(match error {
                        update::InstallError::Download(e) => {
                            u.downloaded = None;
                            e
                        }
                        update::InstallError::Apply(e) => e,
                    });
                }
            }
        })
    })
    .detach();
}

pub fn ready(cx: &App) -> bool {
    cx.try_global::<Updater>()
        .is_some_and(|u| matches!(u.step, Step::Ready(_)))
}

pub fn request_restart(panel: kernel::PanelId, window: &gpui::Window, cx: &mut App) {
    if !ready(cx) {
        return;
    }
    if simulating(cx) {
        simulation::stop(cx);
    } else {
        after_apps_quit(panel, restart, window, cx);
    }
}

/// `then` を呼ぶ。nyaw の中でアプリが動いていれば、先に `panel` の子のダイアログで確認し、アプリがすべて終了した後に呼ぶ。
pub fn after_apps_quit(
    panel: kernel::PanelId,
    then: fn(&mut App),
    window: &gpui::Window,
    cx: &mut App,
) {
    if ui::apps::running(cx).is_empty() {
        return then(cx);
    }
    let spec = ui::quit_dialog(window, cx, then, |build| {
        ui::PanelSpec::child(panel, true, build)
    });
    cx.default_global::<PanelControl>().spawns.push(spec);
}

fn restart(cx: &mut App) {
    let Step::Ready(exe) = &cx.default_global::<Updater>().step else {
        return;
    };
    let relaunched = relaunch(&exe.clone(), cx);
    let u = cx.default_global::<Updater>();
    match relaunched {
        Ok(()) => u.step = Step::Restarting,
        Err(e) => u.error = Some(e),
    }
}

/// `exe` を現在の起動オプションで起動し、nyaw を終了する。起動したプロセスは、この nyaw の終了を待ってから始まる。
pub fn relaunch(exe: &Path, cx: &mut App) -> Result<(), String> {
    update::restart(exe, std::env::args().skip(1).filter(|a| inherited(a)))?;
    cx.default_global::<PanelControl>().quit = true;
    Ok(())
}

/// 起動オプション `arg` を、再起動した nyaw に引き継ぐか。1回だけの処理の指定（更新、パッケージのインストール、前の再起動で
/// 終了を待った相手）は引き継がない。
fn inherited(arg: &str) -> bool {
    match arg.starts_with('-') {
        true => arg != "--update" && !arg.starts_with("--wait-update="),
        false => !arg.to_ascii_lowercase().ends_with(".nyawplugin"),
    }
}

/// 画面を起動せずに更新する（起動オプション `--update`）。推奨リリースがあればダウンロードして適用し、`relaunch` の引数で
/// 再起動させて、そのリリースを返す。この場合、呼び出し元は直後に終了する。完了まで呼び出し元のスレッドを停止する。
pub fn update_headless(
    channel: UpdateChannel,
    relaunch: Vec<String>,
) -> Result<Option<Release>, String> {
    let feed = installed().ok_or(UNSUPPORTED)?;
    if !feed.self_updating() {
        return Err(NOTIFY_ONLY.into());
    }
    let found = update::check(&feed)?;
    let Some(release) = newest(&found, BUILD, channel) else {
        return Ok(None);
    };
    logger::info!(
        "downloading update",
        version = release.version,
        build = release.build,
        url = release.installer.url
    );
    let path = update::download(&release, &update::download_dir(), &AtomicU64::new(0))?;
    let dir = update::download_dir();
    update::remove_attempt(&dir);
    // 記録できない場合は起動しない（ダウンロードとヘッドレスでも、デスクトップと同じ扱いにする）。
    update::record_attempt(&dir, release.build)
        .map_err(|e| format!("cannot record the update attempt: {e}"))?;
    match update::start_installer(&path, &release.installer, relaunch) {
        Ok(()) => Ok(Some(release)),
        Err(e) => {
            update::remove_attempt(&dir);
            Err(e)
        }
    }
}

/// 設定のアップデート画面を開くよう要求する（ダッシュボードのボタン）。
pub fn reveal(cx: &mut App) {
    cx.default_global::<Updater>().reveal = true;
}

/// 要求があれば消費して `true` を返す（設定画面用）。
pub fn take_reveal(cx: &mut App) -> bool {
    cx.try_global::<Updater>().is_some_and(|u| u.reveal)
        && std::mem::take(&mut cx.global_mut::<Updater>().reveal)
}

mod simulation;
pub use simulation::{simulate, simulating};

#[cfg(test)]
mod tests;
