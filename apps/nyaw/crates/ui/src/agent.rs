//! GNOME 拡張（`wm::agent`）の導入の状態と、導入の操作。設定の画面（導入の操作）と、ゲームへ運ぶ指先の表示（拡張が
//! 要る旨の案内）が同じ状態を見る。状態の確認と導入は D-Bus とファイルを待つため、別スレッドで行い、結果をここに持つ。
//! 描画からは、持っている結果を読むだけにする。

use std::time::{Duration, Instant};

use gpui::{App, Global};
use kernel::wm::agent::Enabled;

pub use kernel::wm::agent::State;

/// 状態を再確認する間隔。ユーザーが GNOME 側で拡張を有効・無効にしても表示が追いつくようにする
/// （確認は別スレッドで行い、この画面を描画している間だけ行う）。
const RECHECK: Duration = Duration::from_secs(5);

/// 導入の操作の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// 置いて、有効にした。ログインし直すと動く。
    Done,
    /// ユーザーが、ユーザー拡張をすべて無効にしている。
    UserExtensionsDisabled,
    /// 置いたが、有効にできなかった。
    Unavailable,
    /// 置けなかった。
    Failed(String),
}

/// 今の状態の写し。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// 最後に確認した状態。確認が終わるまでは `None`。
    pub state: Option<State>,
    /// 導入の操作の実行中。
    pub busy: bool,
    /// 最後の導入の操作の結果。
    pub result: Option<Outcome>,
}

/// ゲームへ送るために、拡張が足りないときの案内。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// 拡張が置かれていないか、配置済みの古いバージョンが動いていない。設定から入れる。
    NotInstalled,
    /// 置いてあるが、有効になっていない。設定から有効にする。
    NotEnabled,
    /// 置いてあり、有効にする設定もあるが、動いていない。ログインし直すと動く。
    NeedsLogin,
}

#[derive(Default)]
struct Agent {
    state: Option<State>,
    /// 最後に確認を始めた時刻（描画のたびには確認しない）。
    checked: Option<Instant>,
    /// 確認の実行中。
    checking: bool,
    /// 最後に始めた確認の番号（古い確認の結果で、新しい結果を上書きしない）。
    generation: u64,
    busy: bool,
    result: Option<Outcome>,
}

impl Global for Agent {}

/// 今の状態。初めて呼ぶと状態の確認を始める（確認が終わるまで `state` は `None`）。その後も、最後の確認から
/// 一定の時間が過ぎていれば、別スレッドで確認し直す（返すのは、そのときまでに分かっている状態）。
pub fn snapshot(cx: &mut App) -> Snapshot {
    let agent = cx.default_global::<Agent>();
    let stale = agent.checked.is_none_or(|at| at.elapsed() >= RECHECK);
    let snapshot = Snapshot {
        state: agent.state,
        busy: agent.busy,
        result: agent.result.clone(),
    };
    // 導入の実行中は、途中の状態を拾わない（終わると確認し直す）。
    if stale && !agent.checking && !agent.busy {
        refresh(cx);
    }
    snapshot
}

/// ゲームへ送れない理由が拡張にあるか。GNOME で使える拡張が動いていないときだけ `Some`（古いバージョンでも
/// 動いていれば送れるので案内しない）。確認が終わるまでは `None`。
pub fn missing(cx: &mut App) -> Option<Missing> {
    match snapshot(cx).state? {
        State::NotInstalled | State::Outdated { running: false } => Some(Missing::NotInstalled),
        State::NotEnabled => Some(Missing::NotEnabled),
        State::Installed => Some(Missing::NeedsLogin),
        State::NotApplicable | State::Outdated { running: true } | State::Running => None,
    }
}

/// 最初の確認が終わっていないか（[`missing`] が `None` でも、拡張が要らないとは限らない）。
pub fn checking(cx: &mut App) -> bool {
    snapshot(cx).state.is_none()
}

/// 状態を持たせる（確認のスレッドは走らせない。テスト用）。
#[cfg(test)]
pub(crate) fn set_state_for_test(state: Option<State>, cx: &mut App) {
    let agent = cx.default_global::<Agent>();
    agent.checked = Some(Instant::now());
    agent.state = state;
}

