//! アプリの更新。GitHub のリリースから現在より新しいビルドを検出して通知し、ユーザーが選択するとダウンロードしてインストールする
//! （自動インストールは行わない）。新旧はバージョン文字列（CalVer。書式は不定）ではなく、ビルド番号で比較する（`AGENT.md`）。
//! 推奨リリースは設定のチャンネル（`update_channel`。安定版はプレリリースを除外）で決定する。
//! 通信・ダウンロード・インストーラーの起動は `update` サブシステムが行い、このクレートは更新の状態と画面からの操作だけを持つ。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use gpui::App;
use kernel::subsystems::update;
use preferences::UpdateChannel;
use ui::PanelControl;

pub use update::{Feed, Installer, Release, start_installer};

// `VERSION`（表示用バージョン。`2026.0.1-beta.1` など）と `BUILD`（ビルド番号 = HEAD までのコミット数）。build.rs が生成する。
include!(concat!(env!("OUT_DIR"), "/version.rs"));

/// 再確認間隔（ダッシュボードが起動時およびこの間隔で確認する）。GitHub の API は認証なしで 1 時間に 60 回まで。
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

/// 配布物から起動していないビルドで、確認の代わりに表示するエラー。
const NOT_PACKAGED: &str = "this build was not installed from a release package";

/// 更新の状態（GPUI のグローバル）。ダッシュボードのボタンと設定のアップデート画面が同一インスタンスを参照する。
pub struct Updater {
    /// 比較元（現在実行中のビルド）・取得元・ダウンロード先・インストーラーの実行方法。テストが差し替える。
    pub build: u32,
    /// `None` であれば更新を確認しない（配布物から起動していないビルド）。
    pub feed: Option<Feed>,
    pub dir: PathBuf,
    pub launch: fn(&Path, &Installer) -> Result<(), String>,
    /// 最後に確認したリリース一覧（チャンネル不問）。推奨リリースは [`latest`] が現在のチャンネルで選択するため、
    /// チャンネルを切り替えると再確認なしで即座に反映される。
    pub found: Vec<Release>,
    pub step: Step,
    /// 1 回以上確認完了済み。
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
            feed: Feed::installed(),
            dir,
            launch: update::run_installer,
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
    /// ダウンロードしたファイルの適用中。Linux のパッケージは、認証とインストールの完了を待つ。
    Applying,
    /// 適用済み（アプリは直後に終了し、更新後の版が起動する）。
    Installing,
}

/// 現在の状態（未初期化であれば既定値）。
pub fn state(cx: &mut App) -> &Updater {
    // 読み取りだけで監視側に変更を通知しない。
    if !cx.has_global::<Updater>() {
        cx.set_global(Updater::default());
    }
    cx.global::<Updater>()
}

/// 現在のチャンネル（設定の `update_channel`）で推奨する新しいリリース（最新版であれば `None`）。
pub fn latest(cx: &App) -> Option<Release> {
    let u = cx.try_global::<Updater>()?;
    newest(&u.found, u.build, preferences::get(cx).update_channel)
}

/// 新しいリリースが利用可能か（ダッシュボードのボタン用）。
pub fn available(cx: &App) -> bool {
    latest(cx).is_some()
}

/// 新しいリリースの有無を確認する（別スレッド）。処理中であれば何もしない。
pub fn check_now(cx: &mut App) {
    let u = cx.default_global::<Updater>();
    if !matches!(u.step, Step::Idle) {
        return;
    }
    let Some(feed) = u.feed.clone() else {
        u.error = Some(NOT_PACKAGED.into());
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

/// 検出済みリリースをダウンロードし、インストーラーを実行してアプリを終了する（インストーラーがファイルを入れ替えて再起動する）。
/// ユーザーの操作時のみ呼び出す。処理中であれば何もしない。
pub fn install(cx: &mut App) {
    let Some(release) = latest(cx) else {
        return;
    };
    let u = cx.default_global::<Updater>();
    if !matches!(u.step, Step::Idle) {
        return;
    }
    let progress = Arc::new(AtomicU64::new(0));
    u.step = Step::Downloading(progress.clone());
    u.error = None;
    u.incomplete_attempt = None;
    let (dir, launch) = (u.dir.clone(), u.launch);
    let attempt_build = release.build;
    logger::info!(
        "downloading update",
        version = release.version,
        url = release.installer.url
    );
    let installer = release.installer.clone();
    let download_dir = dir.clone();
    let download = cx
        .background_executor()
        .spawn(async move { update::download(&release, &download_dir, &progress) });
    cx.spawn(async move |cx| {
        let result = match download.await {
            Ok(path) => {
                cx.update(|cx| cx.default_global::<Updater>().step = Step::Applying);
                // 記録・起動・失敗時の記録削除は背景で行う（フレームループをファイルI/Oで止めない）。
                // 起動してアプリが終了すると記録は残り、次回起動時に完了していないことが分かる。
                // 記録できない場合は起動せず、その場で失敗にする（記録なしでは完了を検出できない）。
                cx.background_executor()
                    .spawn(async move {
                        update::remove_attempt(&dir);
                        update::record_attempt(&dir, attempt_build)
                            .map_err(|e| format!("cannot record the update attempt: {e}"))
                            .and_then(|()| launch(&path, &installer))
                            .inspect_err(|_| update::remove_attempt(&dir))
                    })
                    .await
            }
            Err(e) => Err(e),
        };
        cx.update(|cx| {
            let u = cx.default_global::<Updater>();
            match result {
                Ok(()) => {
                    logger::info!("update applied, quitting to restart");
                    u.step = Step::Installing;
                    cx.default_global::<PanelControl>().quit = true;
                }
                Err(e) => {
                    logger::warn!("cannot update", error = e);
                    u.step = Step::Idle;
                    u.error = Some(e);
                }
            }
        })
    })
    .detach();
}

/// 画面を起動せずに更新する（起動オプション `--update`）。推奨リリースがあればダウンロードして適用し、`relaunch` の引数で
/// 再起動させて、そのリリースを返す。この場合、呼び出し元は直後に終了する。完了まで呼び出し元のスレッドを停止する。
pub fn update_headless(
    channel: UpdateChannel,
    relaunch: Vec<String>,
) -> Result<Option<Release>, String> {
    let feed = Feed::installed().ok_or(NOT_PACKAGED)?;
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

#[cfg(test)]
mod tests;