/// 状態を確認し直す（別スレッド）。確認の実行中は何もしない。
pub fn refresh(cx: &mut App) {
    if cx.default_global::<Agent>().checking {
        return;
    }
    check(cx);
}

/// 確認を始める。実行中の確認があれば、その結果は捨てる（導入の直後の確認が、それ以前の結果に負けないようにする）。
fn check(cx: &mut App) {
    let agent = cx.default_global::<Agent>();
    agent.checking = true;
    agent.checked = Some(Instant::now());
    agent.generation += 1;
    let generation = agent.generation;
    let task = cx
        .background_executor()
        .spawn(async { kernel::wm::agent::state() });
    cx.spawn(async move |cx| {
        let state = task.await;
        cx.update(|cx| {
            let agent = cx.default_global::<Agent>();
            if agent.generation == generation {
                agent.state = Some(state);
                agent.checking = false;
            }
        })
    })
    .detach();
}

/// 拡張を置いて有効にする（別スレッド）。実行中は何もしない。終わると、状態を確認し直す。
pub fn install(cx: &mut App) {
    install_with(kernel::wm::agent::install, cx);
}

/// `run` で導入する（テストで、ユーザーの環境に置かないよう差し替える）。
fn install_with(run: impl FnOnce() -> std::io::Result<Enabled> + Send + 'static, cx: &mut App) {
    let agent = cx.default_global::<Agent>();
    if agent.busy {
        return;
    }
    agent.busy = true;
    agent.result = None;
    let task = cx.background_executor().spawn(async move { run() });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let outcome = match result {
                Ok(Enabled::Yes) => Outcome::Done,
                Ok(Enabled::UserExtensionsDisabled) => Outcome::UserExtensionsDisabled,
                Ok(Enabled::Unavailable) => Outcome::Unavailable,
                Err(e) => {
                    logger::warn!("cannot install the GNOME extension", error = e);
                    Outcome::Failed(e.to_string())
                }
            };
            let agent = cx.default_global::<Agent>();
            agent.busy = false;
            agent.result = Some(outcome);
            check(cx);
        })
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn only_a_gnome_without_a_running_extension_needs_a_hint(cx: &mut gpui::TestAppContext) {
        let cases = [
            (None, None),
            (Some(State::NotApplicable), None),
            (Some(State::Running), None),
            // 古いバージョンでも動いていれば送れる。動いていなければ再インストールするまで送れない。
            (Some(State::Outdated { running: true }), None),
            (
                Some(State::Outdated { running: false }),
                Some(Missing::NotInstalled),
            ),
            (Some(State::NotInstalled), Some(Missing::NotInstalled)),
            // 有効になっていなければ有効にする。有効になっていて動いていなければ、再ログインが要る。
            (Some(State::NotEnabled), Some(Missing::NotEnabled)),
            (Some(State::Installed), Some(Missing::NeedsLogin)),
        ];
        for (state, expected) in cases {
            // 状態を持たせて引く（確認のスレッドは、この場では走らせない）。
            let got = cx.update(|cx| {
                let agent = cx.default_global::<Agent>();
                agent.checked = Some(Instant::now());
                agent.state = state;
                missing(cx)
            });
            assert_eq!(got, expected, "{state:?}");
        }
    }

    /// 導入の結果を持ち、終わるまでは次の導入を始めない。
    #[gpui::test]
    fn installing_keeps_the_result_and_runs_once_at_a_time(cx: &mut gpui::TestAppContext) {
        type Run = fn() -> std::io::Result<Enabled>;
        let cases: [(Run, Outcome); 4] = [
            (|| Ok(Enabled::Yes), Outcome::Done),
            (
                || Ok(Enabled::UserExtensionsDisabled),
                Outcome::UserExtensionsDisabled,
            ),
            (|| Ok(Enabled::Unavailable), Outcome::Unavailable),
            (
                || Err(std::io::Error::other("disk full")),
                Outcome::Failed("disk full".into()),
            ),
        ];
        for (run, expected) in cases {
            cx.update(|cx| {
                install_with(run, cx);
                let started = snapshot(cx);
                assert!(started.busy && started.result.is_none());
                let again: Run = || unreachable!("another installation is running");
                install_with(again, cx);
            });
            cx.run_until_parked();
            let ended = cx.update(snapshot);
            assert!(!ended.busy);
            assert_eq!(ended.result, Some(expected));
        }
    }
}
